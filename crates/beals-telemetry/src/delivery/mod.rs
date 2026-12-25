//! Delivery: the on-disk spool of batches waiting to be sent, and the install ID.

mod drain;
mod install;
mod plan;
mod sink;
mod spool;

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

use opentelemetry::KeyValue;
use opentelemetry::metrics::Meter;

use drain::{Drain, HttpSender, unusable};
#[cfg(test)]
pub(crate) use drain::{Drainer, Outcome, Sender};
pub use install::{install_id, mark_notice_seen, notice_pending};
pub(crate) use plan::Plan;
#[cfg(test)]
pub(crate) use plan::is_https;
pub(crate) use sink::SpoolSink;
#[cfg(test)]
pub(crate) use spool::LISTED;
pub(crate) use spool::{Entry, Signal, Spool, is_ours};

/// Where this process sends its telemetry, and how.
pub struct Delivery {
    /// The collector's `https://` base URL. White space around it is ignored, as around the token.
    pub endpoint: String,
    /// The bearer token.
    pub token: String,
    /// Whether this process sends the spool. The others only add to it.
    pub drain: bool,
    /// The time between two requests.
    pub pace: Duration,
    /// The most the spool holds: waiting batches and `rejected/` together. When a new batch doesn't
    /// fit, refused ones are deleted to make room, the oldest first. Without enough of those it's
    /// turned away. Waiting batches are never deleted for it.
    pub max_bytes: u64,
    /// How long a batch the server refused for good stays in `rejected/`. Whatever this says, it goes
    /// earlier when a new batch needs its space (see `max_bytes`), so `None` is "until the space is
    /// needed".
    pub keep_rejected: Option<Duration>,
    /// What to do with the spool in a run that doesn't send: `endpoint` isn't `https://`, or
    /// `<ENV_PREFIX>_TELEMETRY=off` turns telemetry off for the run. Off: what it holds is deleted.
    /// On: it is left alone, with nothing added, sent or deleted, for a later run or another build
    /// that shares the data folder. [`Options::delivery`](crate::Options::delivery) `None` deletes it
    /// either way: that is how an app honours a user who turns telemetry off for good.
    pub keep_unsent: bool,
    /// The resource attribute that carries the install ID, if the app wants one.
    pub install_id_key: Option<&'static str>,
}

impl Delivery {
    /// Delivery with a request every 667 ms (1.5 a second), a 1 GiB cap, refused batches kept for 14
    /// days and no install ID. An endpoint that isn't `https://` clears the spool.
    #[must_use]
    pub fn new(endpoint: &str, token: &str, drain: bool) -> Delivery {
        Delivery {
            endpoint: endpoint.to_owned(),
            token: token.to_owned(),
            drain,
            pace: Duration::from_millis(667),
            max_bytes: 1 << 30,
            keep_rejected: Some(spool::KEEP_REJECTED),
            keep_unsent: false,
            install_id_key: None,
        }
    }
}

// By hand: the token and the endpoint must never reach a log.
impl fmt::Debug for Delivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Delivery")
            .field("drain", &self.drain)
            .finish_non_exhaustive()
    }
}

/// Whether the app has no data folder: an empty path would be the current folder, whatever that is.
fn is_nowhere(data_dir: &Path) -> bool {
    data_dir.as_os_str().is_empty()
}

/// Deletes what the spool holds unsent: its own `.json` and `.tmp` files in `spool/` and
/// `spool/rejected/`, and `rejected/` itself if that leaves it empty. Keeps `install-id` and any
/// file the spool didn't name. A missing folder is fine, and so is one under a file: there is no
/// spool.
fn purge(data_dir: &Path) -> io::Result<()> {
    let dir = data_dir.join("spool");
    let rejected = dir.join("rejected");
    match fs::metadata(&dir) {
        Err(e) if missing(&e) => return Ok(()),
        _ => crate::folder::check(&rejected)?,
    }
    // Each step runs even after a failure, so one stuck file doesn't keep the rest.
    let result = remove_ours(&dir).and(remove_ours(&rejected));
    // Nothing of ours is left in it, or `result` says so: a folder that stays is no failure.
    let _ = fs::remove_dir(&rejected);
    result
}

fn missing(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// Deletes the spool's own files in `dir`; a missing `dir` is fine.
fn remove_ours(dir: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if missing(&e) => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut result = Ok(());
    for path in entries.flatten().map(|e| e.path()) {
        if is_ours(&path)
            && let Err(e) = fs::remove_file(&path)
            && e.kind() != io::ErrorKind::NotFound
        {
            result = result.and(Err(e));
        }
    }
    result
}

#[cfg(test)]
thread_local! {
    /// What `warn` said on this thread, for tests.
    pub(crate) static WARNED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Says that delivery went wrong, on stderr and in the readable log. Never goes through
/// telemetry (it takes only the app's targets), so it can't loop back into the spool.
pub(crate) fn warn(message: &str) {
    #[cfg(test)]
    WARNED.with(|w| w.borrow_mut().push(message.to_owned()));
    // Not eprintln!, which panics when stderr is closed (a drain thread would die with it).
    let _ = writeln!(io::stderr(), "telemetry: {message}");
    tracing::warn!(target: "beals_telemetry", "telemetry: {message}");
}

/// A wake sender kept for the process's life: `flush` shuts the exporters down, which drops
/// every sink's sender, and the drain must outlive that.
static KEEP_ALIVE: OnceLock<mpsc::Sender<()>> = OnceLock::new();

/// How many drains `Sending::start` has started in this process, for tests.
#[cfg(test)]
pub(crate) static DRAINS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// What `start` needs to deliver: the open spool, and the channel that wakes the drain.
pub(crate) struct Sending {
    spool: Arc<Spool>,
    wake: mpsc::Sender<()>,
    woken: mpsc::Receiver<()>,
    install_id: Option<KeyValue>,
    /// What sends the spool, and the time between two requests, if this process does.
    drain: Option<(HttpSender, Duration)>,
}

impl Sending {
    /// Opens the spool in `data_dir` and reads the install ID when the app wants one. If either
    /// fails, it warns and returns `None`: the app goes on with local files only.
    fn open(delivery: &Delivery, data_dir: &Path) -> Option<Sending> {
        let spool = match Spool::open(data_dir.join("spool"), delivery.max_bytes) {
            Ok(spool) => Arc::new(spool.keep_rejected(delivery.keep_rejected)),
            Err(e) => {
                warn(&format!("cannot open the spool, so nothing is sent: {e}"));
                return None;
            }
        };
        let install_id = match delivery.install_id_key {
            None => None,
            Some(key) => match install_id(data_dir) {
                Ok(id) => Some(KeyValue::new(key, id)),
                Err(e) => {
                    warn(&format!(
                        "cannot read the install ID, so nothing is sent: {e}"
                    ));
                    return None;
                }
            },
        };
        let (endpoint, token) = (&delivery.endpoint, &delivery.token);
        // As with a token that the server refuses, the files wait for a build with the right ones.
        if delivery.drain
            && let Some(why) = unusable(endpoint, token)
        {
            warn(&format!(
                "{why}, so nothing is sent; the spool keeps the files"
            ));
        }
        let (wake, woken) = mpsc::channel();
        Some(Sending {
            spool,
            wake,
            woken,
            install_id,
            drain: (delivery.drain).then(|| (HttpSender::new(endpoint, token), delivery.pace)),
        })
    }

    /// The resource attribute that carries the install ID.
    pub(crate) fn install_id(&self) -> Option<KeyValue> {
        self.install_id.clone()
    }

    /// A sink for one signal's exporter (`"traces"`, `"metrics"` or `"logs"`). Each exporter
    /// gets its own.
    pub(crate) fn sink(&self, signal: &str) -> Option<SpoolSink> {
        let signal = match signal {
            "traces" => Signal::Traces,
            "metrics" => Signal::Metrics,
            "logs" => Signal::Logs,
            _ => return None,
        };
        Some(SpoolSink::new(
            self.spool.clone(),
            signal,
            self.wake.clone(),
        ))
    }

    /// Registers the spool's metrics, and starts the drain if this process sends.
    ///
    /// The drain thread is detached, and a static keeps one `wake` sender alive, so the thread
    /// outlives the sinks that `flush` drops. It goes on sending what the spool holds until the
    /// process ends, and then the files wait for the next run.
    pub(crate) fn start(self, meter: &Meter) {
        let Sending {
            spool,
            wake,
            woken,
            drain,
            ..
        } = self;
        let bytes = spool.clone();
        meter
            .u64_observable_gauge("spool.bytes")
            .with_unit("By")
            // Nothing before the first count, rather than a 0 that isn't true.
            .with_callback(move |o| {
                if let Some(bytes) = bytes.bytes() {
                    o.observe(bytes, &[]);
                }
            })
            .build();
        let refused = spool.clone();
        meter
            .u64_observable_counter("spool.refused")
            .with_callback(move |o| o.observe(refused.refused(), &[]))
            .build();
        let Some((sender, pace)) = drain else {
            return;
        };
        // Only a process that drains needs its wake sender kept. A second `start` in one process
        // (only tests) keeps the first's sender.
        let _ = KEEP_ALIVE.set(wake);
        #[cfg(test)]
        DRAINS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let rejected = spool.clone();
        meter
            .u64_observable_counter("spool.rejected")
            .with_callback(move |o| o.observe(rejected.rejected(), &[]))
            .build();
        let auth_failures = sender.auth_failures();
        meter
            .u64_observable_counter("spool.auth_failures")
            .with_callback(move |o| o.observe(auth_failures.load(Ordering::Relaxed), &[]))
            .build();
        if let Err(e) = Drain::start(spool, sender, woken, pace) {
            warn(&format!(
                "cannot start the drain, so nothing is sent by this process: {e}"
            ));
        }
    }
}

/// A new file for writing that is private to the user (mode 0600 on Unix) and fails if it exists.
pub(crate) fn create_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drain_outlives_its_sinks() {
        let data = tempfile::tempdir().unwrap();
        let delivery = Delivery::new("https://collector.invalid", "token", true);
        let sending = Sending::open(&delivery, data.path()).unwrap();
        let sink = sending.sink("traces").unwrap();
        sending.start(&opentelemetry::global::meter("test"));
        // What `flush` does: the exporters drop their sinks, and with them their wake senders.
        drop(sink);
        std::thread::sleep(Duration::from_millis(300));
        // A send fails once the drain thread has ended and dropped its receiver.
        assert!(KEEP_ALIVE.get().unwrap().send(()).is_ok());
    }

    #[test]
    fn the_spool_keeps_rejected_files_as_long_as_the_app_says() {
        let data = tempfile::tempdir().unwrap();
        let mut delivery = Delivery::new("https://collector.invalid", "token", false);
        assert_eq!(delivery.keep_rejected, Some(Duration::from_hours(14 * 24)));
        delivery.keep_rejected = None;
        let spool = Sending::open(&delivery, data.path()).unwrap().spool;
        spool.put(Signal::Logs, b"bad").unwrap();
        spool.reject(&spool.pending().unwrap().remove(0)).unwrap();
        spool.prune_rejected(std::time::SystemTime::now() + Duration::from_hours(24 * 1000));
        assert_eq!(spool.bytes(), Some(3));
    }

    #[test]
    fn debug_shows_only_drain() {
        let shown = format!("{:?}", Delivery::new("https://e.example", "tok-123", true));
        assert!(shown.contains("drain: true"), "{shown}");
        assert!(
            !shown.contains("tok-123") && !shown.contains("e.example"),
            "{shown}"
        );
    }

    #[test]
    fn purge_clears_pending_and_rejected_and_keeps_install_id() {
        let data = tempfile::tempdir().unwrap();
        let spool = Spool::open(data.path().join("spool"), 1 << 20).unwrap();
        spool.put(Signal::Traces, b"a").unwrap();
        spool.put(Signal::Logs, b"b").unwrap();
        let first = spool.pending().unwrap().remove(0);
        spool.reject(&first).unwrap();
        fs::write(
            data.path()
                .join("spool")
                .join("0000000000001-1-000001.logs.tmp"),
            b"x",
        )
        .unwrap();
        let id = install_id(data.path()).unwrap();

        purge(data.path()).unwrap();

        assert_eq!(fs::read_dir(data.path().join("spool")).unwrap().count(), 0);
        assert_eq!(install_id(data.path()).unwrap(), id);
        assert!(data.path().join("install-id").exists());
    }

    #[test]
    fn purge_deletes_only_what_the_spool_named() {
        let data = tempfile::tempdir().unwrap();
        let spool = data.path().join("spool");
        let rejected = spool.join("rejected");
        fs::create_dir_all(&rejected).unwrap();
        let ours = [
            spool.join("0000000000001-1-000001.logs.json"),
            spool.join("0000000000001-1-000002.logs.tmp"),
            rejected.join("0000000000001-1-000003.traces.json"),
        ];
        let foreign = [
            spool.join("notes.json"),
            spool.join("other.tmp"),
            rejected.join("notes.json"),
            rejected.join("old.txt"),
        ];
        for p in ours.iter().chain(&foreign) {
            fs::write(p, b"x").unwrap();
        }
        purge(data.path()).unwrap();
        assert!(ours.iter().all(|p| !p.exists()));
        assert!(foreign.iter().all(|p| p.exists()));
    }

    #[test]
    fn purge_of_a_missing_folder_is_ok() {
        let data = tempfile::tempdir().unwrap();
        purge(data.path()).unwrap();
    }

    #[test]
    fn purge_under_a_file_is_ok() {
        // A data folder that is a file: the spool folder is "not a directory", not "not found".
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("data");
        fs::write(&file, "").unwrap();
        purge(&file).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn root_neither_opens_nor_purges_someone_elses_spool() {
        let data = tempfile::tempdir().unwrap();
        if !crate::folder::unix::pass_for_root() {
            return;
        }
        // No spool: nothing to refuse, so no warning for an app that doesn't send.
        purge(data.path()).unwrap();
        WARNED.take();
        let delivery = Delivery::new("https://e.example", "tok", false);
        assert!(Sending::open(&delivery, data.path()).is_none());
        assert_eq!(WARNED.take().len(), 1);
        assert!(!data.path().join("spool").exists());

        let waiting = data.path().join("spool/0000000000001-1-000001.logs.json");
        fs::create_dir(data.path().join("spool")).unwrap();
        fs::write(&waiting, "x").unwrap();
        let refused = purge(data.path()).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert!(waiting.exists());
    }
}
