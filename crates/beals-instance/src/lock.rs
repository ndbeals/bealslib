//! Single-instance lock. The PID lives in a separate file because Windows file locks are
//! mandatory: other handles cannot read a locked range.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::Paths;

/// Holds the instance lock; removes the PID file on drop and releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    pid_file: PathBuf,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.pid_file);
    }
}

/// Why the lock could not be acquired.
#[derive(Debug)]
pub enum LockError {
    AlreadyRunning { pid: Option<u32> },
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::AlreadyRunning { pid } => {
                write!(f, "another instance is already running (pid {pid:?})")
            }
            LockError::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for LockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LockError::Io(e) => Some(e),
            LockError::AlreadyRunning { .. } => None,
        }
    }
}

impl From<io::Error> for LockError {
    fn from(e: io::Error) -> Self {
        LockError::Io(e)
    }
}

/// Whether some process holds the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockState {
    Free,
    Held { pid: Option<u32> },
}

/// `<instance_dir>/<stem>.lock`.
pub fn lock_file(paths: &Paths, stem: &str) -> PathBuf {
    paths.instance_dir.join(format!("{stem}.lock"))
}

/// `<instance_dir>/<stem>.pid`.
pub fn pid_file(paths: &Paths, stem: &str) -> PathBuf {
    paths.instance_dir.join(format!("{stem}.pid"))
}

/// The PID the lock's holder recorded, if the file exists and parses.
pub fn read_pid(paths: &Paths, stem: &str) -> Option<u32> {
    read_pid_at(&pid_file(paths, stem))
}

/// Opens without following a symlink on Unix: root acting for a user must not be led to another
/// file by a link the user planted in the instance folder. (Windows: not needed, creating a
/// link there takes a privilege.)
fn no_follow(opts: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    opts
}

fn read_pid_at(pid_file: &Path) -> Option<u32> {
    let mut text = String::new();
    io::Read::read_to_string(
        &mut no_follow(OpenOptions::new().read(true))
            .open(pid_file)
            .ok()?,
        &mut text,
    )
    .ok()?;
    text.trim().parse().ok()
}

/// How long [`acquire`] keeps retrying a lock that only [`probe`]s hold.
const ACQUIRE_RETRY: Duration = Duration::from_millis(250);

/// Takes the lock `stem` names and records this process's PID.
///
/// Another holder's (exclusive) lock fails at once. A lock held only by [`probe`]s (shared, for
/// an instant) is retried for up to [`ACQUIRE_RETRY`]. Retrying a holder's lock instead would
/// let a losing process of a start race take over as soon as the winner is stopped.
pub fn acquire(paths: &Paths, stem: &str) -> Result<InstanceLock, LockError> {
    acquire_within(paths, stem, ACQUIRE_RETRY)
}

/// [`acquire`] with a longer wait for probes (the 30 s variant of the PCPanel-rs daemon).
#[cfg(test)]
fn acquire_with_retry(paths: &Paths, stem: &str) -> Result<InstanceLock, LockError> {
    acquire_within(paths, stem, Duration::from_secs(30))
}

fn acquire_within(paths: &Paths, stem: &str, retry: Duration) -> Result<InstanceLock, LockError> {
    let lock_path = lock_file(paths, stem);
    let pid_path = pid_file(paths, stem);
    let file = open_lock(&lock_path)?;
    let deadline = Instant::now() + retry;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        // A shared lock succeeds next to other shared locks but not next to an exclusive one.
        let only_probes = match file.try_lock_shared() {
            Ok(()) => {
                file.unlock()?;
                true
            }
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(e)) => return Err(e.into()),
        };
        if !only_probes || Instant::now() >= deadline {
            return Err(LockError::AlreadyRunning {
                pid: read_pid_at(&pid_path),
            });
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // Through the handle, never by path again: a symlink here is refused, not followed.
    no_follow(OpenOptions::new().write(true).create(true).truncate(true))
        .open(&pid_path)?
        .write_all(std::process::id().to_string().as_bytes())?;
    if let Err(e) = paths
        .hand_over(&lock_path)
        .and_then(|()| paths.hand_over(&pid_path))
    {
        // No stale PID for a lock nobody holds.
        let _ = std::fs::remove_file(&pid_path);
        return Err(e.into());
    }
    Ok(InstanceLock {
        _file: file,
        pid_file: pid_path,
    })
}

fn open_lock(lock_file: &Path) -> io::Result<File> {
    no_follow(
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false),
    )
    .open(lock_file)
}

/// Checks whether the lock is held without keeping it.
///
/// Takes a *shared* lock for an instant: concurrent probes never see each other as a holder,
/// only an exclusive lock counts. Opens the file read-only and never creates it, so it works
/// for a user who cannot write the lock file (a missing file is free). A symlinked lock file is
/// an error on Unix.
pub fn probe(paths: &Paths, stem: &str) -> io::Result<LockState> {
    let file = match no_follow(OpenOptions::new().read(true)).open(lock_file(paths, stem)) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(LockState::Free),
        Err(e) => return Err(e),
    };
    match file.try_lock_shared() {
        Ok(()) => {
            file.unlock()?;
            Ok(LockState::Free)
        }
        Err(TryLockError::WouldBlock) => Ok(LockState::Held {
            pid: read_pid(paths, stem),
        }),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(dir.path().to_path_buf());
        (dir, paths)
    }

    #[test]
    fn second_acquire_reports_running_with_pid() {
        let (_t, paths) = temp_dir();
        let _held = acquire(&paths, "appd").unwrap();
        match acquire(&paths, "appd") {
            Err(LockError::AlreadyRunning { pid }) => assert_eq!(pid, Some(std::process::id())),
            other => panic!("expected AlreadyRunning, got {other:?}"),
        }
        assert!(matches!(
            probe(&paths, "appd").unwrap(),
            LockState::Held { pid: Some(_) }
        ));
    }

    /// A failed hand-over must not leave a PID file behind for a lock nobody holds.
    #[cfg(unix)]
    #[test]
    fn failed_hand_over_leaves_no_pid_file() {
        if crate::is_elevated() {
            return; // root can give files to anyone, so there is no failure to provoke
        }
        let (_t, mut paths) = temp_dir();
        // An ordinary user cannot give files to another uid.
        paths.owner = Some(crate::Owner {
            uid: rustix::process::geteuid().as_raw() + 1,
            gid: rustix::process::getegid().as_raw(),
        });
        assert!(matches!(acquire(&paths, "appd"), Err(LockError::Io(_))));
        assert!(!pid_file(&paths, "appd").exists());
        paths.owner = None;
        assert!(acquire(&paths, "appd").is_ok());
    }

    /// A link planted where root will write must stop it, and leave the target alone.
    #[cfg(unix)]
    #[test]
    fn symlinked_pid_and_lock_files_are_refused() {
        use std::os::unix::fs::symlink;

        let (t, paths) = temp_dir();
        let victim = t.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();

        symlink(&victim, pid_file(&paths, "appd")).unwrap();
        assert!(matches!(acquire(&paths, "appd"), Err(LockError::Io(_))));
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        std::fs::remove_file(pid_file(&paths, "appd")).unwrap();

        std::fs::remove_file(lock_file(&paths, "appd")).unwrap(); // the first acquire made it
        symlink(&victim, lock_file(&paths, "appd")).unwrap();
        assert!(matches!(acquire(&paths, "appd"), Err(LockError::Io(_))));
        assert!(probe(&paths, "appd").is_err());
        assert!(!pid_file(&paths, "appd").exists());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    }

    /// The names other programs look for, spelt out.
    #[test]
    fn lock_and_pid_file_names_are_golden() {
        let paths = Paths::for_dir(PathBuf::from("d"));
        for (stem, lock, pid) in [
            ("lghubd", "lghubd.lock", "lghubd.pid"),
            ("lghub-tray", "lghub-tray.lock", "lghub-tray.pid"),
            ("lghub-gui", "lghub-gui.lock", "lghub-gui.pid"),
            ("pcpaneld", "pcpaneld.lock", "pcpaneld.pid"),
        ] {
            assert_eq!(lock_file(&paths, stem), PathBuf::from("d").join(lock));
            assert_eq!(pid_file(&paths, stem), PathBuf::from("d").join(pid));
        }
    }

    #[test]
    fn tray_lock_is_separate_from_daemon_lock() {
        let (_t, paths) = temp_dir();
        let _daemon = acquire(&paths, "appd").unwrap();
        let tray = acquire(&paths, "app-tray").unwrap();
        assert!(matches!(
            acquire(&paths, "app-tray"),
            Err(LockError::AlreadyRunning { pid: Some(_) })
        ));
        drop(tray);
        assert_eq!(probe(&paths, "app-tray").unwrap(), LockState::Free);
        assert!(matches!(
            probe(&paths, "appd").unwrap(),
            LockState::Held { .. }
        ));
    }

    #[test]
    fn gui_lock_is_separate_from_daemon_and_tray_locks() {
        let (_t, paths) = temp_dir();
        let _daemon = acquire(&paths, "appd").unwrap();
        let _tray = acquire(&paths, "app-tray").unwrap();
        let _gui = acquire(&paths, "app-gui").unwrap();
        assert!(matches!(
            acquire(&paths, "app-gui"),
            Err(LockError::AlreadyRunning { pid: Some(_) })
        ));
    }

    #[test]
    fn dropping_the_lock_frees_it() {
        let (_t, paths) = temp_dir();
        drop(acquire(&paths, "appd").unwrap());
        assert!(matches!(probe(&paths, "appd").unwrap(), LockState::Free));
        assert!(acquire(&paths, "appd").is_ok());
    }

    #[test]
    fn stale_pid_file_with_free_lock_probes_free() {
        let (_t, paths) = temp_dir();
        std::fs::write(pid_file(&paths, "appd"), "4242").unwrap();
        assert!(matches!(probe(&paths, "appd").unwrap(), LockState::Free));
        assert!(acquire(&paths, "appd").is_ok());
    }

    /// Two probes overlapping while no daemon runs must not see each other as the holder (and
    /// so read a stale PID as "the daemon").
    #[test]
    fn overlapping_probes_both_see_free() {
        let (_t, paths) = temp_dir();
        std::fs::write(pid_file(&paths, "appd"), "4242").unwrap();
        // The other probe, mid-flight: it holds the shared lock probe() takes.
        let other = open_lock(&lock_file(&paths, "appd")).unwrap();
        other.try_lock_shared().unwrap();
        assert_eq!(probe(&paths, "appd").unwrap(), LockState::Free);
        other.unlock().unwrap();
    }

    /// A holder's lock is not waited out, even when it lets go a moment later: the loser of a
    /// start race must exit, not take over once the winner is stopped.
    #[test]
    fn acquire_does_not_wait_out_a_daemon() {
        let (_t, paths) = temp_dir();
        let daemon = open_lock(&lock_file(&paths, "appd")).unwrap();
        daemon.try_lock().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            daemon.unlock().unwrap();
        });
        let started = Instant::now();
        let lock = acquire(&paths, "appd");
        let waited = started.elapsed();
        release.join().unwrap();
        assert!(
            matches!(lock, Err(LockError::AlreadyRunning { .. })),
            "{lock:?}"
        );
        assert!(waited < Duration::from_millis(50), "{waited:?}");
    }

    /// A daemon starting while a probe holds its instant lock still gets the lock.
    #[test]
    fn acquire_waits_out_a_probe() {
        let (_t, paths) = temp_dir();
        let probe_file = open_lock(&lock_file(&paths, "appd")).unwrap();
        probe_file.try_lock_shared().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            probe_file.unlock().unwrap();
        });
        let lock = acquire(&paths, "appd");
        release.join().unwrap();
        assert!(lock.is_ok(), "{lock:?}");
    }

    /// The longer retry still waits out a probe and still refuses a holder at once.
    #[test]
    fn acquire_with_retry_waits_out_a_probe_but_not_a_holder() {
        let (_t, paths) = temp_dir();
        let probe_file = open_lock(&lock_file(&paths, "appd")).unwrap();
        probe_file.try_lock_shared().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            probe_file.unlock().unwrap();
        });
        let held = acquire_with_retry(&paths, "appd");
        release.join().unwrap();
        assert!(held.is_ok(), "{held:?}");
        let started = Instant::now();
        assert!(matches!(
            acquire_with_retry(&paths, "appd"),
            Err(LockError::AlreadyRunning { .. })
        ));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// A user who can read but not write the lock file can still probe it.
    #[test]
    fn probe_works_on_a_lock_file_it_cannot_write() {
        let (_t, paths) = temp_dir();
        let _held = acquire(&paths, "appd").unwrap();
        let path = lock_file(&paths, "appd");
        set_readonly(&path, true);
        let state = probe(&paths, "appd");
        set_readonly(&path, false);
        assert!(matches!(state.unwrap(), LockState::Held { pid: Some(_) }));
    }

    fn set_readonly(path: &Path, readonly: bool) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if readonly { 0o444 } else { 0o644 };
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(not(unix))]
        {
            let mut perms = std::fs::metadata(path).unwrap().permissions();
            perms.set_readonly(readonly);
            std::fs::set_permissions(path, perms).unwrap();
        }
    }

    /// The lock file is readable and writable by the current user (not locked down by an
    /// inherited ACL).
    #[cfg(windows)]
    #[test]
    fn lock_file_grants_the_user_read_and_write() {
        let tmp = std::env::temp_dir().join(format!("beals-instance-lock-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let paths = Paths::for_dir(tmp.clone());
        let held = acquire(&paths, "appd").unwrap();
        let dacl = crate::platform::windows::dacl_of(&lock_file(&paths, "appd")).unwrap();
        drop(held);
        let _ = std::fs::remove_dir_all(&tmp);
        let sid = crate::user_sid().unwrap();
        // Rights as an access mask: SDDL tokens (FA, FR, FW) or a hex number.
        let mask = |rights: &str| -> u32 {
            match rights.strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16).unwrap(),
                None => rights
                    .as_bytes()
                    .chunks(2)
                    .map(|t| match t {
                        b"FA" => 0x1f_01ff,
                        b"FR" => 0x12_0089,
                        b"FW" => 0x12_0116,
                        _ => 0,
                    })
                    .fold(0, |all, m| all | m),
            }
        };
        // The user themself, or a group every user is in (Authenticated Users, Users, Everyone).
        // SDDL prints the built-in Administrator (RID 500) as the alias "LA", not as its SID.
        let local_admin = if sid.ends_with("-500") { "LA" } else { "" };
        let rights_ok = dacl.split('(').skip(1).any(|ace| {
            let f: Vec<&str> = ace.trim_end_matches(')').split(';').collect();
            let trustee = f[5];
            f[0] == "A"
                && [sid.as_str(), "AU", "BU", "WD", local_admin].contains(&trustee)
                && mask(f[2]) & 0b11 == 0b11 // FILE_READ_DATA and FILE_WRITE_DATA
        });
        assert!(
            rights_ok,
            "no allow ACE with read and write data for {sid} in {dacl}"
        );
    }
}
