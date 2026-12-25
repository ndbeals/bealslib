//! Sends the spooled bodies to the collector, oldest first, and keeps the ones it can't send.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use ureq::Agent;
use ureq::http::{HeaderValue, Uri};

use super::{Entry, Signal, Spool, warn};

/// How long to wait before the next round when nothing went wrong.
const IDLE: Duration = Duration::from_secs(5);
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(300);
const PRUNE_EVERY: Duration = Duration::from_hours(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Delete the file.
    Sent,
    /// Keep the file and try again later.
    Retry,
    /// Move the file to `rejected/`: the server will never take it.
    Reject,
}

pub(crate) fn classify(status: u16) -> Outcome {
    match status {
        200..=299 => Outcome::Sent,
        // 401 and 403: the token may have been rotated. Keep the files until a build has a good one.
        401 | 403 | 408 | 429 | 500..=599 => Outcome::Retry,
        // 3xx is a Reject on purpose: the agent doesn't follow redirects (`max_redirects(0)`, so the
        // token can't be sent elsewhere), so a redirect is an answer that won't change.
        _ => Outcome::Reject,
    }
}

pub(crate) trait Sender: Send + 'static {
    fn post(&self, signal: Signal, body: &[u8]) -> Outcome;
}

/// White space around the endpoint and the token doesn't count: a secret from a file or a CI job often
/// ends in a line break.
fn url(endpoint: &str, signal: Signal) -> String {
    let endpoint = endpoint.trim().trim_end_matches('/');
    format!("{endpoint}{}", signal.path())
}

/// The whole `Authorization` header.
fn bearer(token: &str) -> String {
    format!("Bearer {}", token.trim())
}

/// Why no request can even be made with these, if so. Each try then fails like one without a network.
pub(crate) fn unusable(endpoint: &str, token: &str) -> Option<&'static str> {
    let url = url(endpoint, Signal::Logs).parse::<Uri>();
    if !url.is_ok_and(|url| url.host().is_some_and(|host| !host.is_empty())) {
        Some("the endpoint isn't a valid URL")
    } else if HeaderValue::from_str(&bearer(token)).is_err() {
        Some("the token has a character that a request can't carry")
    } else {
        None
    }
}

pub(crate) struct HttpSender {
    agent: Agent,
    endpoint: String,
    auth: String,
    warned_token: AtomicBool,
    auth_failures: Arc<AtomicU64>,
}

impl HttpSender {
    pub(crate) fn new(endpoint: &str, token: &str) -> HttpSender {
        let agent = Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            // A 4xx or 5xx is an answer to classify, not an error.
            .http_status_as_error(false)
            // The token must not follow a redirect somewhere else. A 3xx is then rejected.
            .max_redirects(0)
            .build()
            .into();
        HttpSender {
            agent,
            endpoint: endpoint.to_owned(),
            auth: bearer(token),
            warned_token: AtomicBool::new(false),
            auth_failures: Arc::default(),
        }
    }

    /// How many answers were 401 or 403, for a counter that outlives this sender's thread.
    pub(crate) fn auth_failures(&self) -> Arc<AtomicU64> {
        self.auth_failures.clone()
    }
}

// By hand: the token and the endpoint must never reach a log.
impl fmt::Debug for HttpSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpSender").finish_non_exhaustive()
    }
}

impl Sender for HttpSender {
    fn post(&self, signal: Signal, body: &[u8]) -> Outcome {
        let sent = self
            .agent
            .post(url(&self.endpoint, signal))
            .header("Content-Type", "application/json")
            .header("Authorization", &self.auth)
            .send(body);
        // Not an HTTP answer: no network, DNS, TLS or timeout.
        let Ok(mut response) = sent else {
            return Outcome::Retry;
        };
        // Read to the end, so ureq can reuse the connection. The global timeout bounds it.
        let _ = io::copy(&mut response.body_mut().as_reader(), &mut io::sink());
        let status = response.status().as_u16();
        if matches!(status, 401 | 403) {
            self.auth_failures.fetch_add(1, Ordering::Relaxed);
            if !self.warned_token.swap(true, Ordering::Relaxed) {
                warn("the server refused the token; the spool keeps the files and retries");
            }
        }
        classify(status)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Round {
    /// Nothing was waiting.
    Empty,
    /// The server took or refused at least one file, or none could be read.
    Done,
    /// Nothing got through, but may later.
    Backoff,
}

/// Sends the spool in rounds, and remembers between rounds what each file needs. A body the server
/// keeps failing with a 5xx or 401 stays in the spool and is tried again every round (that is the
/// retry rule; `Reject` is for the answers that will never change), behind the files that work.
pub(crate) struct Drainer {
    pace: Duration,
    /// When the last post started: `pace` holds between rounds too.
    last_post: Option<Instant>,
    /// Answered by the server, but `done` or `reject` failed: never posted again, and the
    /// delete or move is retried each round.
    settled: Vec<(Entry, Outcome)>,
    /// Answered `Retry` last time: tried after the rest, so one bad body blocks nothing.
    failed: HashSet<PathBuf>,
    warned_reject: bool,
}

impl Drainer {
    pub(crate) fn new(pace: Duration) -> Drainer {
        Drainer {
            pace,
            last_post: None,
            settled: Vec::new(),
            failed: HashSet::new(),
            warned_reject: false,
        }
    }

    /// Posts each pending file once, `pace` apart, oldest first, with the ones that failed before
    /// last. A `Retry` followed by another `Retry` ends the round. It's a `Backoff` only if nothing got
    /// through: a few bodies that the server keeps failing must not slow down the others.
    pub(crate) fn drain_once(&mut self, spool: &Spool, sender: &dyn Sender) -> Round {
        self.settled
            .retain(|(entry, outcome)| settle(spool, entry, *outcome).is_err());
        let Ok(mut pending) = spool.pending() else {
            return Round::Empty;
        };
        pending.retain(|e| !self.settled.iter().any(|(s, _)| s.path == e.path));
        if pending.is_empty() {
            return Round::Empty;
        }
        self.failed.retain(|p| pending.iter().any(|e| &e.path == p));
        // Stable, so each part stays oldest first.
        pending.sort_by_key(|e| self.failed.contains(&e.path));

        let (mut retried, mut answered) = (false, false);
        for entry in pending {
            // A file purged by another process is gone; any other read error leaves it pending.
            let Ok(body) = Spool::read(&entry) else {
                continue;
            };
            if let Some(at) = self.last_post {
                thread::sleep(self.pace.saturating_sub(at.elapsed()));
            }
            self.last_post = Some(Instant::now());
            let outcome = sender.post(entry.signal, &body);
            if outcome == Outcome::Retry {
                self.failed.insert(entry.path);
                if retried {
                    break;
                }
                retried = true;
                continue;
            }
            (retried, answered) = (false, true);
            self.failed.remove(&entry.path);
            if outcome == Outcome::Reject && !self.warned_reject {
                self.warned_reject = true;
                warn("the server refused a batch; it is kept in the spool's rejected folder");
            }
            if settle(spool, &entry, outcome).is_err() {
                self.settled.push((entry, outcome));
            }
        }
        if retried && !answered {
            Round::Backoff
        } else {
            Round::Done
        }
    }
}

/// Deletes a sent file or moves a refused one. A file that is already gone is fine.
fn settle(spool: &Spool, entry: &Entry, outcome: Outcome) -> io::Result<()> {
    let result = match outcome {
        Outcome::Reject => spool.reject(entry),
        _ => spool.done(entry),
    };
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Waits `wait`; a wake ends it early only if `early` (not during a backoff). False once every
/// sender is gone.
fn sleep(wake: &mpsc::Receiver<()>, wait: Duration, early: bool) -> bool {
    let end = Instant::now() + wait;
    loop {
        match wake.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(()) if early => {
                for () in wake.try_iter() {}
                return true;
            }
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => return true,
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// The thread that sends the spool. It ends when every `wake` sender is dropped.
pub(crate) struct Drain {
    _thread: thread::JoinHandle<()>,
}

impl Drain {
    pub(crate) fn start(
        spool: Arc<Spool>,
        sender: impl Sender,
        wake: mpsc::Receiver<()>,
        pace: Duration,
    ) -> io::Result<Drain> {
        let thread = thread::Builder::new()
            .name("telemetry-drain".into())
            .spawn(move || run(&spool, &sender, &wake, Drainer::new(pace)))?;
        Ok(Drain { _thread: thread })
    }
}

/// How long to wait after `round`, and whether a wake may end it early. A backoff doubles `delay`;
/// any other round resets it.
fn next_wait(round: Round, delay: &mut Duration) -> (Duration, bool) {
    match round {
        Round::Backoff => {
            let wait = *delay;
            *delay = (*delay * 2).min(BACKOFF_MAX);
            (wait, false)
        }
        Round::Done | Round::Empty => {
            *delay = BACKOFF_MIN;
            (IDLE, true)
        }
    }
}

fn run(spool: &Spool, sender: &dyn Sender, wake: &mpsc::Receiver<()>, mut drainer: Drainer) {
    let mut delay = BACKOFF_MIN;
    let mut pruned: Option<Instant> = None;
    loop {
        if pruned.is_none_or(|at| at.elapsed() >= PRUNE_EVERY) {
            spool.prune_rejected(SystemTime::now());
            pruned = Some(Instant::now());
        }
        let (wait, early) = next_wait(drainer.drain_once(spool, sender), &mut delay);
        if !sleep(wake, wait, early) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use tracing_subscriber::layer::SubscriberExt;

    type Bodies = Arc<Mutex<Vec<Vec<u8>>>>;

    /// Answers each post with `answer(body)` and remembers every body.
    struct Fake<F>(F, Bodies);
    impl<F: Fn(&[u8]) -> Outcome + Send + 'static> Sender for Fake<F> {
        fn post(&self, _: Signal, body: &[u8]) -> Outcome {
            self.1.lock().unwrap().push(body.to_vec());
            (self.0)(body)
        }
    }

    fn fake<F: Fn(&[u8]) -> Outcome + Send + 'static>(answer: F) -> (Fake<F>, Bodies) {
        let bodies = Bodies::default();
        (Fake(answer, bodies.clone()), bodies)
    }

    /// Answers from `script`, then with `fallback`.
    fn scripted(script: &[Outcome], fallback: Outcome) -> (impl Sender, Bodies) {
        let script = Mutex::new(script.iter().copied().collect::<VecDeque<_>>());
        fake(move |_| script.lock().unwrap().pop_front().unwrap_or(fallback))
    }

    fn spool_with(dir: &Path, bodies: &[&[u8]]) -> Arc<Spool> {
        let spool = Arc::new(Spool::open(dir.to_path_buf(), 1 << 30).unwrap());
        for b in bodies {
            spool.put(Signal::Traces, b).unwrap();
        }
        spool
    }

    fn left(spool: &Spool) -> Vec<Vec<u8>> {
        spool
            .pending()
            .unwrap()
            .iter()
            .map(|e| Spool::read(e).unwrap())
            .collect()
    }

    fn rejected(dir: &Path) -> usize {
        fs::read_dir(dir.join("rejected")).unwrap().count()
    }

    fn drainer() -> Drainer {
        Drainer::new(Duration::ZERO)
    }

    #[test]
    fn classify_table() {
        for s in [200, 204] {
            assert!(matches!(classify(s), Outcome::Sent), "{s}");
        }
        for s in [401, 403, 408, 429, 500, 503] {
            assert!(matches!(classify(s), Outcome::Retry), "{s}");
        }
        for s in [301, 400, 404, 413] {
            assert!(matches!(classify(s), Outcome::Reject), "{s}");
        }
    }

    #[test]
    fn an_empty_round_resets_the_backoff() {
        let mut delay = BACKOFF_MIN;
        assert_eq!(next_wait(Round::Backoff, &mut delay).0, BACKOFF_MIN);
        assert_eq!(next_wait(Round::Backoff, &mut delay).0, BACKOFF_MIN * 2);
        assert_eq!(next_wait(Round::Empty, &mut delay), (IDLE, true));
        assert_eq!(next_wait(Round::Backoff, &mut delay).0, BACKOFF_MIN);
        next_wait(Round::Backoff, &mut delay);
        assert_eq!(next_wait(Round::Done, &mut delay), (IDLE, true));
        assert_eq!(delay, BACKOFF_MIN);
    }

    #[test]
    fn sent_files_are_deleted_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one", b"two", b"three"]);
        let (sender, bodies) = scripted(&[], Outcome::Sent);
        let mut drainer = drainer();
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Done));
        assert_eq!(
            *bodies.lock().unwrap(),
            [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
        );
        assert!(spool.pending().unwrap().is_empty());
        assert_eq!(rejected(dir.path()), 0);
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Empty));
    }

    #[test]
    fn two_retries_in_a_row_back_off() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one", b"two", b"three"]);
        let (sender, bodies) = fake(|_| classify(500));
        assert!(matches!(
            drainer().drain_once(&spool, &sender),
            Round::Backoff
        ));
        assert_eq!(bodies.lock().unwrap().len(), 2);
        assert_eq!(spool.pending().unwrap().len(), 3);
    }

    #[test]
    fn a_retry_midway_keeps_only_that_file() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one", b"two", b"three"]);
        let (sender, _) = scripted(&[Outcome::Sent, Outcome::Retry], Outcome::Sent);
        assert!(matches!(drainer().drain_once(&spool, &sender), Round::Done));
        assert_eq!(left(&spool), [b"two".to_vec()]);
    }

    #[test]
    fn a_failing_body_goes_to_the_back() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one", b"two", b"three"]);
        let (sender, bodies) = fake(|b| classify(if b == b"one" { 500 } else { 200 }));
        let mut drainer = drainer();
        drainer.drain_once(&spool, &sender);
        assert_eq!(left(&spool), [b"one".to_vec()]);
        assert_eq!(bodies.lock().unwrap().len(), 3);

        // In later rounds it waits behind newer files. Alone, it backs off.
        spool.put(Signal::Traces, b"four").unwrap();
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Done));
        assert!(matches!(
            drainer.drain_once(&spool, &sender),
            Round::Backoff
        ));
        let bodies = bodies.lock().unwrap();
        assert_eq!(
            bodies[3..],
            [b"four".to_vec(), b"one".to_vec(), b"one".to_vec()]
        );
    }

    /// A round that got something through shows that the server is there.
    #[test]
    fn two_failing_bodies_do_not_slow_down_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"good", b"bad", b"bad"]);
        let (sender, _) = fake(|b| classify(if b == b"bad" { 500 } else { 200 }));
        let (mut drainer, mut delay) = (drainer(), BACKOFF_MIN);
        for _ in 0..4 {
            spool.put(Signal::Traces, b"good").unwrap();
            let round = drainer.drain_once(&spool, &sender);
            assert_eq!(next_wait(round, &mut delay), (IDLE, true));
        }
        assert_eq!(left(&spool), [b"bad".to_vec(), b"bad".to_vec()]);
        // Nothing gets through: now the wait doubles.
        for wait in [BACKOFF_MIN, BACKOFF_MIN * 2] {
            let round = drainer.drain_once(&spool, &sender);
            assert_eq!(next_wait(round, &mut delay), (wait, false));
        }
    }

    #[test]
    fn two_failing_bodies_do_not_block_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"bad", b"bad", b"good"]);
        let (sender, bodies) = fake(|b| classify(if b == b"bad" { 503 } else { 200 }));
        let mut drainer = drainer();
        assert!(matches!(
            drainer.drain_once(&spool, &sender),
            Round::Backoff
        ));
        assert_eq!(spool.pending().unwrap().len(), 3);
        // Both went to the back, so the good one goes first.
        drainer.drain_once(&spool, &sender);
        assert_eq!(bodies.lock().unwrap()[2], b"good");
        assert_eq!(left(&spool), [b"bad".to_vec(), b"bad".to_vec()]);
    }

    #[test]
    fn revoked_token_keeps_files_and_backs_off() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one"]);
        let (sender, _) = fake(|_| classify(401));
        let mut drainer = drainer();
        for _ in 0..3 {
            assert!(matches!(
                drainer.drain_once(&spool, &sender),
                Round::Backoff
            ));
        }
        assert_eq!(rejected(dir.path()), 0);
        assert_eq!(left(&spool), [b"one".to_vec()]);
    }

    #[test]
    fn failed_done_is_not_resent() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one"]);
        let (sender, bodies) = scripted(&[], Outcome::Sent);
        let mut drainer = drainer();
        spool.fail_done.store(2, Ordering::Relaxed);
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Done));
        // The delete fails again: the file is still there, and still not posted.
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Empty));
        assert_eq!(spool.pending().unwrap().len(), 1);
        // Now the delete works.
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Empty));
        assert!(spool.pending().unwrap().is_empty());
        assert_eq!(bodies.lock().unwrap().len(), 1);
    }

    #[test]
    fn vanished_file_is_skipped() {
        let data = tempfile::tempdir().unwrap();
        let spool = spool_with(&data.path().join("spool"), &[b"one", b"two", b"three"]);
        // Telemetry turned off in another process: the first post purges the files listed after it.
        let path = data.path().to_path_buf();
        let (sender, bodies) = fake(move |_| {
            super::super::purge(&path).unwrap();
            Outcome::Sent
        });
        assert!(matches!(drainer().drain_once(&spool, &sender), Round::Done));
        assert_eq!(bodies.lock().unwrap().len(), 1);
        assert!(spool.pending().unwrap().is_empty());
    }

    /// Counts the warnings logged under `beals_telemetry` while `f` runs on this thread.
    fn warnings_during(f: impl FnOnce()) -> usize {
        struct Count(Arc<AtomicUsize>);
        impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Count {
            fn on_event(
                &self,
                event: &tracing::Event<'_>,
                _: tracing_subscriber::layer::Context<'_, S>,
            ) {
                let meta = event.metadata();
                if *meta.level() == tracing::Level::WARN && meta.target() == "beals_telemetry" {
                    self.0.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        let n = Arc::new(AtomicUsize::new(0));
        let subscriber = tracing_subscriber::registry().with(Count(n.clone()));
        tracing::subscriber::with_default(subscriber, f);
        n.load(Ordering::Relaxed)
    }

    #[test]
    fn rejects_move_to_rejected_and_warn_once() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one", b"two"]);
        let (sender, _) = fake(|_| classify(400));
        let mut drainer = drainer();
        let warnings = warnings_during(|| {
            assert!(matches!(drainer.drain_once(&spool, &sender), Round::Done));
            spool.put(Signal::Logs, b"three").unwrap();
            drainer.drain_once(&spool, &sender);
        });
        assert!(spool.pending().unwrap().is_empty());
        assert_eq!((rejected(dir.path()), warnings), (3, 1));
        assert_eq!((spool.rejected(), spool.refused()), (3, 0));
    }

    /// Remembers when each post arrived.
    struct TimedSender(Arc<Mutex<Vec<Instant>>>);
    impl Sender for TimedSender {
        fn post(&self, _: Signal, _: &[u8]) -> Outcome {
            self.0.lock().unwrap().push(Instant::now());
            Outcome::Sent
        }
    }

    #[test]
    fn pace_holds_between_rounds() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one"]);
        let times = Arc::new(Mutex::new(Vec::new()));
        let sender = TimedSender(times.clone());
        let pace = Duration::from_millis(50);
        let mut drainer = Drainer::new(pace);
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Done));
        spool.put(Signal::Traces, b"two").unwrap();
        assert!(matches!(drainer.drain_once(&spool, &sender), Round::Done));
        let times = times.lock().unwrap();
        assert_eq!(times.len(), 2);
        assert!(times[1] - times[0] >= pace.checked_sub(Duration::from_millis(5)).unwrap());
    }

    #[test]
    fn the_drain_thread_sends_the_spool() {
        let dir = tempfile::tempdir().unwrap();
        let spool = spool_with(dir.path(), &[b"one", b"two"]);
        let (sender, bodies) = scripted(&[], Outcome::Sent);
        let (tx, rx) = mpsc::channel();
        let _drain = Drain::start(spool.clone(), sender, rx, Duration::ZERO).unwrap();
        tx.send(()).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !spool.pending().unwrap().is_empty() && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(spool.pending().unwrap().is_empty());
        assert_eq!(bodies.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_wake_does_not_cut_a_backoff_short() {
        let (tx, rx) = mpsc::channel();
        tx.send(()).unwrap();
        let start = Instant::now();
        assert!(sleep(&rx, Duration::from_millis(150), false));
        assert!(start.elapsed() >= Duration::from_millis(150));
        tx.send(()).unwrap();
        let start = Instant::now();
        assert!(sleep(&rx, Duration::from_secs(5), true));
        assert!(start.elapsed() < Duration::from_secs(1));
        drop(tx);
        assert!(!sleep(&rx, Duration::from_secs(5), true));
    }

    #[test]
    fn debug_never_shows_the_token() {
        // Control: Debug of the plain string does show it.
        assert!(format!("{:?}", "tok-123").contains("tok-123"));
        for shown in [
            format!("{:?}", HttpSender::new("https://e.example", "tok-123")),
            format!(
                "{:?}",
                super::super::Delivery::new("https://e.example", "tok-123", true)
            ),
        ] {
            assert!(
                !shown.contains("tok-123") && !shown.contains("e.example"),
                "{shown}"
            );
        }
    }

    /// What a test server was sent: (head, body) per request.
    type Seen = Vec<(String, Vec<u8>)>;

    /// Serves `replies` on 127.0.0.1, one connection each; returns what it was sent (head, body).
    fn serve(replies: &'static [&'static str]) -> (String, thread::JoinHandle<Seen>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let mut seen = Vec::new();
            for reply in replies {
                let (mut conn, _) = listener.accept().unwrap();
                let mut raw = Vec::new();
                let mut chunk = [0u8; 1024];
                let (head, mut body) = loop {
                    let n = conn.read(&mut chunk).unwrap();
                    raw.extend_from_slice(&chunk[..n]);
                    if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..i]).into_owned();
                        break (head, raw[i + 4..].to_vec());
                    }
                };
                let len: usize = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                while body.len() < len {
                    let n = conn.read(&mut chunk).unwrap();
                    body.extend_from_slice(&chunk[..n]);
                }
                conn.write_all(reply.as_bytes()).unwrap();
                seen.push((head, body));
            }
            seen
        });
        (url, handle)
    }

    #[test]
    fn http_sender_posts_json_with_the_token() {
        let (url, server) = serve(&[
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        ]);
        let sender = HttpSender::new(&url, "secret-token");
        assert!(matches!(
            sender.post(Signal::Traces, b"{\"a\":1}"),
            Outcome::Sent
        ));
        assert!(matches!(sender.post(Signal::Logs, b"{}"), Outcome::Retry));
        let seen = server.join().unwrap();
        let head = seen[0].0.to_ascii_lowercase();
        assert!(
            seen[0].0.starts_with("POST /v1/traces HTTP/1.1"),
            "{}",
            seen[0].0
        );
        assert!(head.contains("authorization: bearer secret-token"));
        assert!(head.contains("content-type: application/json"));
        assert_eq!(seen[0].1, b"{\"a\":1}");
        assert!(seen[1].0.starts_with("POST /v1/logs "));
    }

    #[test]
    fn http_sender_trims_the_endpoint_and_the_token() {
        let (url, server) =
            serve(&["HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"]);
        let sender = HttpSender::new(&format!(" {url}/\n"), "secret-token\r\n");
        assert_eq!(sender.post(Signal::Traces, b"{}"), Outcome::Sent);
        let head = &server.join().unwrap()[0].0;
        assert!(head.starts_with("POST /v1/traces HTTP/1.1"), "{head}");
        let head = head.to_ascii_lowercase();
        assert!(
            head.lines()
                .any(|l| l == "authorization: bearer secret-token")
        );
    }

    #[test]
    fn http_sender_retries_a_refused_token_and_warns_once() {
        let (url, server) = serve(&[
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        ]);
        let sender = HttpSender::new(&url, "t");
        let warnings = warnings_during(|| {
            assert!(matches!(sender.post(Signal::Traces, b"{}"), Outcome::Retry));
            assert!(matches!(sender.post(Signal::Traces, b"{}"), Outcome::Retry));
        });
        server.join().unwrap();
        assert_eq!(warnings, 1);
        assert_eq!(sender.auth_failures().load(Ordering::Relaxed), 2);
    }

    #[test]
    fn only_401_and_403_are_auth_failures() {
        let (url, server) = serve(&[
            "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        ]);
        let sender = HttpSender::new(&url, "t");
        let outcomes = [(); 3].map(|()| sender.post(Signal::Traces, b"{}"));
        server.join().unwrap();
        assert_eq!(outcomes, [Outcome::Sent, Outcome::Reject, Outcome::Retry]);
        assert_eq!(sender.auth_failures().load(Ordering::Relaxed), 0);
    }

    /// Sends an empty batch to a real server: a person runs it with `BEALS_LIVE_OTLP_ENDPOINT` (the
    /// `https://` base URL) and `BEALS_LIVE_OTLP_TOKEN` set. Neither may be printed, so nothing here
    /// shows a value it compares.
    #[test]
    #[ignore = "live: posts to a real server (needs BEALS_LIVE_OTLP_ENDPOINT and _TOKEN)"]
    fn live_server_accepts_a_batch() {
        let var = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        let (Some(endpoint), Some(token)) = (
            var("BEALS_LIVE_OTLP_ENDPOINT"),
            var("BEALS_LIVE_OTLP_TOKEN"),
        ) else {
            eprintln!(
                "skipped: BEALS_LIVE_OTLP_ENDPOINT and BEALS_LIVE_OTLP_TOKEN are not both set"
            );
            return;
        };
        assert!(
            endpoint.to_ascii_lowercase().starts_with("https://"),
            "the endpoint must be https://, or the token could be read on the way"
        );
        let post = |token: &str| {
            let sender = HttpSender::new(&endpoint, token);
            let outcome = sender.post(Signal::Traces, br#"{"resourceSpans":[]}"#);
            (outcome, sender.auth_failures().load(Ordering::Relaxed))
        };
        assert_eq!(post(&token), (Outcome::Sent, 0), "with the token");
        // The control: a 401 or 403, not a server that takes anything.
        assert_eq!(
            post("not-the-token"),
            (Outcome::Retry, 1),
            "with a wrong token"
        );
    }

    #[test]
    fn http_sender_treats_a_closed_port_as_retry() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let sender = HttpSender::new(&format!("http://127.0.0.1:{port}"), "t");
        assert!(matches!(sender.post(Signal::Traces, b"{}"), Outcome::Retry));
    }
}
