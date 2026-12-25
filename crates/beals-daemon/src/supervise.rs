//! Keeping a program running: a tray's daemon, or a program started by a copy of itself.

use std::io;
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

use beals_instance::{Home, Instance};

use crate::client::{Attempt, ask_to_stop, go_on_starting};
use crate::holder::while_held;
use crate::{
    CompatError, Connect, Daemon, StartOptions, StopError, StopOptions, StopOutcome,
    compatible_within, force_stop, platform, stop_daemon,
};

/// So many crashes within [`CRASH_WINDOW`] mean that a program can't stay up.
pub const CRASH_LIMIT: usize = 3;
pub const CRASH_WINDOW: Duration = Duration::from_secs(60);

/// How often [`Supervisor::wait`] looks for a daemon.
const LOOK: Duration = Duration::from_secs(5);
/// What a daemon has at least to answer, also when an earlier step that was dropped used up its time.
const ANSWER: Duration = Duration::from_millis(500);

/// How long [`Supervisor::start`] waits after a failed start, by how many crashes and failed starts there were
/// lately. With the default start timeout, three failed starts take 25 to 40 s.
const PAUSES: [Duration; CRASH_LIMIT - 1] = [Duration::from_secs(5), Duration::from_secs(20)];

/// Counts recent crashes, to stop restarting a program that keeps crashing.
#[derive(Debug, Default)]
pub struct CrashLoop(Vec<Instant>);

impl CrashLoop {
    /// Counts a crash at `at`. True when it's time to give up: it is the third within 60 s
    /// ([`CRASH_LIMIT`], [`CRASH_WINDOW`]).
    #[must_use]
    pub fn crashed(&mut self, at: Instant) -> bool {
        self.0
            .retain(|&crash| at.saturating_duration_since(crash) < CRASH_WINDOW);
        self.0.push(at);
        self.0.len() >= CRASH_LIMIT
    }

    /// Counts a start that failed at `at` as a crash. The time it `took` is no part of the 60 s: starts that take
    /// 30 s to fail would never be three within them.
    fn start_failed(&mut self, took: Duration, at: Instant) -> bool {
        for crash in &mut self.0 {
            *crash += took;
        }
        self.crashed(at)
    }
}

/// Whether a program that ended with `status` crashed.
///
/// On Windows that is an exit code with the high bit set, such as an access violation (`0xC0000005`) or
/// `abort` (`0xC0000409`), but not Ctrl+C (`0xC000013A`). On Unix it is a signal that a fault or `abort`
/// raises, but not one that asks a program to end, or `SIGKILL`. A panic that only unwinds ends with
/// code 101, which isn't a crash.
#[must_use]
pub fn is_crash(status: ExitStatus) -> bool {
    platform::is_crash(status)
}

/// Runs the program that `command` gives and waits for it, again after each crash ([`is_crash`]), until it ends
/// in another way or has crashed three times within 60 s. Returns how it ended last: a crash means that this gave
/// up. For a program that starts itself as a child, to come back after a crash.
///
/// # Errors
///
/// Fails when the program can't be started.
pub fn run_restarting(mut command: impl FnMut() -> Command) -> io::Result<ExitStatus> {
    let mut crashes = CrashLoop::default();
    loop {
        let status = command().status()?;
        if !is_crash(status) {
            return Ok(status);
        }
        if crashes.crashed(Instant::now()) {
            tracing::error!(%status, "crashed {CRASH_LIMIT} times in a minute, so it isn't restarted");
            return Ok(status);
        }
        tracing::warn!(%status, "crashed; restarting");
    }
}

/// How the daemon a [`Supervisor`] was connected to ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It said that it was asked to stop.
    Requested,
    /// The connection ended without that.
    Crashed,
}

/// Why a [`Supervisor`] has no daemon and doesn't start one by itself. What a tray's tooltip shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Down {
    /// It was asked to stop.
    Stopped,
    /// It crashed or failed to start three times within 60 s, or it went after it was `NotAnswering`.
    GaveUp,
    /// One is running, with an incompatible protocol.
    NeedsRestart,
    /// One is running and takes connections, but doesn't answer.
    NotAnswering,
}

/// What a look for a running daemon found.
enum Found<C> {
    Ready(C),
    /// One that needs the user: `Down::NeedsRestart` or `Down::NotAnswering`.
    Unfit(Down),
    /// One that can't be talked to, such as one on its way out. The error is logged.
    Broken,
    Nothing,
}

/// How far the present step has got. It is kept beside the step, so that one that is dropped and called again goes on,
/// and doesn't begin every wait and start anew.
#[derive(Default)]
struct Progress {
    /// A crash has been counted, and what is left of that daemon has until then to go or to answer.
    old_until: Option<tokio::time::Instant>,
    /// No start before this.
    paused_until: Option<tokio::time::Instant>,
    attempt: Option<Attempt>,
    /// Since when a daemon that took a connection hasn't answered.
    asked: Option<tokio::time::Instant>,
    /// When `wait` looks next.
    look_at: Option<tokio::time::Instant>,
}

/// Keeps the daemon of one instance running, for the program that shows it, such as a tray icon.
///
/// The app holds the connection and follows its own events. Each method here is a step that ends with a
/// connection to a compatible daemon, or with the reason there is none ([`Down`]). What went wrong is
/// logged. Dropping a step's future, to handle a click meanwhile, is fine: call [`start`](Self::start),
/// or the step again, and it goes on with the same start, wait or pause. Only [`restart`](Self::restart) is a new
/// wish of the user each time, so go on after that with `start`. A step needs the time that one connect takes, or it
/// never gets on.
pub struct Supervisor<'a, D> {
    daemon: &'a D,
    home: &'a Home,
    instance: &'a Instance,
    protocol: &'a str,
    start: StartOptions<'a>,
    stop: StopOptions,
    crashes: CrashLoop,
    /// Whether the app has had a connection whose end isn't counted yet.
    connected: bool,
    /// Whether the daemon has said yes to a shutdown request. It may be saving, so it isn't killed.
    agreed: bool,
    progress: Progress,
}

impl<'a, D: Daemon> Supervisor<'a, D> {
    /// For the daemon that holds the lock `lock_stem`, and clients that speak `protocol` (see
    /// [`compatible_within`]). `start.timeout` also limits the wait for the daemon's info, and `start.exe` is also
    /// what [`restart`](Self::restart) may end by force.
    #[must_use]
    pub fn new(
        daemon: &'a D,
        home: &'a Home,
        instance: &'a Instance,
        protocol: &'a str,
        lock_stem: &'static str,
        start: StartOptions<'a>,
    ) -> Self {
        Supervisor {
            daemon,
            home,
            instance,
            protocol,
            start,
            // Without `tray`: the caller is the tray, and would wait for itself.
            stop: StopOptions::new(lock_stem),
            crashes: CrashLoop::default(),
            connected: false,
            agreed: false,
            progress: Progress::default(),
        }
    }

    /// Connects, starting the daemon if it isn't running. A failed start counts as a crash and is tried again, after a
    /// pause: 5 s if it was the only crash lately, and 20 s if it was the second. So an update has the time to
    /// replace the daemon's file. The third gives up, after 25 s if each fails at once, and 40 s if each takes the
    /// default timeout.
    ///
    /// # Errors
    ///
    /// `Down::GaveUp`, `Down::NeedsRestart` or `Down::NotAnswering`.
    pub async fn start(&mut self) -> Result<D::Client, Down> {
        if let Some(deadline) = self.progress.old_until {
            let found = self.old_one(deadline).await;
            self.progress.old_until = None;
            if let Some(found) = found {
                return found;
            }
        }
        loop {
            if let Some(until) = self.progress.paused_until {
                tokio::time::sleep_until(until).await;
            }
            let called = tokio::time::Instant::now();
            let attempt = &mut self.progress.attempt;
            let started =
                go_on_starting(self.daemon, self.home, self.instance, &self.start, attempt);
            let started = started.await;
            let began = self.progress.attempt.as_ref().map(|attempt| attempt.began);
            if began.is_some() {
                // There was none, so this is a new one.
                self.agreed = false;
            }
            // The silence of a daemon before this one doesn't count.
            if self.progress.asked < began {
                self.progress.asked = None;
            }
            match started {
                Ok(client) => match self.check(client).await {
                    Found::Ready(client) => return Ok(client),
                    Found::Unfit(down) => {
                        self.progress.attempt = None;
                        return Err(down);
                    }
                    Found::Broken | Found::Nothing => {}
                },
                Err(e) => tracing::warn!("{e}"),
            }
            self.progress.attempt = None;
            let now = tokio::time::Instant::now();
            // At most the two waits it has: more is the time since a step that was dropped.
            let took = (now - began.unwrap_or(called)).min(self.start.timeout.saturating_mul(2));
            if self.crashes.start_failed(took, now.into_std()) {
                self.progress.paused_until = None;
                return Err(Down::GaveUp);
            }
            self.progress.paused_until = Some(now + PAUSES[self.crashes.0.len() - 1]);
        }
    }

    /// Looks for what is left of a crashed daemon, or runs in its place, for as long as something holds the lock. A
    /// daemon on its way out holds it, and a new one would end with "already running". `None`: it takes a start.
    async fn old_one(&mut self, deadline: tokio::time::Instant) -> Option<Result<D::Client, Down>> {
        let paths = self.home.paths(self.instance).ok()?;
        let stem = self.stop.lock_stem;
        let mut silent = false;
        let running = while_held::<_, D::Error>(&paths, stem, deadline, async || {
            let found = self.look().await;
            // A crashed one can be silent for a while too, until its crash dump is written.
            silent = matches!(found, Found::Unfit(Down::NotAnswering));
            Ok(match found {
                Found::Ready(client) => Some(Ok(client)),
                Found::Unfit(down) if !silent => Some(Err(down)),
                _ => None,
            })
        });
        match running.await {
            Ok(found) => found,
            Err(StopError::Timeout) if silent => Some(Err(Down::NotAnswering)),
            Err(e) => {
                tracing::warn!("waiting for the old daemon: {e}");
                None
            }
        }
    }

    /// What follows when the connection has ended: after a crash, the daemon is started again. Drop the
    /// client first. The crash is counted once, however often this is dropped and called again.
    ///
    /// If only the connection ended, or someone else has started a new daemon, that one is taken. One that holds its
    /// lock, but can't be reached or doesn't answer, may still be dying: it gets 10 s to go or to answer, or
    /// `start.timeout` if that is longer. Only one that is silent to the end is `Down::NotAnswering`.
    ///
    /// Don't call it while the user's session ends (`beals_platform::SessionEvent::Ending`): the
    /// daemon stops then too, and mustn't come back.
    ///
    /// # Errors
    ///
    /// `Down::Stopped` when it was asked to stop, else as [`start`](Self::start).
    pub async fn ended(&mut self, how: Ended) -> Result<D::Client, Down> {
        let uncounted = std::mem::take(&mut self.connected);
        if how == Ended::Requested {
            return Err(Down::Stopped);
        }
        if uncounted {
            let now = tokio::time::Instant::now();
            if self.crashes.crashed(now.into_std()) {
                return Err(Down::GaveUp);
            }
            self.progress.old_until = Some(now + self.stop.timeout);
        }
        self.start().await
    }

    /// Waits for as long as there is no daemon because of `down`, looking every 5 s. It never starts one.
    ///
    /// # Errors
    ///
    /// The new reason, when that changes: a daemon came that is incompatible or doesn't answer, or it went.
    pub async fn wait(&mut self, down: Down) -> Result<D::Client, Down> {
        // A start that was dropped is given up with this. What it started is then reaped.
        self.progress.attempt = None;
        loop {
            let next = tokio::time::Instant::now() + LOOK;
            tokio::time::sleep_until(*self.progress.look_at.get_or_insert(next)).await;
            let found = self.look().await;
            self.progress.look_at = None;
            let now = match found {
                Found::Ready(client) => {
                    self.crashes = CrashLoop::default();
                    return Ok(client);
                }
                Found::Unfit(now) => now,
                Found::Nothing if down == Down::NeedsRestart => Down::Stopped,
                // Nobody asked it to stop.
                Found::Nothing if down == Down::NotAnswering => Down::GaveUp,
                Found::Nothing | Found::Broken => continue,
            };
            if now != down {
                return Err(now);
            }
        }
    }

    /// Starts the daemon because the user asked for it: forgets earlier crashes, and first stops one that is
    /// incompatible or doesn't answer, if `down` says so and it is still there. With the default limits that takes
    /// about 25 s at most, and then comes the start.
    ///
    /// One that doesn't answer is killed ([`force_stop`], for the executable `start.exe` names) if it gives no
    /// answer to the shutdown request within 10 s either, and then still takes a connection without a word. One that
    /// answered the request is shutting down and is never killed, however long that takes. But if this is dropped
    /// before the answer comes, the answer is lost, and the next call may kill it.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start). When the old one is still there, that finds it: `Down::NeedsRestart` or
    /// `Down::NotAnswering` if it takes connections, and if it doesn't, `Down::GaveUp` once the starts beside it have
    /// failed. The log says why it wasn't stopped.
    pub async fn restart(&mut self, down: Down) -> Result<D::Client, Down> {
        self.crashes = CrashLoop::default();
        // A daemon that is still starting is waited for, or every click would start one more.
        let (attempt, limit) = (self.progress.attempt.take(), self.start.timeout);
        self.progress = Progress {
            attempt: attempt.filter(|attempt| attempt.began.elapsed() < limit),
            ..Progress::default()
        };
        if matches!(down, Down::NeedsRestart | Down::NotAnswering) {
            // An earlier call that was dropped may have put a good one in its place.
            match self.look().await {
                Found::Ready(client) => return Ok(client),
                Found::Unfit(down) => {
                    self.progress.attempt = None;
                    self.stop_old(down).await;
                }
                Found::Broken | Found::Nothing => {}
            }
        }
        self.start().await
    }

    async fn stop_old(&mut self, down: Down) {
        let (d, agreed) = (self.daemon, &mut self.agreed);
        let asked = ask_to_stop(d, self.home, self.instance, &self.stop, agreed).await;
        let Err(e) = asked else {
            // The next daemon hasn't said anything yet.
            self.agreed = false;
            return;
        };
        tracing::warn!("could not stop the old daemon: {e}");
        // A yes that came after a restart was dropped was heard by nobody: that daemon can be killed here.
        if down == Down::NotAnswering
            && !self.agreed
            && matches!(e, StopError::Timeout)
            && matches!(self.look().await, Found::Unfit(Down::NotAnswering))
        {
            match self.kill().await {
                Ok(_) => tracing::warn!("killed the old daemon, which didn't answer"),
                Err(e) => tracing::error!("could not kill the old daemon either: {e}"),
            }
        }
    }

    async fn kill(&self) -> io::Result<StopOutcome> {
        let paths = self.home.paths(self.instance)?;
        let (stem, exe) = (self.stop.lock_stem, self.start.exe);
        tokio::task::spawn_blocking(move || force_stop(&paths, stem, &exe))
            .await?
            .map_err(io::Error::other)
    }

    /// Stops the daemon, for a tray's Quit: [`stop_daemon`] with its default limit. A daemon that hangs makes that
    /// 20 s at most, and is left running.
    ///
    /// # Errors
    ///
    /// As [`stop_daemon`].
    pub async fn stop(&self) -> Result<StopOutcome, StopError<D::Error>> {
        stop_daemon(self.daemon, self.home, self.instance, &self.stop).await
    }

    /// Looks for a daemon that runs, and starts none.
    async fn look(&mut self) -> Found<D::Client> {
        match self.daemon.connect(self.instance).await {
            Ok(client) => self.check(client).await,
            Err(Connect::NotRunning) => {
                self.agreed = false;
                self.progress.asked = None;
                Found::Nothing
            }
            Err(Connect::Failed(e)) => {
                self.progress.asked = None;
                tracing::debug!("could not connect to the daemon: {e}");
                Found::Broken
            }
        }
    }

    /// Whether the daemon behind `client` can be used. If so, the app is given it.
    async fn check(&mut self, client: D::Client) -> Found<D::Client> {
        let (now, limit) = (tokio::time::Instant::now(), self.start.timeout);
        let until = *self.progress.asked.get_or_insert(now) + limit;
        let limit = until.saturating_duration_since(now).max(ANSWER.min(limit));
        let info = compatible_within(self.daemon, &client, self.protocol, limit).await;
        self.progress.asked = None;
        let Err(e) = info else {
            self.connected = true;
            self.agreed = false;
            self.progress = Progress::default();
            return Found::Ready(client);
        };
        tracing::warn!("{e}");
        match e {
            CompatError::Incompatible { .. } => Found::Unfit(Down::NeedsRestart),
            CompatError::NotAnswering { .. } => Found::Unfit(Down::NotAnswering),
            CompatError::Protocol(_) => Found::Broken,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use beals_instance::{App, acquire};

    use super::*;
    use crate::{ExeSpec, Started};

    fn secs(t: Instant, s: u64) -> Instant {
        t + Duration::from_secs(s)
    }

    #[test]
    fn the_third_crash_within_a_minute_gives_up() {
        let (mut crashes, t) = (CrashLoop::default(), Instant::now());
        assert!(!crashes.crashed(t));
        assert!(!crashes.crashed(secs(t, 30)));
        // The first is a minute old by now.
        assert!(!crashes.crashed(secs(t, 60)));
        assert!(crashes.crashed(secs(t, 89)));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_run_again_only_after_a_crash() {
        let run = |script: &str| {
            let runs = Cell::new(0);
            let status = run_restarting(|| {
                runs.set(runs.get() + 1);
                let mut cmd = Command::new("sh");
                cmd.args(["-c", script, "sh", &runs.get().to_string()]);
                cmd
            });
            (status.unwrap(), runs.get())
        };
        let (status, runs) = run("exit 101");
        assert_eq!((status.code(), runs), (Some(101), 1));
        let (status, runs) = run("kill -TERM $$");
        assert_eq!((is_crash(status), runs), (false, 1));
        let (status, runs) = run("[ $1 = 2 ] || kill -SEGV $$");
        assert_eq!((status.code(), runs), (Some(0), 2));
        let (status, runs) = run("kill -ABRT $$");
        assert_eq!((is_crash(status), runs), (true, CRASH_LIMIT));
        assert!(run_restarting(|| Command::new("no-such-program-here")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_error_is_a_crash_and_ctrl_c_is_not() {
        use std::os::windows::process::ExitStatusExt;
        for code in [0xC000_0409, 0xC000_00FD, 0xC000_0005] {
            assert!(is_crash(ExitStatus::from_raw(code)), "{code:#x}");
        }
        for code in [0, 1, 3, 101, 0xC000_013A] {
            assert!(!is_crash(ExitStatus::from_raw(code)), "{code:#x}");
        }
    }

    /// What a daemon that isn't there says, and what one that runs does.
    #[derive(Default)]
    struct Fake {
        /// The protocol of the daemon that runs now.
        running: RefCell<Option<&'static str>>,
        /// It takes connections and answers nothing.
        silent: Cell<bool>,
        /// It is on its way out: it takes connections and closes them.
        closing: Cell<bool>,
        stops: Cell<u32>,
    }

    impl Daemon for Fake {
        type Client = ();
        type Error = io::Error;
        type Info = String;

        async fn connect(&self, _: &Instance) -> Result<(), Connect<io::Error>> {
            self.running.borrow().map(drop).ok_or(Connect::NotRunning)
        }
        async fn info(&self, (): &()) -> io::Result<String> {
            if self.silent.get() {
                std::future::pending::<()>().await;
            }
            if self.closing.get() {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            let running = *self.running.borrow();
            Ok(running.ok_or(io::ErrorKind::BrokenPipe)?.to_owned())
        }
        fn protocol_of(info: &String) -> &str {
            info
        }
        async fn shutdown(&self, (): &()) -> io::Result<()> {
            self.stops.set(self.stops.get() + 1);
            if self.silent.get() {
                std::future::pending::<()>().await;
            }
            self.running.replace(None);
            Ok(())
        }
    }

    /// Runs `test` with a supervisor of `daemon`. A start calls `spawn`.
    async fn supervised(
        daemon: &Fake,
        spawn: &dyn Fn(),
        test: impl AsyncFnOnce(&mut Supervisor<'_, Fake>),
    ) {
        let folder = tempfile::tempdir().unwrap();
        let app = App::new("beals-supervise", "beals-supervise", "BEALS_SUPERVISE");
        let home = Home::at(app, folder.path()).unwrap();
        let instance = Instance::default_instance();
        let spec = ExeSpec {
            name: "fake",
            env_var: "BEALS_SUPERVISE_PATH",
        };
        let hook = |_: Command| {
            spawn();
            Ok(Started::Elsewhere)
        };
        let mut start = StartOptions::new(spec);
        start.explicit_exe = Some(std::env::current_exe().unwrap());
        start.timeout = Duration::from_millis(10);
        start.hook = Some(&hook);
        let mut supervisor = Supervisor::new(daemon, &home, &instance, "1.0.0", "fake", start);
        test(&mut supervisor).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_crashing_daemon_is_restarted_twice_and_again_when_asked() {
        let (daemon, starts) = (Fake::default(), Cell::new(0));
        let spawn = || {
            starts.set(starts.get() + 1);
            daemon.running.replace(Some("1.0.0"));
        };
        supervised(&daemon, &spawn, async |s| {
            s.start().await.unwrap();
            for restarts in [1, 2] {
                daemon.running.replace(None);
                s.ended(Ended::Crashed).await.unwrap();
                assert_eq!(starts.get(), 1 + restarts);
            }
            daemon.running.replace(None);
            assert_eq!(s.ended(Ended::Crashed).await, Err(Down::GaveUp));
            assert_eq!(starts.get(), 3);
            s.restart(Down::GaveUp).await.unwrap();
            // The earlier crashes are forgotten.
            daemon.running.replace(None);
            s.ended(Ended::Crashed).await.unwrap();
            assert_eq!(starts.get(), 5);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_requested_stop_starts_nothing_until_someone_does() {
        let daemon = Fake::default();
        supervised(&daemon, &|| panic!("started"), async |s| {
            assert_eq!(s.ended(Ended::Requested).await, Err(Down::Stopped));
            let waited = tokio::time::timeout(LOOK * 10, s.wait(Down::Stopped)).await;
            assert!(waited.is_err(), "nothing is there");
            daemon.running.replace(Some("1.0.0"));
            s.wait(Down::Stopped).await.unwrap();
        })
        .await;
    }

    /// Also with a start timeout that is half of the 60 s and more, where the first failure is old at the third.
    #[tokio::test(start_paused = true)]
    async fn failed_starts_have_growing_pauses_and_end_in_giving_up() {
        for (timeout, least, most) in [(0, 25, 26), (5, 40, 45), (40, 145, 150)] {
            let (daemon, starts) = (Fake::default(), RefCell::new(Vec::new()));
            let spawn = || starts.borrow_mut().push(tokio::time::Instant::now());
            supervised(&daemon, &spawn, async |s| {
                s.start.timeout = Duration::from_secs(timeout);
                let began = tokio::time::Instant::now();
                assert_eq!(s.start().await, Err(Down::GaveUp));
                let took = began.elapsed().as_secs();
                assert!((least..most).contains(&took), "{timeout} s: took {took} s");
                let starts = starts.borrow();
                assert_eq!(starts.len(), CRASH_LIMIT);
                for (pair, pause) in starts.windows(2).zip(PAUSES) {
                    assert!(pair[1] - pair[0] >= pause + s.start.timeout);
                }
            })
            .await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_goes_on_when_the_step_is_called_again() {
        let (daemon, starts) = (Fake::default(), Cell::new(0));
        supervised(&daemon, &|| starts.set(starts.get() + 1), async |s| {
            for _ in 0..10 {
                let step = tokio::time::timeout(Duration::from_millis(100), s.start());
                assert!(step.await.is_err(), "still going");
            }
            assert_eq!(starts.get(), 1);
        })
        .await;
    }

    /// Calls `step` again after each second, as a tray that also redraws its icon does, until it ends.
    async fn in_seconds<T>(limit: u32, mut step: impl AsyncFnMut() -> T) -> Option<T> {
        for _ in 0..limit {
            if let Ok(ended) = tokio::time::timeout(Duration::from_secs(1), step()).await {
                return Some(ended);
            }
        }
        None
    }

    #[tokio::test(start_paused = true)]
    async fn a_start_that_is_dropped_every_second_is_one_start_and_gives_up() {
        let (daemon, starts) = (Fake::default(), Cell::new(0));
        supervised(&daemon, &|| starts.set(starts.get() + 1), async |s| {
            s.start.timeout = Duration::from_secs(5);
            assert!(in_seconds(9, async || s.start().await).await.is_none());
            assert_eq!(starts.get(), 1, "5 s for it, and a pause of 5 s");
            assert!(in_seconds(1, async || s.start().await).await.is_none());
            assert!(starts.get() <= 2);
            let ended = in_seconds(40, async || s.start().await).await;
            assert_eq!(ended, Some(Err(Down::GaveUp)));
            assert_eq!(starts.get(), CRASH_LIMIT);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_hung_daemon_is_found_by_steps_dropped_every_second() {
        let daemon = Fake::default();
        daemon.running.replace(Some("1.0.0"));
        daemon.silent.set(true);
        supervised(&daemon, &|| panic!("it runs"), async |s| {
            s.start.timeout = Duration::from_secs(5);
            let ended = in_seconds(7, async || s.start().await).await;
            assert_eq!(ended, Some(Err(Down::NotAnswering)));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_old_daemon_is_not_waited_for_anew_after_each_drop() {
        let (daemon, starts) = (Fake::default(), Cell::new(0));
        daemon.running.replace(Some("1.0.0"));
        supervised(&daemon, &|| starts.set(starts.get() + 1), async |s| {
            let _lock = acquire(&s.home.paths(s.instance).unwrap(), "fake").unwrap();
            s.start().await.unwrap();
            daemon.running.replace(None);
            in_seconds(9, async || s.ended(Ended::Crashed).await).await;
            assert_eq!(starts.get(), 0);
            in_seconds(3, async || s.ended(Ended::Crashed).await).await;
            assert_eq!(starts.get(), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_wait_that_is_dropped_every_second_still_looks() {
        let daemon = Fake::default();
        daemon.running.replace(Some("1.0.0"));
        supervised(&daemon, &|| panic!("it runs"), async |s| {
            let found = in_seconds(6, async || s.wait(Down::Stopped).await).await;
            assert_eq!(found, Some(Ok(())));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_step_counts_a_crash_once() {
        let (daemon, ready) = (Fake::default(), Cell::new(true));
        let spawn = || {
            if ready.get() {
                daemon.running.replace(Some("1.0.0"));
            }
        };
        supervised(&daemon, &spawn, async |s| {
            s.start.timeout = Duration::from_secs(5);
            s.start().await.unwrap();
            daemon.running.replace(None);
            ready.set(false);
            for _ in 0..3 {
                let step = tokio::time::timeout(Duration::ZERO, s.ended(Ended::Crashed));
                assert!(step.await.is_err(), "still going");
            }
            ready.set(true);
            s.ended(Ended::Crashed).await.unwrap();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_daemon_that_is_there_after_all_is_taken_at_once() {
        let daemon = Fake::default();
        daemon.running.replace(Some("1.0.0"));
        supervised(&daemon, &|| panic!("it runs"), async |s| {
            let paths = s.home.paths(s.instance).unwrap();
            let _lock = acquire(&paths, "fake").unwrap();
            // Only the connection ended.
            let began = tokio::time::Instant::now();
            s.ended(Ended::Crashed).await.unwrap();
            assert_eq!(began.elapsed(), Duration::ZERO);
            // Someone else has started a new one, which can't be reached yet.
            daemon.running.replace(None);
            let ready = async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                daemon.running.replace(Some("1.0.0"));
            };
            tokio::join!(s.ended(Ended::Crashed), ready).0.unwrap();
            assert!(began.elapsed() < Duration::from_secs(2));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_daemon_on_its_way_out_is_waited_for_and_no_second_crash() {
        let daemon = Fake::default();
        daemon.running.replace(Some("1.0.0"));
        let spawn = || {
            daemon.running.replace(Some("1.0.0"));
        };
        supervised(&daemon, &spawn, async |s| {
            let lock = acquire(&s.home.paths(s.instance).unwrap(), "fake").unwrap();
            s.start().await.unwrap();
            daemon.closing.set(true);
            let gone = async {
                tokio::time::sleep(Duration::from_secs(8)).await;
                daemon.running.replace(None);
                daemon.closing.set(false);
                drop(lock);
            };
            tokio::join!(s.ended(Ended::Crashed), gone).0.unwrap();
            assert_eq!(s.crashes.0.len(), 1);
        })
        .await;
    }

    /// As one that writes a crash dump: it keeps its lock and its socket until that is done.
    #[tokio::test(start_paused = true)]
    async fn a_crashed_daemon_that_takes_long_to_die_is_started_again() {
        let daemon = Fake::default();
        daemon.running.replace(Some("1.0.0"));
        let spawn = || {
            daemon.running.replace(Some("1.0.0"));
        };
        supervised(&daemon, &spawn, async |s| {
            s.start.timeout = Duration::from_secs(5);
            let lock = acquire(&s.home.paths(s.instance).unwrap(), "fake").unwrap();
            s.start().await.unwrap();
            daemon.silent.set(true);
            let gone = async {
                tokio::time::sleep(Duration::from_secs(8)).await;
                daemon.running.replace(None);
                daemon.silent.set(false);
                drop(lock);
            };
            tokio::join!(s.ended(Ended::Crashed), gone).0.unwrap();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_daemon_that_stays_silent_after_a_crash_is_not_answering() {
        let daemon = Fake::default();
        daemon.running.replace(Some("1.0.0"));
        supervised(&daemon, &|| panic!("it runs"), async |s| {
            let _lock = acquire(&s.home.paths(s.instance).unwrap(), "fake").unwrap();
            s.start().await.unwrap();
            daemon.silent.set(true);
            let began = tokio::time::Instant::now();
            assert_eq!(s.ended(Ended::Crashed).await, Err(Down::NotAnswering));
            assert!(began.elapsed() >= s.stop.timeout);
            // Nobody asked it to stop.
            daemon.running.replace(None);
            assert_eq!(s.wait(Down::NotAnswering).await, Err(Down::GaveUp));
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_daemon_that_does_not_answer_is_not_one_that_gave_up() {
        let daemon = Fake::default();
        daemon.running.replace(Some("1.0.0"));
        daemon.silent.set(true);
        supervised(&daemon, &|| panic!("it runs"), async |s| {
            assert_eq!(s.start().await, Err(Down::NotAnswering));
            assert_eq!(s.wait(Down::GaveUp).await, Err(Down::NotAnswering));
            // Nothing holds the lock, so there is nothing to kill: tests/lifecycle.rs does that to a real daemon.
            let restarted = s.restart(Down::NotAnswering).await;
            assert_eq!(restarted, Err(Down::NotAnswering));
            assert_eq!(daemon.stops.get(), 1);
            // It answers again.
            daemon.silent.set(false);
            s.wait(Down::NotAnswering).await.unwrap();
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_restart_does_not_stop_the_daemon_it_started() {
        let daemon = Fake::default();
        daemon.running.replace(Some("2.0.0"));
        let spawn = || {
            daemon.running.replace(Some("1.0.0"));
        };
        supervised(&daemon, &spawn, async |s| {
            assert_eq!(s.start().await, Err(Down::NeedsRestart));
            let step = tokio::time::timeout(Duration::ZERO, s.restart(Down::NeedsRestart));
            assert!(step.await.is_err(), "still going");
            assert_eq!(*daemon.running.borrow(), Some("1.0.0"));
            s.restart(Down::NeedsRestart).await.unwrap();
            assert_eq!(daemon.stops.get(), 1);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_incompatible_daemon_is_stopped_only_when_asked() {
        let daemon = Fake::default();
        daemon.running.replace(Some("2.0.0"));
        let spawn = || {
            daemon.running.replace(Some("1.0.0"));
        };
        supervised(&daemon, &spawn, async |s| {
            assert_eq!(s.start().await, Err(Down::NeedsRestart));
            assert_eq!(s.wait(Down::GaveUp).await, Err(Down::NeedsRestart));
            assert_eq!(daemon.stops.get(), 0);
            s.restart(Down::NeedsRestart).await.unwrap();
            assert_eq!(daemon.stops.get(), 1);
            // It went by itself: nothing needs a restart now.
            daemon.running.replace(None);
            assert_eq!(s.wait(Down::NeedsRestart).await, Err(Down::Stopped));
        })
        .await;
    }
}
