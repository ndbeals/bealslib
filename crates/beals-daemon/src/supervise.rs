//! Keeping a program running: a tray's daemon, or a program started by a copy of itself.

use std::io;
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

use beals_instance::{Home, Instance};

use crate::{
    CompatError, Connect, Daemon, StartOptions, StopError, StopOptions, StopOutcome,
    connect_or_start, ensure_compatible, platform, stop_daemon, wait_stopped,
};

/// So many crashes within [`CRASH_WINDOW`] mean that a program can't stay up.
pub const CRASH_LIMIT: usize = 3;
pub const CRASH_WINDOW: Duration = Duration::from_secs(60);

/// How often [`Supervisor::wait`] looks for a daemon.
const LOOK: Duration = Duration::from_secs(5);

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
    /// It crashed or failed to start three times within 60 s.
    GaveUp,
    /// One is running, with an incompatible protocol.
    NeedsRestart,
}

/// Why one try to get a daemon failed.
enum Failed {
    Start,
    Incompatible,
}

/// Keeps the daemon of one instance running, for the program that shows it, such as a tray icon.
///
/// The app holds the connection and follows its own events. Each method here is a step that ends with a
/// connection to a compatible daemon, or with the reason there is none ([`Down`]). What went wrong is
/// logged. Dropping a step's future, to handle a click meanwhile, is fine: call [`start`](Self::start),
/// or the step again.
pub struct Supervisor<'a, D> {
    daemon: &'a D,
    home: &'a Home,
    instance: &'a Instance,
    protocol: &'a str,
    start: StartOptions<'a>,
    stop: StopOptions,
    crashes: CrashLoop,
}

impl<'a, D: Daemon> Supervisor<'a, D> {
    /// For the daemon that holds the lock `lock_stem`, and clients that speak `protocol` (see
    /// [`ensure_compatible`]). `start.timeout` also limits the wait for the daemon's info.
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
        }
    }

    /// Connects, starting the daemon if it isn't running. A failed start is tried again, and counts as a crash.
    ///
    /// # Errors
    ///
    /// `Down::GaveUp` or `Down::NeedsRestart`.
    pub async fn start(&mut self) -> Result<D::Client, Down> {
        loop {
            let started =
                connect_or_start(self.daemon, self.home, self.instance, &self.start).await;
            let failed = match started {
                Ok(client) => match self.check(client).await {
                    Ok(client) => return Ok(client),
                    Err(failed) => failed,
                },
                Err(e) => {
                    tracing::warn!("{e}");
                    Failed::Start
                }
            };
            match failed {
                Failed::Incompatible => return Err(Down::NeedsRestart),
                Failed::Start if self.crashes.crashed(Instant::now()) => return Err(Down::GaveUp),
                Failed::Start => {}
            }
        }
    }

    /// What follows when the connection has ended: after a crash, the daemon is started again. Drop the
    /// client first.
    ///
    /// Don't call it while the user's session ends (`beals_platform::SessionEvent::Ending`): the
    /// daemon stops then too, and mustn't come back.
    ///
    /// # Errors
    ///
    /// `Down::Stopped` when it was asked to stop, else as [`start`](Self::start).
    pub async fn ended(&mut self, how: Ended) -> Result<D::Client, Down> {
        if how == Ended::Requested {
            return Err(Down::Stopped);
        }
        if self.crashes.crashed(Instant::now()) {
            return Err(Down::GaveUp);
        }
        // One that is still on its way out holds its lock, and a new one would end with "already running".
        if let Ok(paths) = self.home.paths(self.instance)
            && let Err(e) = wait_stopped(&paths, self.stop.lock_stem, self.stop.timeout).await
        {
            tracing::warn!("waiting for the old daemon: {e}");
        }
        self.start().await
    }

    /// Waits for as long as there is no daemon because of `down`, looking every 5 s. It never starts one.
    ///
    /// # Errors
    ///
    /// The new reason, when that changes: an incompatible daemon came, or it went.
    pub async fn wait(&mut self, down: Down) -> Result<D::Client, Down> {
        loop {
            tokio::time::sleep(LOOK).await;
            let now = match self.daemon.connect(self.instance).await {
                Ok(client) => match self.check(client).await {
                    Ok(client) => {
                        self.crashes = CrashLoop::default();
                        return Ok(client);
                    }
                    Err(Failed::Incompatible) => Down::NeedsRestart,
                    Err(Failed::Start) => continue,
                },
                Err(Connect::NotRunning) if down == Down::NeedsRestart => Down::Stopped,
                Err(_) => continue,
            };
            if now != down {
                return Err(now);
            }
        }
    }

    /// Starts the daemon because the user asked for it: forgets earlier crashes, and first stops an incompatible
    /// one.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start). `Down::NeedsRestart` when the incompatible one could not be stopped.
    pub async fn restart(&mut self, down: Down) -> Result<D::Client, Down> {
        self.crashes = CrashLoop::default();
        if down == Down::NeedsRestart
            && let Err(e) = self.stop().await
        {
            tracing::warn!("could not stop the old daemon: {e}");
        }
        self.start().await
    }

    /// Stops the daemon, for a tray's Quit: [`stop_daemon`] with its default limit.
    ///
    /// # Errors
    ///
    /// As [`stop_daemon`].
    pub async fn stop(&self) -> Result<StopOutcome, StopError<D::Error>> {
        stop_daemon(self.daemon, self.home, self.instance, &self.stop).await
    }

    async fn check(&self, client: D::Client) -> Result<D::Client, Failed> {
        let info = ensure_compatible(self.daemon, &client, self.protocol);
        match tokio::time::timeout(self.start.timeout, info).await {
            Ok(Ok(_)) => Ok(client),
            Ok(Err(e)) => {
                tracing::warn!("{e}");
                Err(match e {
                    CompatError::Incompatible { .. } => Failed::Incompatible,
                    CompatError::Protocol(_) => Failed::Start,
                })
            }
            Err(_) => {
                tracing::warn!("the daemon accepted the connection but doesn't answer");
                Err(Failed::Start)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use beals_instance::App;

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
        silent: Cell<bool>,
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
            let running = *self.running.borrow();
            Ok(running.ok_or(io::ErrorKind::BrokenPipe)?.to_owned())
        }
        fn protocol_of(info: &String) -> &str {
            info
        }
        async fn shutdown(&self, (): &()) -> io::Result<()> {
            self.stops.set(self.stops.get() + 1);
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

    #[tokio::test(start_paused = true)]
    async fn a_daemon_that_never_starts_or_never_answers_ends_in_giving_up() {
        let (daemon, starts) = (Fake::default(), Cell::new(0));
        supervised(&daemon, &|| starts.set(starts.get() + 1), async |s| {
            assert_eq!(s.start().await, Err(Down::GaveUp));
            assert_eq!(starts.get(), CRASH_LIMIT);
        })
        .await;
        daemon.running.replace(Some("1.0.0"));
        daemon.silent.set(true);
        supervised(&daemon, &|| panic!("it runs"), async |s| {
            assert_eq!(s.start().await, Err(Down::GaveUp));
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
