//! Starting, stopping and compatibility-checking the daemon from a client.

use std::convert::Infallible;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use beals_instance::{Home, Instance, LockState, Paths, probe};

use crate::{ExeError, ExeSpec, Started, daemon_command, daemon_exe, spawn_detached};

/// The daemon's exit code when the instance lock is already held.
pub const EXIT_ALREADY_RUNNING: i32 = 3;
pub const DEFAULT_START_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`stop_daemon`] waits for the daemon to release its lock after the shutdown request.
pub const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long [`stop_daemon`] then waits for the tray to close.
pub const DEFAULT_TRAY_WAIT: Duration = Duration::from_secs(3);

const POLL: Duration = Duration::from_millis(100);

/// What an app tells the library about its daemon's IPC.
// No `Send` bound: the futures run on the caller's task.
#[allow(async_fn_in_trait)]
pub trait Daemon {
    type Client;
    type Error: std::error::Error + Send + Sync + 'static;

    /// Connects to the running daemon of `instance`.
    async fn connect(&self, instance: &Instance) -> Result<Self::Client, Connect<Self::Error>>;
    /// The protocol version the daemon speaks.
    async fn protocol(&self, client: &Self::Client) -> Result<String, Self::Error>;
    /// Asks the daemon to shut down.
    async fn shutdown(&self, client: &Self::Client) -> Result<(), Self::Error>;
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
    /// The stem of the lock the daemon takes (recorded for the app; not read by the start).
    pub lock_stem: &'static str,
    pub timeout: Duration,
    /// Starts the daemon in the app's own way (e.g. [`crate::start_via_task`]). It gets the
    /// ready command line; without a hook the daemon is spawned detached.
    pub hook: Option<&'a dyn Fn(Command) -> io::Result<Started>>,
}

impl StartOptions<'_> {
    #[must_use]
    pub fn new(exe: ExeSpec, lock_stem: &'static str) -> Self {
        StartOptions {
            exe,
            explicit_exe: None,
            lock_stem,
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
    Timeout { log_dir: PathBuf },
    Exited { code: Option<i32>, log_dir: PathBuf },
    Connect(E),
}

impl<E: fmt::Display> fmt::Display for StartError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exe(e) => e.fmt(f),
            Self::Spawn(e) => write!(f, "could not start the daemon: {e}"),
            Self::Timeout { log_dir } => {
                write!(
                    f,
                    "the daemon did not come up in time; see the logs in {}",
                    log_dir.display()
                )
            }
            Self::Exited { code, log_dir } => {
                let code =
                    code.map_or_else(|| "no exit code".to_owned(), |c| format!("exit code {c}"));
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

/// Connects to the daemon, spawning it detached first when it is not running.
///
/// # Errors
///
/// Fails when the first connect fails for any reason but "not running", when the daemon
/// executable is not found or cannot be spawned, when it exits at startup, or when it is not
/// connectable within `opts.timeout`.
pub async fn connect_or_start<D: Daemon>(
    d: &D,
    home: &Home,
    instance: &Instance,
    opts: &StartOptions<'_>,
) -> Result<D::Client, StartError<D::Error>> {
    match d.connect(instance).await {
        Ok(c) => return Ok(c),
        Err(Connect::NotRunning) => {}
        Err(Connect::Failed(e)) => return Err(StartError::Connect(e)),
    }
    let exe = daemon_exe(&opts.exe, opts.explicit_exe.as_deref()).map_err(StartError::Exe)?;
    let mut cmd = daemon_command(instance, &exe);
    let started = match opts.hook {
        Some(hook) => hook(cmd),
        None => spawn_detached(&mut cmd).map(Started::Child),
    }
    .map_err(StartError::Spawn)?;
    // Without a child (started elsewhere) there is nothing to watch but the connection.
    let mut child = match started {
        Started::Child(c) => Some(c),
        Started::Elsewhere => None,
    };
    let log_dir = || home.paths(instance).map_or_default(|p| p.log_dir);
    let deadline = Instant::now() + opts.timeout;
    let mut delay = Duration::from_millis(50);
    loop {
        tokio::time::sleep(delay).await;
        // A just-starting daemon may yield "not running" or an error; retry on any.
        if let Ok(c) = d.connect(instance).await {
            return Ok(c);
        }
        // Report a daemon that died at startup now rather than at the deadline. Exiting with
        // "already running" means another start won the race: keep connecting to that one.
        if let Some(status) = child.as_mut().and_then(|c| c.try_wait().ok().flatten()) {
            child = None;
            if status.code() != Some(EXIT_ALREADY_RUNNING) {
                return Err(StartError::Exited {
                    code: status.code(),
                    log_dir: log_dir(),
                });
            }
        }
        if Instant::now() >= deadline {
            return Err(StartError::Timeout { log_dir: log_dir() });
        }
        delay = (delay * 2).min(Duration::from_millis(500));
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

/// Why [`ensure_compatible`] failed.
#[derive(Debug)]
pub enum CompatError<E> {
    /// Asking the daemon for its protocol failed.
    Protocol(E),
    Incompatible {
        daemon: String,
        ours: String,
    },
}

impl<E: fmt::Display> fmt::Display for CompatError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(e) => write!(f, "asking the daemon for its protocol failed: {e}"),
            Self::Incompatible { daemon, ours } => write!(
                f,
                "the daemon speaks protocol {daemon}, this client expects {ours}; restart the daemon"
            ),
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for CompatError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Protocol(e) => Some(e),
            Self::Incompatible { .. } => None,
        }
    }
}

/// Asks the daemon for its protocol and checks it against `ours`; returns the daemon's version.
///
/// # Errors
///
/// Fails when the protocol request fails, or when the daemon's protocol is not compatible with
/// `ours` (see [`protocol_compatible`]).
pub async fn ensure_compatible<D: Daemon>(
    d: &D,
    client: &D::Client,
    ours: &str,
) -> Result<String, CompatError<D::Error>> {
    let theirs = d.protocol(client).await.map_err(CompatError::Protocol)?;
    if protocol_compatible(ours, &theirs) {
        Ok(theirs)
    } else {
        Err(CompatError::Incompatible {
            daemon: theirs,
            ours: ours.to_owned(),
        })
    }
}

/// What a stop request found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    Stopped,
    /// The daemon stopped, but the tray still held its lock after the tray wait.
    StoppedTrayOpen,
    NotRunning,
}

/// How to stop the daemon.
pub struct StopOptions {
    pub lock_stem: &'static str,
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
    /// The lock was still held when the wait ran out.
    Timeout,
    /// The lock is held but the PID file names no process.
    UnknownPid,
    /// The PID file's process is not provably the daemon (another program, or started after the
    /// file was written), so it was not killed.
    UnverifiedPid {
        pid: u32,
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
            Self::UnverifiedPid { pid } => write!(
                f,
                "the daemon holds the lock, but pid {pid} from the PID file is not provably it \
                 (another program, or started after the file was written); not killing it"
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

async fn wait_free<E>(paths: &Paths, stem: &str, limit: Duration) -> Result<(), StopError<E>> {
    let deadline = Instant::now() + limit;
    loop {
        if probe(paths, stem)? == LockState::Free {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(StopError::Timeout);
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Waits until nothing holds the lock `lock_stem` (`StopError::Timeout` after `limit`).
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
    wait_free(paths, lock_stem, limit).await
}

/// Asks the daemon to shut down and waits until it releases its lock, then gives the tray (when
/// `opts.tray` names one) time to close. A tray that stays open doesn't fail the stop.
///
/// # Errors
///
/// Fails when connecting to the daemon or asking it to shut down fails, when the instance paths
/// or the lock cannot be read, or when the daemon still holds its lock after `opts.timeout`.
pub async fn stop_daemon<D: Daemon>(
    d: &D,
    home: &Home,
    instance: &Instance,
    opts: &StopOptions,
) -> Result<StopOutcome, StopError<D::Error>> {
    let client = match d.connect(instance).await {
        Ok(c) => c,
        Err(Connect::NotRunning) => return Ok(StopOutcome::NotRunning),
        Err(Connect::Failed(e)) => return Err(StopError::Connect(e)),
    };
    d.shutdown(&client).await.map_err(StopError::Shutdown)?;
    drop(client);
    let paths = home.paths(instance)?;
    wait_free(&paths, opts.lock_stem, opts.timeout).await?;
    match opts.tray {
        Some((stem, limit)) => match wait_free::<D::Error>(&paths, stem, limit).await {
            Ok(()) => Ok(StopOutcome::Stopped),
            Err(StopError::Timeout) => Ok(StopOutcome::StoppedTrayOpen),
            Err(e) => Err(e),
        },
        None => Ok(StopOutcome::Stopped),
    }
}
