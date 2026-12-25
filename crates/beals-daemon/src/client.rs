//! Starting, stopping and compatibility-checking the daemon from a client.

use std::convert::Infallible;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::Duration;

use beals_instance::{Home, Instance, Paths};
use tokio::time::Instant;

use crate::holder::{Holder, free_by, while_held};
use crate::{ExeError, ExeSpec, Started, daemon_command, daemon_exe, spawn_detached};

/// The daemon's exit code when the instance lock is already held.
pub const EXIT_ALREADY_RUNNING: i32 = 3;
pub const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`stop_daemon`] waits for the daemon to be reachable and to release its lock.
pub const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long [`stop_daemon`] then waits for the tray to close.
pub const DEFAULT_TRAY_WAIT: Duration = Duration::from_secs(3);

/// What an app tells the library about its daemon's IPC.
// No `Send` bound: the futures run on the caller's task.
#[allow(async_fn_in_trait)]
pub trait Daemon {
    type Client;
    type Error: std::error::Error + Send + Sync + 'static;
    /// What the daemon says about itself, with its protocol version in it. A `String` will do for
    /// a daemon that gives only the version.
    type Info;

    /// Connects to the running daemon of `instance`.
    async fn connect(&self, instance: &Instance) -> Result<Self::Client, Connect<Self::Error>>;
    /// Asks the daemon about itself.
    async fn info(&self, client: &Self::Client) -> Result<Self::Info, Self::Error>;
    /// The protocol version in `info`.
    fn protocol_of(info: &Self::Info) -> &str;
    /// Asks the daemon to shut down.
    async fn shutdown(&self, client: &Self::Client) -> Result<(), Self::Error>;

    /// How [`CompatError::Incompatible`] names the daemon: "<name> speaks protocol X, ...".
    fn name(&self) -> &str {
        "the daemon"
    }

    /// The whole instruction that ends the same message, such as "run `myapp daemon restart`".
    /// `None` gives "restart the daemon".
    fn restart_hint(&self) -> Option<String> {
        None
    }
}

/// Why [`Daemon::connect`] failed.
#[derive(Debug)]
pub enum Connect<E> {
    /// Nothing is listening: the daemon isn't running (or is still starting).
    NotRunning,
    Failed(E),
}

/// How to start the daemon.
pub struct StartOptions<'a> {
    pub exe: ExeSpec,
    /// Used instead of the lookup in [`daemon_exe`] when set.
    pub explicit_exe: Option<PathBuf>,
    pub timeout: Duration,
    /// Starts the daemon in the app's own way (e.g. [`crate::Autostart::start`]). It gets the
    /// ready command line; without a hook the daemon is spawned detached.
    pub hook: Option<&'a dyn Fn(Command) -> io::Result<Started>>,
}

impl StartOptions<'_> {
    #[must_use]
    pub fn new(exe: ExeSpec) -> Self {
        StartOptions {
            exe,
            explicit_exe: None,
            timeout: DEFAULT_START_TIMEOUT,
            hook: None,
        }
    }
}

/// Why [`connect_or_start`] failed.
#[derive(Debug)]
pub enum StartError<E> {
    Exe(ExeError),
    Spawn(io::Error),
    /// Not connectable after `after` (the configured [`StartOptions::timeout`]).
    Timeout {
        log_dir: PathBuf,
        after: Duration,
    },
    Exited {
        code: Option<i32>,
        log_dir: PathBuf,
    },
    Connect(E),
}

/// "5 seconds" for a whole number of seconds, else "1500 milliseconds".
fn show_duration(d: Duration) -> String {
    let (n, unit) = if d.subsec_nanos() == 0 && d.as_secs() > 0 {
        (u128::from(d.as_secs()), "second")
    } else {
        (d.as_millis(), "millisecond")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// A missing daemon executable fails like a spawn that found nothing to run, at the same stage;
/// `IgnoredWhileElevated` stays its own error.
fn exe_error<E>(e: ExeError) -> StartError<E> {
    match e {
        ExeError::NotFound { .. } | ExeError::NotAtVariable { .. } => {
            StartError::Spawn(io::Error::new(io::ErrorKind::NotFound, e))
        }
        e @ ExeError::IgnoredWhileElevated { .. } => StartError::Exe(e),
    }
}

impl<E: fmt::Display> fmt::Display for StartError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exe(e) => e.fmt(f),
            Self::Spawn(e) => write!(f, "could not start the daemon: {e}"),
            Self::Timeout { log_dir, after } => {
                write!(
                    f,
                    "the daemon did not come up within {}; see the logs in {}",
                    show_duration(*after),
                    log_dir.display()
                )
            }
            Self::Exited { code, log_dir } => {
                // On Unix a process has no exit code only when a signal ended it.
                let none = if cfg!(unix) {
                    "killed by a signal"
                } else {
                    "no exit code"
                };
                let code = code.map_or_else(|| none.to_owned(), |c| format!("exit code {c}"));
                write!(
                    f,
                    "the daemon exited at startup ({code}); see the logs in {}",
                    log_dir.display()
                )
            }
            Self::Connect(e) => e.fmt(f),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for StartError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Exe(e) => Some(e),
            Self::Spawn(e) => Some(e),
            Self::Connect(e) => Some(e),
            Self::Timeout { .. } | Self::Exited { .. } => None,
        }
    }
}

/// The daemon that a start watches, if it is a child. However the start ends, also when its future is dropped,
/// the child is then waited for in the background: on Unix one that nobody waited for stays in the
/// process table after it exits, until this process ends. Windows has no such thing.
struct Watched(Option<Child>);

impl Drop for Watched {
    fn drop(&mut self) {
        if cfg!(unix)
            && let Some(mut child) = self.0.take()
        {
            // Failing to start the thread only leaves that entry.
            let _ = std::thread::Builder::new()
                .name("daemon-reaper".to_owned())
                .spawn(move || child.wait());
        }
    }
}

/// Connects to the daemon, spawning it detached first when it is not running.
///
/// A daemon that exits with [`EXIT_ALREADY_RUNNING`] found another one, which is starting or still
/// stopping. It is started again until one can be reached or `opts.timeout` ends. That takes a child to
/// watch, so a daemon that a hook starts [elsewhere](Started::Elsewhere) isn't started again.
///
/// # Errors
///
/// Fails when the first connect fails for any reason but "not running", when the daemon
/// executable is not found (`StartError::Spawn` with kind `NotFound`; `StartError::Exe` when
/// only an ignored variable named one) or cannot be spawned, when it exits at startup, or when it
/// is not connectable within `opts.timeout`.
pub async fn connect_or_start<D: Daemon>(
    d: &D,
    home: &Home,
    instance: &Instance,
    opts: &StartOptions<'_>,
) -> Result<D::Client, StartError<D::Error>> {
    go_on_starting(d, home, instance, opts, &mut None).await
}

/// A daemon that was started and can't be reached yet.
pub(crate) struct Attempt {
    pub(crate) began: Instant,
    child: Watched,
    found_another: bool,
    /// The next pause between two looks.
    delay: Duration,
}

/// [`connect_or_start`], which keeps what it has begun in `attempt`. With that, a call after one that was dropped
/// waits for the same daemon until the same deadline, instead of starting another.
pub(crate) async fn go_on_starting<D: Daemon>(
    d: &D,
    home: &Home,
    instance: &Instance,
    opts: &StartOptions<'_>,
    attempt: &mut Option<Attempt>,
) -> Result<D::Client, StartError<D::Error>> {
    let start = || {
        let exe = daemon_exe(&opts.exe, opts.explicit_exe.as_deref()).map_err(exe_error)?;
        let mut cmd = daemon_command(instance, &exe);
        let started = match opts.hook {
            Some(hook) => hook(cmd),
            None => spawn_detached(&mut cmd).map(Started::Child),
        };
        // Without a child (started elsewhere) there is nothing to watch but the connection.
        match started {
            Ok(Started::Child(child)) => Ok(Watched(Some(child))),
            Ok(Started::Elsewhere) => Ok(Watched(None)),
            Err(e) => Err(StartError::Spawn(e)),
        }
    };
    let log_dir = || home.paths(instance).map_or_default(|p| p.log_dir);
    loop {
        match d.connect(instance).await {
            Ok(c) => return Ok(c),
            Err(Connect::Failed(e)) if attempt.is_none() => return Err(StartError::Connect(e)),
            // A just-starting daemon may yield "not running" or an error; retry on any.
            Err(_) => {}
        }
        let Some(begun) = attempt else {
            let child = start()?;
            let delay = Duration::from_millis(50);
            *attempt = Some(Attempt {
                began: Instant::now(),
                child,
                found_another: false,
                delay: delay * 2,
            });
            tokio::time::sleep(delay).await;
            continue;
        };
        let deadline = begun.began + opts.timeout;
        // Another daemon was running and still can't be reached: it is starting, or on its way out. In
        // the second case it takes a new one, which ends again at once in the first.
        if std::mem::take(&mut begun.found_another) && Instant::now() < deadline {
            begun.child = start()?;
        }
        // Report a daemon that died at startup now rather than at the deadline.
        if let Some(status) = begun
            .child
            .0
            .as_mut()
            .and_then(|c| c.try_wait().ok().flatten())
        {
            begun.child.0 = None;
            begun.found_another = status.code() == Some(EXIT_ALREADY_RUNNING);
            if !begun.found_another {
                return Err(StartError::Exited {
                    code: status.code(),
                    log_dir: log_dir(),
                });
            }
        }
        if Instant::now() >= deadline {
            return Err(StartError::Timeout {
                log_dir: log_dir(),
                after: opts.timeout,
            });
        }
        let delay = begun.delay;
        begun.delay = (delay * 2).min(Duration::from_millis(500));
        tokio::time::sleep(delay).await;
    }
}

/// Whether a daemon speaking protocol `theirs` works with a client built for `ours`: same major,
/// and when the major is 0 also the same minor (semver 0.x convention). Unparseable versions are
/// incompatible.
#[must_use]
pub fn protocol_compatible(ours: &str, theirs: &str) -> bool {
    fn parse(v: &str) -> Option<(u64, u64)> {
        let mut parts = v.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        parts.next()?.parse::<u64>().ok()?;
        parts.next().is_none().then_some((major, minor))
    }
    let (Some((maj, min)), Some((tmaj, tmin))) = (parse(ours), parse(theirs)) else {
        return false;
    };
    maj == tmaj && (maj != 0 || min == tmin)
}

/// Why there is a connection to a daemon but no use in it: what [`ensure_compatible`] and [`compatible_within`]
/// found.
#[derive(Debug)]
pub enum CompatError<E> {
    /// Asking the daemon for its info failed.
    Protocol(E),
    /// The daemon took the connection, but gave no info within `after`: it hangs. Only from
    /// [`compatible_within`].
    NotAnswering { after: Duration },
    Incompatible {
        daemon: String,
        ours: String,
        /// [`Daemon::name`].
        name: String,
        /// [`Daemon::restart_hint`], or "restart the daemon".
        restart: String,
    },
}

impl<E: fmt::Display> fmt::Display for CompatError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(e) => write!(f, "asking the daemon for its info failed: {e}"),
            Self::NotAnswering { after } => write!(
                f,
                "the daemon accepted the connection but didn't answer within {}",
                show_duration(*after)
            ),
            Self::Incompatible {
                daemon,
                ours,
                name,
                restart,
            } => write!(
                f,
                "{name} speaks protocol {daemon}, this client expects {ours}; {restart}"
            ),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for CompatError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Protocol(e) => Some(e),
            Self::NotAnswering { .. } | Self::Incompatible { .. } => None,
        }
    }
}

/// Asks the daemon for its info and checks its protocol against `ours`; returns the info. It waits for as long as
/// the daemon takes: [`compatible_within`] has a limit.
///
/// # Errors
///
/// Fails when the info request fails, or when the daemon's protocol is not compatible with
/// `ours` (see [`protocol_compatible`]).
pub async fn ensure_compatible<D: Daemon>(
    d: &D,
    client: &D::Client,
    ours: &str,
) -> Result<D::Info, CompatError<D::Error>> {
    let info = d.info(client).await.map_err(CompatError::Protocol)?;
    let theirs = D::protocol_of(&info);
    if protocol_compatible(ours, theirs) {
        Ok(info)
    } else {
        Err(CompatError::Incompatible {
            daemon: theirs.to_owned(),
            ours: ours.to_owned(),
            name: d.name().to_owned(),
            restart: d
                .restart_hint()
                .unwrap_or_else(|| "restart the daemon".to_owned()),
        })
    }
}

/// [`ensure_compatible`], but a daemon that doesn't answer within `limit` is [`CompatError::NotAnswering`]. For a
/// program that stays connected, and has to tell a daemon that hangs from one that has gone.
///
/// # Errors
///
/// As [`ensure_compatible`], and when `limit` ends first.
pub async fn compatible_within<D: Daemon>(
    d: &D,
    client: &D::Client,
    ours: &str,
    limit: Duration,
) -> Result<D::Info, CompatError<D::Error>> {
    tokio::time::timeout(limit, ensure_compatible(d, client, ours))
        .await
        .unwrap_or(Err(CompatError::NotAnswering { after: limit }))
}

/// What a stop request found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    /// The daemon that was asked, or killed, has gone. A new one may hold the lock already, as when a tray started it
    /// at once: what needs the lock or the daemon's file free calls [`wait_stopped`] next.
    Stopped,
    /// The daemon stopped, but the tray still held its lock after the tray wait.
    StoppedTrayOpen,
    NotRunning,
}

/// How to stop the daemon.
pub struct StopOptions {
    pub lock_stem: &'static str,
    /// How long to wait in all for the daemon to be reachable and then to go. The shutdown request's own
    /// time doesn't count, but is limited to the same.
    pub timeout: Duration,
    /// The tray's lock stem and how long to wait for it to close (it holds the daemon's exe).
    pub tray: Option<(&'static str, Duration)>,
}

impl StopOptions {
    #[must_use]
    pub fn new(lock_stem: &'static str) -> Self {
        StopOptions {
            lock_stem,
            timeout: DEFAULT_STOP_TIMEOUT,
            tray: None,
        }
    }
}

/// Why stopping failed.
#[derive(Debug)]
pub enum StopError<E> {
    Connect(E),
    Shutdown(E),
    /// The daemon still held the lock when the wait ran out.
    Timeout,
    /// The lock is held but the PID file names no process.
    UnknownPid,
    /// The PID file's process is not provably the daemon (another program, started after the
    /// file was written, or on Linux not holding the lock), so it was not killed.
    UnverifiedPid {
        pid: u32,
        /// The executable file name the process had to have (`ExeSpec::name`, with `.exe` on
        /// Windows).
        exe: String,
    },
    Io(io::Error),
}

impl<E: fmt::Display> fmt::Display for StopError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(e) => e.fmt(f),
            Self::Shutdown(e) => write!(f, "asking the daemon to shut down failed: {e}"),
            Self::Timeout => f.write_str("the daemon did not exit in time"),
            Self::UnknownPid => f.write_str("the daemon holds the lock but its pid is unknown"),
            Self::UnverifiedPid { pid, exe } => write!(
                f,
                "the daemon holds the lock, but pid {pid} from the PID file is not provably it \
                 (not {exe}, or started after the file was written); not killing it"
            ),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for StopError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connect(e) | Self::Shutdown(e) => Some(e),
            Self::Io(e) => Some(e),
            Self::Timeout | Self::UnknownPid | Self::UnverifiedPid { .. } => None,
        }
    }
}

impl<E> From<io::Error> for StopError<E> {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Waits until nothing holds the lock `lock_stem` (`StopError::Timeout` after `limit`), a new daemon either. For
/// what needs the daemon's file free, such as an update that replaces it.
///
/// # Errors
///
/// Fails with `StopError::Timeout` when the lock is still held after `limit`, or when the lock
/// cannot be probed.
pub async fn wait_stopped(
    paths: &Paths,
    lock_stem: &str,
    limit: Duration,
) -> Result<(), StopError<Infallible>> {
    let deadline = Instant::now() + limit;
    if free_by(paths, lock_stem, deadline).await? {
        Ok(())
    } else {
        Err(StopError::Timeout)
    }
}

/// Asks the daemon to shut down and waits until it has gone, then gives the tray (when
/// `opts.tray` names one) time to close. A tray that stays open doesn't fail the stop.
///
/// The one that was reached has also gone when a new daemon has the lock already ([`StopOutcome::Stopped`]).
///
/// A daemon that holds its lock but can't be reached is still starting, on its way out, or stuck (macOS
/// and the BSDs refuse a connection when too many wait). It is tried again until `opts.timeout`, and
/// what that takes is taken off the wait for the lock.
///
/// A hung daemon can't hold this up: the request ends after `opts.timeout` too, so all of it takes at most twice
/// that, and then the wait for the tray. (A [`Daemon::connect`] has to have a limit of its own.)
///
/// A request that fails may only have met a daemon on its way out, so its error counts once the daemon is still
/// there at the end of `opts.timeout`. That also delays the error of a daemon that refuses to stop.
///
/// # Errors
///
/// Fails when connecting to the daemon or asking it to shut down fails, when the instance paths
/// or the lock cannot be read, or when the daemon doesn't answer or go within `opts.timeout`.
pub async fn stop_daemon<D: Daemon>(
    d: &D,
    home: &Home,
    instance: &Instance,
    opts: &StopOptions,
) -> Result<StopOutcome, StopError<D::Error>> {
    ask_to_stop(d, home, instance, opts, &mut false).await
}

/// [`stop_daemon`]. It sets `agreed` once the daemon has said yes to the request: `StopError::Timeout` doesn't tell
/// one that never answered from one that takes long to exit.
pub(crate) async fn ask_to_stop<D: Daemon>(
    d: &D,
    home: &Home,
    instance: &Instance,
    opts: &StopOptions,
    agreed: &mut bool,
) -> Result<StopOutcome, StopError<D::Error>> {
    let paths = home.paths(instance)?;
    let deadline = Instant::now() + opts.timeout;
    let connect = async || match d.connect(instance).await {
        Ok(client) => Ok(Some(client)),
        Err(Connect::NotRunning) => Ok(None),
        Err(Connect::Failed(e)) => Err(StopError::Connect(e)),
    };
    let Some(client) = while_held(&paths, opts.lock_stem, deadline, connect).await? else {
        return Ok(StopOutcome::NotRunning);
    };
    let daemon = Holder::connected(&paths, opts.lock_stem)?;
    // Before the request: a daemon that is slow to answer it still gets this long to exit.
    let left = deadline.saturating_duration_since(Instant::now());
    let asked = tokio::time::timeout(opts.timeout, d.shutdown(&client)).await;
    drop(client);
    *agreed |= matches!(asked, Ok(Ok(())));
    let (deadline, error) = match asked {
        Ok(Ok(())) => (Instant::now() + left, StopError::Timeout),
        Ok(Err(e)) => (deadline, StopError::Shutdown(e)),
        Err(_) => (deadline, StopError::Timeout),
    };
    if !daemon.gone_by(deadline).await? {
        return Err(error);
    }
    match opts.tray {
        Some((stem, limit)) if !free_by(&paths, stem, Instant::now() + limit).await? => {
            Ok(StopOutcome::StoppedTrayOpen)
        }
        _ => Ok(StopOutcome::Stopped),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A daemon that answers a fixed protocol and names itself like a real app would.
    struct Fake {
        protocol: &'static str,
        named: bool,
    }

    /// An info reply with more in it than the version.
    #[derive(Debug, PartialEq)]
    struct FakeInfo {
        protocol: String,
        pid: u32,
    }

    impl Daemon for Fake {
        type Client = ();
        type Error = io::Error;
        type Info = FakeInfo;

        async fn connect(&self, _: &Instance) -> Result<(), Connect<io::Error>> {
            Err(Connect::NotRunning)
        }
        async fn info(&self, (): &()) -> io::Result<FakeInfo> {
            Ok(FakeInfo {
                protocol: self.protocol.to_owned(),
                pid: 42,
            })
        }
        fn protocol_of(info: &FakeInfo) -> &str {
            &info.protocol
        }
        async fn shutdown(&self, (): &()) -> io::Result<()> {
            Ok(())
        }
        fn name(&self) -> &str {
            if self.named { "myappd" } else { "the daemon" }
        }
        fn restart_hint(&self) -> Option<String> {
            self.named.then(|| "run `myapp daemon restart`".to_owned())
        }
    }

    fn timeout(after: Duration) -> String {
        StartError::<io::Error>::Timeout {
            log_dir: PathBuf::from("logs"),
            after,
        }
        .to_string()
    }

    #[test]
    fn the_timeout_message_names_the_wait() {
        assert_eq!(
            timeout(DEFAULT_START_TIMEOUT),
            "the daemon did not come up within 5 seconds; see the logs in logs"
        );
        assert!(timeout(Duration::from_secs(1)).contains("within 1 second;"));
        assert!(timeout(Duration::from_millis(1500)).contains("within 1500 milliseconds;"));
        assert!(timeout(Duration::from_millis(250)).contains("within 250 milliseconds;"));
    }

    #[tokio::test]
    async fn the_protocol_message_uses_the_apps_name_and_hint() {
        let named = Fake {
            protocol: "9.0.0",
            named: true,
        };
        let err = ensure_compatible(&named, &(), "1.0.0").await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "myappd speaks protocol 9.0.0, this client expects 1.0.0; run `myapp daemon restart`"
        );
        let plain = Fake {
            protocol: "9.0.0",
            named: false,
        };
        let err = ensure_compatible(&plain, &(), "1.0.0").await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "the daemon speaks protocol 9.0.0, this client expects 1.0.0; restart the daemon"
        );
    }

    #[tokio::test]
    async fn a_compatible_daemons_whole_info_is_handed_back() {
        let daemon = Fake {
            protocol: "9.0.0",
            named: true,
        };
        assert_eq!(
            ensure_compatible(&daemon, &(), "9.0.1").await.unwrap(),
            FakeInfo {
                protocol: "9.0.0".to_owned(),
                pid: 42
            }
        );
    }

    #[test]
    fn asking_for_the_protocol_reads_as_asking_for_info() {
        let err = CompatError::Protocol(io::Error::other("boom"));
        assert_eq!(
            err.to_string(),
            "asking the daemon for its info failed: boom"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_daemon_that_says_nothing_is_not_answering() {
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
                Ok(())
            }
        }
        let found = compatible_within(&Hung, &(), "1.0.0", Duration::from_secs(5)).await;
        assert_eq!(
            found.unwrap_err().to_string(),
            "the daemon accepted the connection but didn't answer within 5 seconds"
        );
    }

    /// An update that replaces the daemon's file needs it free, whoever runs it.
    #[tokio::test(start_paused = true)]
    async fn wait_stopped_goes_on_while_a_new_daemon_has_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(dir.path().to_path_buf());
        let lock = beals_instance::acquire(&paths, "appd").unwrap();
        let next = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let pid = std::process::id() + 1;
            std::fs::write(beals_instance::pid_file(&paths, "appd"), pid.to_string()).unwrap();
        };
        let limit = Duration::from_secs(2);
        let waited = tokio::join!(wait_stopped(&paths, "appd", limit), next).0;
        assert!(matches!(waited, Err(StopError::Timeout)), "{waited:?}");
        drop(lock);
        wait_stopped(&paths, "appd", limit).await.unwrap();
    }

    #[test]
    fn the_force_stop_refusal_names_the_exe() {
        let err = StopError::<Infallible>::UnverifiedPid {
            pid: 42,
            exe: "myappd.exe".to_owned(),
        };
        assert_eq!(
            err.to_string(),
            "the daemon holds the lock, but pid 42 from the PID file is not provably it \
             (not myappd.exe, or started after the file was written); not killing it"
        );
    }

    #[test]
    fn a_missing_exe_fails_like_a_spawn() {
        let missing = ExeError::NotFound {
            tried: vec![PathBuf::from("a"), PathBuf::from("b")],
        };
        let StartError::<io::Error>::Spawn(e) = exe_error(missing) else {
            panic!("expected Spawn");
        };
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        // The paths stay available as data.
        let inner = e.get_ref().and_then(|i| i.downcast_ref::<ExeError>());
        assert!(matches!(inner, Some(ExeError::NotFound { tried }) if tried.len() == 2));
        assert_eq!(
            StartError::<io::Error>::Spawn(e).to_string(),
            "could not start the daemon: daemon executable not found; tried a b"
        );
        let mistyped = ExeError::NotAtVariable {
            var: "MYAPPD_PATH",
            path: "/typo/myappd".into(),
        };
        let StartError::<io::Error>::Spawn(e) = exe_error(mistyped) else {
            panic!("a mistyped path must be a spawn error");
        };
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            StartError::<io::Error>::Spawn(e).to_string(),
            "could not start the daemon: MYAPPD_PATH names /typo/myappd, which isn't a file"
        );
        let elevated = ExeError::IgnoredWhileElevated { var: "MYAPPD_PATH" };
        assert!(matches!(
            exe_error::<io::Error>(elevated),
            StartError::Exe(ExeError::IgnoredWhileElevated { .. })
        ));
    }
}
