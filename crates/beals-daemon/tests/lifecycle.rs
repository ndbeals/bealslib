//! The daemon lifecycle end to end, against the real `beals-test-daemon` binary. Every test uses
//! its own non-default instance, stops its daemon and removes the instance directory, even on
//! failure.

use std::cell::{Cell, RefCell};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use beals_daemon::{
    Connect, DEFAULT_STOP_TIMEOUT, Daemon, Down, EXIT_ALREADY_RUNNING, Ended, ExeSpec, StartError,
    StartOptions, Started, StopError, StopOptions, StopOutcome, Supervisor, connect_or_start,
    daemon_command, ensure_compatible, force_stop, protocol_compatible, spawn_detached,
    stop_daemon, wait_stopped,
};
use beals_instance::{
    App, Home, Instance, InstanceLock, LockState, Paths, acquire, pid_file, probe,
};

const STEM: &str = "beals-test-daemon";
const WAIT: Duration = Duration::from_secs(10);
const SPEC: ExeSpec = ExeSpec {
    name: "beals-test-daemon",
    env_var: "BEALS_TEST_DAEMON_PATH",
};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn app() -> App {
    App::new("beals-test-daemon", "beals-test", "BEALS_TEST")
}

/// The test daemon's folders, in the same temp folder it uses (the child inherits the temp
/// folder), so the tests leave the account's own folders alone.
fn home() -> Home {
    Home::at(app(), &std::env::temp_dir().join("beals-test-daemon")).unwrap()
}

/// The account's real folders, where a daemon started with `--act-for-invoker` works.
#[cfg(unix)]
fn real_home() -> Home {
    Home::new(app()).unwrap()
}

fn test_daemon_exe() -> String {
    std::env::var("CARGO_BIN_EXE_beals-test-daemon").unwrap()
}

fn opts() -> StartOptions<'static> {
    let mut o = StartOptions::new(SPEC);
    o.explicit_exe = Some(test_daemon_exe().into());
    o
}

/// Talks to the test daemon over its port file.
struct TestDaemon {
    home: Home,
}

fn request(addr: SocketAddr, line: &str) -> io::Result<String> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    writeln!(stream, "{line}")?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    Ok(reply.trim().to_owned())
}

fn port_addr(paths: &Paths) -> Option<SocketAddr> {
    let port = std::fs::read_to_string(paths.instance_dir.join("beals-test-daemon.port")).ok()?;
    Some(SocketAddr::from((
        [127, 0, 0, 1],
        port.trim().parse().ok()?,
    )))
}

impl TestDaemon {
    fn try_connect(&self, instance: &Instance) -> Result<SocketAddr, Connect<io::Error>> {
        let paths = self.home.paths(instance).map_err(Connect::Failed)?;
        let addr = port_addr(&paths).ok_or(Connect::NotRunning)?;
        match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
            Ok(_) => Ok(addr),
            // Windows takes 2 s to refuse a port that nobody listens on, as after a killed daemon.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::TimedOut
                ) =>
            {
                Err(Connect::NotRunning)
            }
            Err(e) => Err(Connect::Failed(e)),
        }
    }
}

impl Daemon for TestDaemon {
    type Client = SocketAddr;
    type Error = io::Error;
    type Info = String;

    fn connect(
        &self,
        instance: &Instance,
    ) -> impl Future<Output = Result<SocketAddr, Connect<io::Error>>> {
        std::future::ready(self.try_connect(instance))
    }

    fn info(&self, client: &SocketAddr) -> impl Future<Output = io::Result<String>> {
        std::future::ready(request(*client, "protocol"))
    }

    fn protocol_of(info: &String) -> &str {
        info
    }

    fn shutdown(&self, client: &SocketAddr) -> impl Future<Output = io::Result<()>> {
        std::future::ready(request(*client, "shutdown").map(drop))
    }
}

/// A unique non-default instance; on drop, shuts down any daemon still running and removes the
/// instance directory.
struct TestInstance {
    instance: Instance,
    daemon: TestDaemon,
}

impl TestInstance {
    fn new() -> TestInstance {
        TestInstance::with(home())
    }

    fn with(home: Home) -> TestInstance {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("t-{}-{n}", std::process::id());
        TestInstance {
            instance: Instance::new(&name).unwrap(),
            daemon: TestDaemon { home },
        }
    }

    fn paths(&self) -> Paths {
        self.daemon.home.paths(&self.instance).unwrap()
    }
}

impl Drop for TestInstance {
    fn drop(&mut self) {
        let paths = self.paths();
        if let Some(addr) = port_addr(&paths) {
            let _ = request(addr, "shutdown");
        }
        let deadline = Instant::now() + WAIT;
        while !matches!(probe(&paths, STEM), Ok(LockState::Free)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        // A just-exited daemon may still hold a file for a moment.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&paths.instance_dir).is_ok() || !paths.instance_dir.exists()
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[tokio::test]
async fn connect_or_start_starts_then_reuses() {
    let t = TestInstance::new();
    let home = home();
    let first = connect_or_start(&t.daemon, &home, &t.instance, &opts())
        .await
        .unwrap();
    assert_eq!(
        ensure_compatible(&t.daemon, &first, "0.1.3").await.unwrap(),
        "0.1.0"
    );
    assert!(ensure_compatible(&t.daemon, &first, "0.2.0").await.is_err());
    let LockState::Held { pid: Some(pid) } = probe(&t.paths(), STEM).unwrap() else {
        panic!("the daemon should hold the lock");
    };
    // A second call finds the running daemon and starts nothing.
    let second = connect_or_start(&t.daemon, &home, &t.instance, &opts())
        .await
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(
        probe(&t.paths(), STEM).unwrap(),
        LockState::Held { pid: Some(pid) }
    );
}

#[tokio::test]
async fn a_lost_start_race_still_connects() {
    let t = TestInstance::new();
    let home = home();
    let o = opts();
    let (a, b) = tokio::join!(
        connect_or_start(&t.daemon, &home, &t.instance, &o),
        connect_or_start(&t.daemon, &home, &t.instance, &o),
    );
    // The loser exits with code 3 (see `a_second_daemon_exits_with_the_already_running_code`);
    // its start keeps connecting to the winner.
    assert_eq!(a.unwrap(), b.unwrap());
    assert!(matches!(
        probe(&t.paths(), STEM).unwrap(),
        LockState::Held { .. }
    ));
    stop_daemon(&t.daemon, &home, &t.instance, &StopOptions::new(STEM))
        .await
        .unwrap();
    assert_eq!(probe(&t.paths(), STEM).unwrap(), LockState::Free);
}

/// A daemon that is still stopping holds its lock, but can't be reached: the start waits for it and then
/// brings up a new one.
#[tokio::test]
async fn a_start_while_another_daemon_stops_brings_up_a_new_one() {
    let t = TestInstance::new();
    let stopping = acquire(&t.paths(), STEM).unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        drop(stopping);
    });
    let starts = AtomicU32::new(0);
    let hook = |mut cmd: std::process::Command| {
        starts.fetch_add(1, Ordering::Relaxed);
        spawn_detached(&mut cmd).map(Started::Child)
    };
    let mut o = opts();
    o.hook = Some(&hook);
    o.timeout = WAIT;
    let client = connect_or_start(&t.daemon, &home(), &t.instance, &o)
        .await
        .unwrap();
    release.join().unwrap();
    assert_eq!(
        ensure_compatible(&t.daemon, &client, "0.1.0")
            .await
            .unwrap(),
        "0.1.0"
    );
    assert!(starts.load(Ordering::Relaxed) > 1);
}

/// The loser of a start race is a second daemon process: run one while the first holds the lock.
#[tokio::test]
async fn a_second_daemon_exits_with_the_already_running_code() {
    let t = TestInstance::new();
    connect_or_start(&t.daemon, &home(), &t.instance, &opts())
        .await
        .unwrap();
    let exe = test_daemon_exe();
    // `--exit-after-lock 0` so that a broken lock ends the daemon instead of hanging the test.
    let status = daemon_command(&t.instance, exe.as_ref())
        .args(["--exit-after-lock", "0"])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(EXIT_ALREADY_RUNNING));
    assert_eq!(EXIT_ALREADY_RUNNING, 3);
}

#[tokio::test]
async fn a_missing_exe_is_a_spawn_error() {
    let t = TestInstance::new();
    let mut o = StartOptions::new(ExeSpec {
        name: "beals-no-such-daemon",
        env_var: "BEALS_NO_SUCH_DAEMON_PATH",
    });
    o.timeout = Duration::from_secs(1);
    let err = connect_or_start(&t.daemon, &home(), &t.instance, &o)
        .await
        .unwrap_err();
    let StartError::Spawn(e) = &err else {
        panic!("expected Spawn, got {err}");
    };
    assert_eq!(e.kind(), io::ErrorKind::NotFound);
    assert!(
        err.to_string()
            .starts_with("could not start the daemon: daemon executable not found; tried "),
        "{err}"
    );
}

#[tokio::test]
async fn early_exit_is_reported_with_its_code() {
    let t = TestInstance::new();
    let hook = |mut cmd: std::process::Command| {
        cmd.args(["--exit-after-lock", "0"]);
        spawn_detached(&mut cmd).map(Started::Child)
    };
    let mut o = opts();
    o.hook = Some(&hook);
    let started = Instant::now();
    let err = connect_or_start(&t.daemon, &home(), &t.instance, &o)
        .await
        .unwrap_err();
    assert!(
        matches!(err, StartError::Exited { code: Some(0), .. }),
        "{err}"
    );
    assert!(started.elapsed() < o.timeout);
}

/// A daemon that takes its lock and never listens: the start times out, and the daemon it
/// started is gone once its own timer ends.
#[tokio::test]
async fn a_daemon_that_never_listens_is_a_timeout() {
    let t = TestInstance::new();
    let paths = t.paths();
    let hook = |mut cmd: std::process::Command| {
        cmd.args(["--exit-after-lock", "2000"]);
        let child = spawn_detached(&mut cmd)?;
        // The start's deadline begins after the hook: wait for the lock so a slow start can't
        // make the daemon miss the timeout window.
        let deadline = Instant::now() + WAIT;
        while !matches!(probe(&paths, STEM), Ok(LockState::Held { .. })) {
            assert!(Instant::now() < deadline, "the daemon never took its lock");
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(Started::Child(child))
    };
    let mut o = opts();
    o.hook = Some(&hook);
    o.timeout = Duration::from_millis(100);
    let err = connect_or_start(&t.daemon, &home(), &t.instance, &o)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, StartError::Timeout { after, .. } if *after == o.timeout),
        "{err}"
    );
    // It was running, holding the lock, when the start gave up.
    assert!(matches!(
        probe(&t.paths(), STEM).unwrap(),
        LockState::Held { .. }
    ));
    wait_stopped(&t.paths(), STEM, WAIT).await.unwrap();
    assert_eq!(probe(&t.paths(), STEM).unwrap(), LockState::Free);
}

#[tokio::test]
async fn stop_daemon_stops_and_frees_the_lock() {
    let t = TestInstance::new();
    let home = home();
    connect_or_start(&t.daemon, &home, &t.instance, &opts())
        .await
        .unwrap();
    let outcome = stop_daemon(&t.daemon, &home, &t.instance, &StopOptions::new(STEM))
        .await
        .unwrap();
    assert_eq!(outcome, StopOutcome::Stopped);
    assert_eq!(probe(&t.paths(), STEM).unwrap(), LockState::Free);
}

#[tokio::test]
async fn stop_reports_a_tray_that_stays_open() {
    let t = TestInstance::new();
    let home = home();
    connect_or_start(&t.daemon, &home, &t.instance, &opts())
        .await
        .unwrap();
    let tray = acquire(&t.paths(), "beals-test-tray").unwrap();
    let mut stop = StopOptions::new(STEM);
    stop.tray = Some(("beals-test-tray", Duration::from_millis(300)));
    let outcome = stop_daemon(&t.daemon, &home, &t.instance, &stop)
        .await
        .unwrap();
    assert_eq!(outcome, StopOutcome::StoppedTrayOpen);
    drop(tray);
}

#[tokio::test]
async fn stop_when_not_running_is_not_running() {
    let t = TestInstance::new();
    let outcome = stop_daemon(&t.daemon, &home(), &t.instance, &StopOptions::new(STEM))
        .await
        .unwrap();
    assert_eq!(outcome, StopOutcome::NotRunning);
}

/// As a daemon that hangs with its queue full looks on macOS.
#[tokio::test]
async fn stop_never_calls_a_daemon_that_holds_its_lock_not_running() {
    let t = TestInstance::new();
    let lock = acquire(&t.paths(), STEM).unwrap();
    let mut stop = StopOptions::new(STEM);
    stop.timeout = Duration::from_millis(300);
    let error = stop_daemon(&t.daemon, &home(), &t.instance, &stop).await;
    assert!(matches!(error, Err(StopError::Timeout)), "{error:?}");
    drop(lock);
}

/// Can't be reached until `from`, and doesn't stop when asked.
struct Stuck {
    from: Instant,
}

impl Daemon for Stuck {
    type Client = ();
    type Error = io::Error;
    type Info = String;

    async fn connect(&self, _: &Instance) -> Result<(), Connect<io::Error>> {
        if Instant::now() < self.from {
            return Err(Connect::NotRunning);
        }
        Ok(())
    }

    async fn info(&self, (): &()) -> io::Result<String> {
        Ok(String::new())
    }

    fn protocol_of(info: &String) -> &str {
        info
    }

    async fn shutdown(&self, (): &()) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn stop_has_one_timeout_for_reaching_the_daemon_and_its_exit() {
    let t = TestInstance::new();
    let lock = acquire(&t.paths(), STEM).unwrap();
    let mut stop = StopOptions::new(STEM);
    stop.timeout = Duration::from_secs(2);
    let start = Instant::now();
    let from = start + Duration::from_secs(1);
    let error = stop_daemon(&Stuck { from }, &home(), &t.instance, &stop).await;
    let took = start.elapsed();
    assert!(matches!(error, Err(StopError::Timeout)), "{error:?}");
    // With a timeout for each it would be 3 s.
    assert!(
        took >= stop.timeout && took < Duration::from_millis(2800),
        "{took:?}"
    );
    drop(lock);
}

/// Closes every request and then goes, if it holds a lock.
struct Closing {
    lock: RefCell<Option<InstanceLock>>,
    lasts: Duration,
}

impl Daemon for Closing {
    type Client = ();
    type Error = io::Error;
    type Info = String;

    async fn connect(&self, _: &Instance) -> Result<(), Connect<io::Error>> {
        Ok(())
    }

    async fn info(&self, (): &()) -> io::Result<String> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn protocol_of(info: &String) -> &str {
        info
    }

    async fn shutdown(&self, (): &()) -> io::Result<()> {
        let lock = self.lock.take();
        let lasts = self.lasts;
        tokio::spawn(async move {
            tokio::time::sleep(lasts).await;
            drop(lock);
        });
        Err(io::ErrorKind::BrokenPipe.into())
    }
}

/// Two stops at once are enough for that: the second one's request meets a closed connection.
#[tokio::test]
async fn a_request_that_fails_is_an_error_only_if_the_daemon_stays() {
    let t = TestInstance::new();
    let mut stop = StopOptions::new(STEM);
    stop.timeout = Duration::from_secs(1);
    let run = async |lasts| {
        let lock = acquire(&t.paths(), STEM).unwrap();
        let lock = RefCell::new(Some(lock));
        stop_daemon(&Closing { lock, lasts }, &home(), &t.instance, &stop).await
    };
    let outcome = run(Duration::from_millis(300)).await;
    assert!(matches!(outcome, Ok(StopOutcome::Stopped)), "{outcome:?}");
    let error = run(Duration::from_secs(2)).await;
    assert!(matches!(error, Err(StopError::Shutdown(_))), "{error:?}");
}

/// Takes the connection and never answers.
struct Hung;

impl Daemon for Hung {
    type Client = ();
    type Error = io::Error;
    type Info = String;

    async fn connect(&self, _: &Instance) -> Result<(), Connect<io::Error>> {
        Ok(())
    }

    async fn info(&self, (): &()) -> io::Result<String> {
        std::future::pending().await
    }

    fn protocol_of(info: &String) -> &str {
        info
    }

    async fn shutdown(&self, (): &()) -> io::Result<()> {
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn a_stop_does_not_wait_for_ever_for_a_hung_daemon() {
    let t = TestInstance::new();
    let lock = acquire(&t.paths(), STEM).unwrap();
    let start = tokio::time::Instant::now();
    let error = stop_daemon(&Hung, &home(), &t.instance, &StopOptions::new(STEM)).await;
    assert!(matches!(error, Err(StopError::Timeout)), "{error:?}");
    assert_eq!(start.elapsed(), DEFAULT_STOP_TIMEOUT);
    drop(lock);
}

#[tokio::test]
async fn wait_stopped_returns_once_the_daemon_has_exited() {
    let t = TestInstance::new();
    let client = connect_or_start(&t.daemon, &home(), &t.instance, &opts())
        .await
        .unwrap();
    t.daemon.shutdown(&client).await.unwrap();
    wait_stopped(&t.paths(), STEM, WAIT).await.unwrap();
    assert_eq!(probe(&t.paths(), STEM).unwrap(), LockState::Free);
}

#[tokio::test]
async fn a_hook_returning_elsewhere_is_waited_on() {
    let t = TestInstance::new();
    let hook = |mut cmd: std::process::Command| {
        // Started by something else: there is no child to hand back.
        drop(spawn_detached(&mut cmd)?);
        Ok(Started::Elsewhere)
    };
    let mut o = opts();
    o.hook = Some(&hook);
    connect_or_start(&t.daemon, &home(), &t.instance, &o)
        .await
        .unwrap();
    assert!(matches!(
        probe(&t.paths(), STEM).unwrap(),
        LockState::Held { .. }
    ));
}

#[tokio::test]
async fn force_stop_kills_the_verified_daemon() {
    let t = TestInstance::new();
    connect_or_start(&t.daemon, &home(), &t.instance, &opts())
        .await
        .unwrap();
    let started = Instant::now();
    assert_eq!(
        force_stop(&t.paths(), STEM, &SPEC).unwrap(),
        StopOutcome::Stopped
    );
    assert_eq!(probe(&t.paths(), STEM).unwrap(), LockState::Free);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

/// As a tray's `Supervisor` does: the next daemon has the lock before anyone sees it free.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn force_stop_does_not_wait_for_the_next_daemon() {
    let t = TestInstance::new();
    connect_or_start(&t.daemon, &home(), &t.instance, &opts())
        .await
        .unwrap();
    let paths = t.paths();
    let next = std::thread::spawn(move || {
        loop {
            if let Ok(lock) = acquire(&paths, STEM) {
                break lock;
            }
        }
    });
    let result = force_stop(&t.paths(), STEM, &SPEC);
    drop(next.join().unwrap());
    assert!(matches!(result, Ok(StopOutcome::Stopped)), "{result:?}");
}

/// An update replaces the daemon's file while it runs: it can still be stopped, and the client that
/// started it keeps no dead entry in the process table.
#[cfg(unix)]
#[tokio::test]
async fn force_stop_kills_a_daemon_whose_file_was_deleted() {
    let t = TestInstance::new();
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join(SPEC.name);
    std::fs::copy(test_daemon_exe(), &exe).unwrap();
    let mut o = opts();
    o.explicit_exe = Some(exe.clone());
    connect_or_start(&t.daemon, &home(), &t.instance, &o)
        .await
        .unwrap();
    let LockState::Held { pid: Some(pid) } = probe(&t.paths(), STEM).unwrap() else {
        panic!("the daemon should hold the lock");
    };
    std::fs::remove_file(&exe).unwrap();
    assert_eq!(
        force_stop(&t.paths(), STEM, &SPEC).unwrap(),
        StopOutcome::Stopped
    );
    assert_reaped(pid);
}

/// The child `pid` is no longer in the process table, or soon isn't.
#[cfg(unix)]
fn assert_reaped(pid: u32) {
    let pid = rustix::process::Pid::from_raw(pid.cast_signed()).unwrap();
    let deadline = Instant::now() + WAIT;
    while rustix::process::test_kill_process(pid).is_ok() {
        assert!(Instant::now() < deadline, "pid {pid:?} was never reaped");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_dropped_start_leaves_no_dead_entry_in_the_process_table() {
    let t = TestInstance::new();
    let pid = AtomicU32::new(0);
    let hook = |mut cmd: std::process::Command| {
        cmd.args(["--exit-after-lock", "300"]);
        let child = spawn_detached(&mut cmd)?;
        pid.store(child.id(), Ordering::Relaxed);
        Ok(Started::Child(child))
    };
    let mut o = opts();
    o.hook = Some(&hook);
    let home = home();
    let start = connect_or_start(&t.daemon, &home, &t.instance, &o);
    let start = tokio::time::timeout(Duration::from_millis(100), start).await;
    assert!(start.is_err(), "it never listens");
    assert_reaped(pid.load(Ordering::Relaxed));
}

#[tokio::test]
async fn a_supervisor_brings_back_a_killed_daemon_and_not_a_stopped_one() {
    let t = TestInstance::new();
    let home = home();
    let mut supervisor = Supervisor::new(&t.daemon, &home, &t.instance, "0.1.0", STEM, opts());
    let pid = || match probe(&t.paths(), STEM).unwrap() {
        LockState::Held { pid } => pid.unwrap(),
        LockState::Free => panic!("the daemon should hold the lock"),
    };
    supervisor.start().await.unwrap();
    let first = pid();
    force_stop(&t.paths(), STEM, &SPEC).unwrap();
    supervisor.ended(Ended::Crashed).await.unwrap();
    assert_ne!(pid(), first);
    assert_eq!(supervisor.stop().await.unwrap(), StopOutcome::Stopped);
    assert_eq!(supervisor.ended(Ended::Requested).await, Err(Down::Stopped));
    assert_eq!(probe(&t.paths(), STEM).unwrap(), LockState::Free);
}

/// What a hung daemon still does with a shutdown request.
#[derive(Clone, Copy, Default)]
enum Asked {
    #[default]
    SaysNothing,
    /// But it doesn't get done with it.
    SaysYes,
    SaysYesAndGoes,
}

/// The test daemon, but the first ones of an instance hang. The clock is paused while one doesn't answer, and
/// runs again for the start of the next.
struct Hangs<'a> {
    daemon: &'a TestDaemon,
    /// How many daemons hang from now on.
    hung: Cell<u32>,
    /// For the first request only.
    asked: Cell<Asked>,
    paused: Cell<bool>,
}

impl Hangs<'_> {
    async fn hang(&self) {
        if !self.paused.replace(true) {
            tokio::time::pause();
        }
        std::future::pending().await
    }

    fn next(&self) {
        self.hung.set(self.hung.get().saturating_sub(1));
        if self.paused.replace(false) {
            tokio::time::resume();
        }
    }
}

impl Daemon for Hangs<'_> {
    type Client = (SocketAddr, Paths);
    type Error = io::Error;
    type Info = String;

    async fn connect(&self, instance: &Instance) -> Result<Self::Client, Connect<io::Error>> {
        let paths = self.daemon.home.paths(instance).map_err(Connect::Failed)?;
        Ok((self.daemon.connect(instance).await?, paths))
    }

    async fn info(&self, (addr, _): &Self::Client) -> io::Result<String> {
        if self.hung.get() > 0 {
            self.hang().await;
        }
        self.daemon.info(addr).await
    }

    fn protocol_of(info: &String) -> &str {
        info
    }

    async fn shutdown(&self, (addr, paths): &Self::Client) -> io::Result<()> {
        match self.asked.take() {
            Asked::SaysNothing => self.hang().await,
            Asked::SaysYes => {}
            Asked::SaysYesAndGoes => {
                self.daemon.shutdown(addr).await?;
                // Here, as the paused clock would run ahead of a real exit.
                while probe(paths, STEM)? != LockState::Free {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        Ok(())
    }
}

/// Restarts a daemon that hangs, as `hung` of them do, twice if need be, with a supervisor that takes it for `exe`.
/// Gives what came of it, and whether the old daemon is still there.
async fn restart_a_hung_daemon(exe: ExeSpec, hung: u32, asked: Asked) -> (Result<(), Down>, bool) {
    let t = TestInstance::new();
    let home = home();
    connect_or_start(&t.daemon, &home, &t.instance, &opts())
        .await
        .unwrap();
    let old = probe(&t.paths(), STEM).unwrap();
    let daemon = Hangs {
        daemon: &t.daemon,
        hung: Cell::new(hung),
        asked: Cell::new(asked),
        paused: Cell::new(false),
    };
    let hook = |mut cmd: std::process::Command| {
        daemon.next();
        spawn_detached(&mut cmd).map(Started::Child)
    };
    let mut start = opts();
    start.exe = exe;
    start.hook = Some(&hook);
    let mut supervisor = Supervisor::new(&daemon, &home, &t.instance, "0.1.0", STEM, start);
    let down = supervisor.start().await.unwrap_err();
    assert_eq!(down, Down::NotAnswering);
    let mut restarted = supervisor.restart(down).await;
    if let Err(down) = restarted {
        restarted = supervisor.restart(down).await;
    }
    let restarted = restarted.map(drop);
    (restarted, probe(&t.paths(), STEM).unwrap() == old)
}

#[tokio::test]
async fn a_supervisor_asked_to_restart_a_hung_daemon_kills_it() {
    let restarted = restart_a_hung_daemon(SPEC, 1, Asked::SaysNothing).await;
    assert_eq!(restarted, (Ok(()), false));
}

/// The first one's yes to the shutdown is no reason to spare the second.
#[tokio::test]
async fn a_restart_kills_a_hung_daemon_that_came_after_one_that_stopped() {
    let restarted = restart_a_hung_daemon(SPEC, 2, Asked::SaysYesAndGoes).await;
    assert_eq!(restarted, (Ok(()), false));
}

#[tokio::test]
async fn a_restart_never_kills_a_daemon_that_is_shutting_down() {
    let left = (Err(Down::NotAnswering), true);
    assert_eq!(restart_a_hung_daemon(SPEC, 1, Asked::SaysYes).await, left);
}

#[tokio::test]
async fn a_hung_daemon_that_can_not_be_proven_to_be_one_stays() {
    let exe = ExeSpec {
        name: "another-daemon",
        ..SPEC
    };
    let left = (Err(Down::NotAnswering), true);
    assert_eq!(
        restart_a_hung_daemon(exe, 1, Asked::SaysNothing).await,
        left
    );
}

/// A long-running process that is not the daemon.
fn sleeper() -> std::process::Child {
    let mut cmd = if cfg!(windows) {
        let mut c = std::process::Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]);
        c
    } else {
        let mut c = std::process::Command::new("sleep");
        c.arg("30");
        c
    };
    cmd.stdout(std::process::Stdio::null()).spawn().unwrap()
}

#[test]
fn force_stop_refuses_a_pid_that_is_not_the_daemon() {
    let t = TestInstance::new();
    let paths = t.paths();
    let lock = acquire(&paths, STEM).unwrap();
    let mut child = sleeper();
    std::fs::write(pid_file(&paths, STEM), child.id().to_string()).unwrap();
    let result = force_stop(&paths, STEM, &SPEC);
    let alive = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();
    drop(lock);
    assert!(
        matches!(&result, Err(StopError::UnverifiedPid { pid, .. }) if *pid == child.id()),
        "{result:?}"
    );
    let text = result.unwrap_err().to_string();
    assert!(text.contains("(not beals-test-daemon"), "{text}");
    assert!(alive, "force_stop killed a process that is not the daemon");
}

#[test]
fn force_stop_when_free_is_not_running() {
    let t = TestInstance::new();
    assert_eq!(
        force_stop(&t.paths(), STEM, &SPEC).unwrap(),
        StopOutcome::NotRunning
    );
}

#[test]
fn protocol_compatibility_follows_semver_with_0x_minors_breaking() {
    for (ours, theirs, ok) in [
        ("0.1.0", "0.1.5", true),
        ("0.1.0", "0.2.0", false),
        ("1.2.0", "1.9.0", true),
        ("1.0.0", "2.0.0", false),
        ("1.0.0", "1.0", false),
        ("1.0.0", "x.y.z", false),
    ] {
        assert_eq!(protocol_compatible(ours, theirs), ok, "{ours} vs {theirs}");
    }
}

/// Real root, real `sudo`: the daemon runs as root with `--act-for-invoker` and everything it
/// makes still belongs to us. Then, with the config folder replaced by our symlink to a scratch
/// folder, the root daemon must refuse to start and leave that folder alone. Skips itself unless
/// `BEALS_SUDO_TESTS=1`; with it set, a missing `sudo -n` fails the test. Its config folder is
/// the real one for the test app (`beals-test-daemon`); it removes `saved.toml` and the folder
/// again.
#[cfg(unix)]
#[tokio::test]
#[ignore = "runs a daemon as root through sudo"]
async fn live_root_daemon_acts_for_the_user() {
    use beals_instance::lock_file;
    use std::os::unix::fs::MetadataExt;
    use std::process::{Command, Stdio};

    if std::env::var_os("BEALS_SUDO_TESTS").is_none_or(|v| v != "1") {
        eprintln!("skipped: BEALS_SUDO_TESTS=1 is not set");
        return;
    }
    let sudo_ok = Command::new("sudo")
        .args(["-n", "true"])
        .stderr(Stdio::null())
        .status();
    // Asked to run (CI sets the variable) but unable to: fail, so a green run proves it ran.
    assert!(
        sudo_ok.is_ok_and(|s| s.success()),
        "BEALS_SUDO_TESTS=1 is set but passwordless sudo is not available"
    );
    let t = TestInstance::with(real_home());
    let home = real_home();
    let mut child = Command::new("sudo")
        .args(["-n", &test_daemon_exe(), "--instance", t.instance.name()])
        .arg("--act-for-invoker")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let paths = t.paths();
    let deadline = Instant::now() + WAIT;
    let client = loop {
        if let Ok(client) = t.daemon.connect(&t.instance).await {
            break client;
        }
        assert!(
            Instant::now() < deadline,
            "the root daemon never became reachable"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(matches!(
        probe(&paths, STEM).unwrap(),
        LockState::Held { .. }
    ));
    // The PID file exists only while the daemon runs, so check both files now. The PID file
    // appears just after the lock is taken, and both files are the user's from the moment they are
    // made: wait for the PID file.
    let uid = rustix::process::getuid().as_raw();
    let running = [lock_file(&paths, STEM), pid_file(&paths, STEM)];
    while !running
        .iter()
        .all(|p| std::fs::metadata(p).is_ok_and(|m| m.uid() == uid))
    {
        assert!(
            Instant::now() < deadline,
            "the lock and PID files never became ours"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(t.daemon.info(&client).await.unwrap(), "0.1.0");
    let outcome = stop_daemon(&t.daemon, &home, &t.instance, &StopOptions::new(STEM))
        .await
        .unwrap();
    assert_eq!(outcome, StopOutcome::Stopped);
    child.wait().unwrap();

    let saved = home.config_base().join("saved.toml");
    // The daemon may have made the config folder's parent too.
    let config_parent = home.config_base().parent().unwrap().to_owned();
    for path in [&paths.instance_dir, &config_parent, &saved] {
        let owner = std::fs::metadata(path).unwrap().uid();
        assert_eq!(owner, uid, "{} is owned by uid {owner}", path.display());
    }
    std::fs::remove_file(&saved).unwrap();

    // Our symlink where the daemon makes its config folder, to a folder of ours with a canary.
    let config = home.config_base().to_owned();
    std::fs::remove_dir(&config).unwrap(); // left empty by the run above
    let scratch = tempfile::tempdir().unwrap();
    let canary = scratch.path().join("canary");
    std::fs::write(&canary, "keep").unwrap();
    std::os::unix::fs::symlink(scratch.path(), &config).unwrap();
    struct Unlink(std::path::PathBuf);
    impl Drop for Unlink {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _unlink = Unlink(config.clone());
    let t = TestInstance::with(real_home());
    let mut child = Command::new("sudo")
        .args(["-n", &test_daemon_exe(), "--instance", t.instance.name()])
        .arg("--act-for-invoker")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "the root daemon ran on through a symlinked config folder"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let mut stderr = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut stderr).unwrap();
    assert!(
        !status.success(),
        "the root daemon accepted the symlink: {status}"
    );
    // Refused for the link, not for some other reason.
    assert!(stderr.contains("symlink"), "{stderr}");
    let left: Vec<_> = std::fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["canary"]);
    assert_eq!(std::fs::read_to_string(&canary).unwrap(), "keep");
    assert!(std::fs::symlink_metadata(&config).unwrap().is_symlink());
}
