//! Single-instance lock. The PID lives in a separate file because Windows file locks are
//! mandatory: other handles cannot read a locked range.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::Paths;

/// Holds the instance lock; removes the PID file on drop and releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    folder: Folder,
    pid_name: String,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = self.folder.remove(&self.pid_name);
    }
}

/// How [`Folder::open`] opens a file.
#[derive(Debug, Clone, Copy)]
enum Access {
    Read,
    /// Read and write, created if missing.
    Lock,
    /// Write, created if missing, emptied (acting for another user: always made new).
    Pid,
}

/// The instance folder: by path, or held open when acting for another user (Unix, see
/// [`Paths::open_dir`]), so every file is opened in the folder that was checked.
#[derive(Debug)]
struct Folder {
    paths: Paths,
    #[cfg(unix)]
    fd: Option<rustix::fd::OwnedFd>,
}

impl Folder {
    #[cfg_attr(
        not(unix),
        allow(
            clippy::unnecessary_wraps,
            reason = "opening the folder can fail on Unix"
        )
    )]
    fn new(paths: &Paths) -> io::Result<Folder> {
        Ok(Folder {
            paths: paths.clone(),
            #[cfg(unix)]
            fd: paths.open_dir(false)?,
        })
    }

    /// Opens `name`, never through a symlink. Acting for another user, root writes only a file of
    /// theirs or one it makes now and gives them at once (see `platform::unix::regular` and
    /// `create_for`): the PID file is always made new, and a lock file that is someone else's is
    /// refused. Either way it must be a regular file (a FIFO would block root).
    fn open(&self, name: &str, access: Access) -> io::Result<File> {
        let path = self.paths.instance_dir.join(name);
        // `fd` is `Some` exactly when `owner` is (see `Paths::open_dir`).
        #[cfg(unix)]
        if let (Some(dir), Some(owner)) = (&self.fd, self.paths.owner) {
            use crate::platform::nofollow::open_in;
            use crate::platform::unix::{create_for, regular};
            use rustix::fs::{Mode, OFlags};

            let existing = |flags: OFlags, write: bool| -> io::Result<File> {
                // NONBLOCK: opening a FIFO must not wait for a writer (regular files ignore it).
                let flags = flags | OFlags::NONBLOCK;
                let file = open_in(dir, name.as_ref(), flags, Mode::empty(), &path)?;
                regular(&file, &path, write, owner.uid)?;
                Ok(file)
            };
            return match access {
                Access::Read => existing(OFlags::RDONLY, false),
                // Only the lock's holder gets here, so what has the name is stale or planted.
                Access::Pid => match self.remove(name) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                    _ => create_for(dir, name.as_ref(), OFlags::WRONLY, owner, &path),
                },
                Access::Lock => {
                    let deadline = Instant::now() + ACQUIRE_RETRY;
                    loop {
                        match create_for(dir, name.as_ref(), OFlags::RDWR, owner, &path) {
                            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                            made => break made,
                        }
                        match existing(OFlags::RDWR, true) {
                            // Another start may have made it and be about to hand it over.
                            Err(_) if Instant::now() < deadline => {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            found => break found,
                        }
                    }
                }
            };
        }
        let mut opts = OpenOptions::new();
        match access {
            Access::Read => opts.read(true),
            Access::Lock => opts.read(true).write(true).create(true).truncate(false),
            Access::Pid => opts.write(true).create(true).truncate(true),
        };
        no_follow(&mut opts).open(path)
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        #[cfg(unix)]
        if let Some(dir) = &self.fd {
            return rustix::fs::unlinkat(dir, name, rustix::fs::AtFlags::empty())
                .map_err(io::Error::from);
        }
        std::fs::remove_file(self.paths.instance_dir.join(name))
    }

    /// The PID in `name`, if it exists and parses.
    fn read_pid(&self, name: &str) -> Option<u32> {
        let mut file = self.open(name, Access::Read).ok()?;
        // Its number is told, so one of someone else's must be one that everybody may read, as in beals-files: the user
        // can move a private file of root's here. Not for the lock file, of which only the lock is looked at.
        #[cfg(unix)]
        if let Some(owner) = self.paths.owner {
            use std::os::unix::fs::MetadataExt;
            let meta = file.metadata().ok()?;
            if meta.uid() != owner.uid && meta.mode() & 0o004 == 0 {
                return None;
            }
        }
        let mut text = String::new();
        io::Read::read_to_string(&mut file, &mut text).ok()?;
        text.trim().parse().ok()
    }
}

/// Why the lock could not be acquired. Whichever it is, don't start: with [`LockError::Io`] it isn't
/// known whether another process holds the lock. Kind `PermissionDenied` there can well mean that an
/// elevated one does (see [`acquire`]).
#[derive(Debug)]
pub enum LockError {
    /// `what` is the noun the caller gave [`acquire_as`] (`instance` for [`acquire`]).
    AlreadyRunning {
        pid: Option<u32>,
        what: &'static str,
    },
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::AlreadyRunning { pid, what } => {
                write!(f, "another {what} is already running (pid {pid:?})")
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
#[must_use]
pub fn lock_file(paths: &Paths, stem: &str) -> PathBuf {
    paths.instance_dir.join(lock_name(stem))
}

/// `<instance_dir>/<stem>.pid`.
#[must_use]
pub fn pid_file(paths: &Paths, stem: &str) -> PathBuf {
    paths.instance_dir.join(pid_name(stem))
}

fn lock_name(stem: &str) -> String {
    format!("{stem}.lock")
}

fn pid_name(stem: &str) -> String {
    format!("{stem}.pid")
}

/// The PID the lock's holder recorded, if the file exists and parses.
#[must_use]
pub fn read_pid(paths: &Paths, stem: &str) -> Option<u32> {
    Folder::new(paths).ok()?.read_pid(&pid_name(stem))
}

/// Opens without following a symlink on Unix: root acting for a user must not be led to another
/// file by a link the user planted in the instance folder (and see [`Folder`] for the folders on
/// the way). (Windows: not needed, creating a link there takes a privilege.)
fn no_follow(opts: &mut OpenOptions) -> &mut OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    opts
}

/// How long [`acquire`] keeps retrying a lock that only [`probe`]s hold.
const ACQUIRE_RETRY: Duration = Duration::from_millis(250);

/// Takes the lock `stem` names and records this process's PID.
///
/// Another holder's (exclusive) lock fails at once. A lock held only by [`probe`]s (shared, for
/// an instant) is retried for up to [`ACQUIRE_RETRY`]. Retrying a holder's lock instead would
/// let a losing process of a start race take over as soon as the winner is stopped.
///
/// An elevated process of the same user counts like any other holder: the OS keeps the lock with the
/// file, whoever took it. On Windows that holds in the user's own folders, whichever process made them:
/// what is made there inherits full access for the user. Elsewhere, and on Unix, where an app started
/// with `sudo` leaves files and folders of root's, this user may not be allowed to open the file. If
/// they can read it, the holder is still seen. If not, it's an error of kind `PermissionDenied`, never
/// a free lock: don't start then.
///
/// # Errors
///
/// [`LockError::AlreadyRunning`] if another process holds the lock; [`LockError::Io`] if the lock
/// or PID file can't be opened, locked or written, or when acting for another user the lock file
/// is not theirs (if no daemon is running, delete it: an older version's interrupted start can
/// leave one, but a daemon started as plain root may hold one right now).
pub fn acquire(paths: &Paths, stem: &str) -> Result<InstanceLock, LockError> {
    acquire_as(paths, stem, "instance")
}

/// [`acquire`], naming the holder in the error: "another `what` is already running" (for
/// example `daemon`, `tray` or `window`).
///
/// # Errors
///
/// As [`acquire`].
pub fn acquire_as(
    paths: &Paths,
    stem: &str,
    what: &'static str,
) -> Result<InstanceLock, LockError> {
    acquire_within(paths, stem, what, ACQUIRE_RETRY)
}

fn acquire_within(
    paths: &Paths,
    stem: &str,
    what: &'static str,
    retry: Duration,
) -> Result<InstanceLock, LockError> {
    let folder = Folder::new(paths)?;
    let pid_name = pid_name(stem);
    let file = match folder.open(&lock_name(stem), Access::Lock) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            // An elevated holder's file can be one that this user may only read, which is enough to
            // see the lock.
            return Err(match probe(paths, stem) {
                Ok(LockState::Held { pid }) => LockError::AlreadyRunning { pid, what },
                _ => e.into(),
            });
        }
        file => file?,
    };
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
                pid: folder.read_pid(&pid_name),
                what,
            });
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // Both files are the user's before the PID is written.
    let mut pid = folder.open(&pid_name, Access::Pid)?;
    pid.write_all(std::process::id().to_string().as_bytes())?;
    Ok(InstanceLock {
        _file: file,
        folder,
        pid_name,
    })
}

/// The lock file, opened to read as [`probe`] does: never through a symlink, and acting for another
/// user, only a regular file, and one with a second name only if it is that user's. It may still be
/// someone else's: the caller checks the owner. For beals-daemon, which asks the OS who holds it.
///
/// # Errors
///
/// As [`probe`]: the I/O error, a missing file included.
#[doc(hidden)]
pub fn open_lock_file(paths: &Paths, stem: &str) -> io::Result<File> {
    Folder::new(paths)?.open(&lock_name(stem), Access::Read)
}

/// Checks whether the lock is held without keeping it.
///
/// Takes a *shared* lock for an instant: concurrent probes never see each other as a holder,
/// only an exclusive lock counts. Opens the file read-only and never creates it, so it works
/// for a user who cannot write the lock file (a missing file is free). A symlinked lock file is
/// an error on Unix.
///
/// # Errors
///
/// Returns the I/O error if the lock file exists but can't be opened or locked (a missing file is
/// not an error). It says nothing about whether the lock is held: take it as "may be running". An
/// elevated holder can be behind a `PermissionDenied`, as [`acquire`] says.
pub fn probe(paths: &Paths, stem: &str) -> io::Result<LockState> {
    let file = match open_lock_file(paths, stem) {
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

    use std::path::Path;

    /// Opens the lock file by path, as [`acquire`] does when not acting for another user.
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
            Err(LockError::AlreadyRunning { pid, .. }) => assert_eq!(pid, Some(std::process::id())),
            other => panic!("expected AlreadyRunning, got {other:?}"),
        }
        assert!(matches!(
            probe(&paths, "appd").unwrap(),
            LockState::Held { pid: Some(_) }
        ));
    }

    /// A lock file that can't be given to the user is removed, and a lock file that is someone
    /// else's is refused, never written or given away (the owner rule itself is tested in
    /// `platform::unix`).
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
        assert!(!lock_file(&paths, "appd").exists());
        // Ours, while the user is someone else: the stand-in for a root-owned file.
        std::fs::write(lock_file(&paths, "appd"), "keep").unwrap();
        refused_acquire(&paths);
        assert_eq!(
            std::fs::read_to_string(lock_file(&paths, "appd")).unwrap(),
            "keep"
        );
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

    /// Acting for a user (really us, so no root is needed): no symlink of theirs is followed, on
    /// the way to the instance folder, as the folder or as the lock file, and a lock file with a
    /// second name (a hard link) is refused. A link as the PID file is replaced by a new file.
    /// Nothing behind them changes.
    #[cfg(unix)]
    #[test]
    fn acting_for_a_user_refuses_their_symlinks_and_hard_links() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        if crate::is_elevated() {
            return; // root's own symlinks are always followed
        }
        let t = tempfile::tempdir().unwrap();
        // Whatever the umask: a trusted link isn't followed in a group-writable folder.
        std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let me = crate::Owner {
            uid: rustix::process::geteuid().as_raw(),
            gid: rustix::process::getegid().as_raw(),
        };
        let for_me = |dir: PathBuf| {
            let mut paths = Paths::for_dir(dir);
            paths.owner = Some(me);
            paths
        };
        let real = t.path().join("real");
        std::fs::create_dir_all(real.join("inst")).unwrap();
        let victim = t.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        let link = t.path().join("link");
        symlink(&real, &link).unwrap();
        let refused = |paths: &Paths| {
            match acquire(paths, "appd") {
                Err(LockError::Io(e)) => {
                    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
                }
                other => panic!("expected a refusal, got {other:?}"),
            }
            assert!(probe(paths, "appd").is_err());
        };
        let untouched = || {
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
            let made: Vec<_> = std::fs::read_dir(real.join("inst")).unwrap().collect();
            assert!(made.is_empty(), "{made:?}");
        };

        // A folder on the way, and the instance folder itself.
        refused(&for_me(link.join("inst")));
        let inst_link = t.path().join("inst-link");
        symlink(real.join("inst"), &inst_link).unwrap();
        refused(&for_me(inst_link.clone()));
        assert_eq!(read_pid(&for_me(inst_link), "appd"), None);
        untouched();

        // The PID file as a symlink, then a hard link: replaced, the victim never written.
        let paths = for_me(t.path().join("own"));
        std::fs::create_dir(&paths.instance_dir).unwrap();
        symlink(&victim, pid_file(&paths, "appd")).unwrap();
        let held = acquire(&paths, "appd").unwrap();
        assert_eq!(read_pid(&paths, "appd"), Some(std::process::id()));
        drop(held);
        untouched();
        std::fs::hard_link(&victim, pid_file(&paths, "appd")).unwrap();
        let held = acquire(&paths, "appd").unwrap();
        assert_eq!(read_pid(&paths, "appd"), Some(std::process::id()));
        drop(held);
        untouched();
        // The lock file as a symlink, then a hard link.
        std::fs::remove_file(lock_file(&paths, "appd")).unwrap();
        symlink(&victim, lock_file(&paths, "appd")).unwrap();
        refused(&paths);
        std::fs::remove_file(lock_file(&paths, "appd")).unwrap();
        std::fs::hard_link(&victim, lock_file(&paths, "appd")).unwrap();
        refused_acquire(&paths);
        std::fs::remove_file(lock_file(&paths, "appd")).unwrap();
        assert!(!pid_file(&paths, "appd").exists());
        untouched();

        // Without them it works; a symlink the trusted uid owns is followed.
        let held = acquire(&paths, "appd").unwrap();
        assert_eq!(read_pid(&paths, "appd"), Some(std::process::id()));
        drop(held);
        assert!(!pid_file(&paths, "appd").exists());
        let mut trusted = for_me(link.join("inst"));
        trusted.trust = me.uid;
        let held = acquire(&trusted, "appd").unwrap();
        assert!(real.join("inst").join("appd.pid").exists());
        assert!(matches!(
            probe(&trusted, "appd").unwrap(),
            LockState::Held { .. }
        ));
        drop(held);
        assert!(!real.join("inst").join("appd.pid").exists());
        // Only folders are handed over, never a file.
        assert!(trusted.hand_over(&real.join("inst")).is_ok());
        assert!(
            trusted
                .hand_over(&real.join("inst").join("appd.lock"))
                .is_err()
        );
        let e = for_me(link.join("inst"))
            .hand_over(&link.join("inst"))
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
    }

    /// Runs `f` on a thread and fails if it takes longer than a few seconds (a blocked open).
    #[cfg(unix)]
    fn within<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(5))
            .expect("blocked, on a FIFO?")
    }

    #[cfg(unix)]
    fn mkfifo(path: &Path) {
        let made = std::process::Command::new("mkfifo").arg(path).status();
        assert!(made.unwrap().success(), "mkfifo {}", path.display());
    }

    /// Acting for a user: a FIFO as the lock file is refused at once (it would block root while it
    /// holds the lock), and so is reading a file of someone else's with a second name. A FIFO as
    /// the PID file is replaced.
    #[cfg(unix)]
    #[test]
    fn acting_for_a_user_refuses_fifos_and_others_hard_links() {
        let (t, mut paths) = temp_dir();
        let uid = rustix::process::geteuid().as_raw();
        paths.owner = Some(crate::Owner {
            uid,
            gid: rustix::process::getegid().as_raw(),
        });
        mkfifo(&pid_file(&paths, "appd"));
        let p = paths.clone();
        assert_eq!(within(move || read_pid(&p, "appd")), None);
        let p = paths.clone();
        let held = within(move || acquire(&p, "appd")).unwrap();
        assert_eq!(read_pid(&paths, "appd"), Some(std::process::id()));
        drop(held);

        std::fs::remove_file(lock_file(&paths, "appd")).unwrap();
        mkfifo(&lock_file(&paths, "appd"));
        let p = paths.clone();
        assert!(matches!(
            within(move || acquire(&p, "appd")),
            Err(LockError::Io(_))
        ));
        let p = paths.clone();
        assert!(within(move || probe(&p, "appd")).is_err());
        std::fs::remove_file(lock_file(&paths, "appd")).unwrap();

        // A PID file with a second name: ours, so readable; for another owner, not.
        std::fs::write(pid_file(&paths, "appd"), "4242").unwrap();
        std::fs::hard_link(pid_file(&paths, "appd"), t.path().join("other")).unwrap();
        assert_eq!(read_pid(&paths, "appd"), Some(4242));
        if uid != 0 {
            paths.owner = paths.owner.map(|o| crate::Owner { uid: uid + 1, ..o });
            assert_eq!(read_pid(&paths, "appd"), None);
        }
    }

    /// Paths of someone else's, as root has when it acts for a user: this process's files are not theirs.
    #[cfg(unix)]
    fn for_someone_else(paths: &Paths) -> Paths {
        let mut paths = paths.clone();
        paths.owner = Some(crate::Owner {
            uid: rustix::process::geteuid().as_raw() + 1,
            gid: rustix::process::getegid().as_raw(),
        });
        paths
    }

    #[cfg(unix)]
    fn make_private(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// A private file of root's that the user moved to the PID file's name: its number isn't told.
    #[cfg(unix)]
    #[test]
    fn a_private_pid_file_of_someone_elses_is_not_read() {
        let (_t, paths) = temp_dir();
        std::fs::write(pid_file(&paths, "appd"), "4242").unwrap();
        make_private(&pid_file(&paths, "appd"));
        assert_eq!(read_pid(&for_someone_else(&paths), "appd"), None);
    }

    /// The lock file of a daemon started as plain root with a tight umask: whoever acts for the user
    /// still sees that it is held.
    #[cfg(unix)]
    #[test]
    fn a_private_lock_file_of_someone_elses_still_shows_its_holder() {
        let (_t, paths) = temp_dir();
        let _held = acquire(&paths, "appd").unwrap();
        make_private(&lock_file(&paths, "appd"));
        let theirs = for_someone_else(&paths);
        let state = probe(&theirs, "appd");
        assert!(matches!(state, Ok(LockState::Held { .. })), "{state:?}");
        let lock = acquire(&theirs, "appd");
        assert!(
            matches!(lock, Err(LockError::AlreadyRunning { .. })),
            "{lock:?}"
        );
    }

    #[cfg(unix)]
    fn refused_acquire(paths: &Paths) {
        match acquire(paths, "appd") {
            Err(LockError::Io(e)) => assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}"),
            other => panic!("expected a refusal, got {other:?}"),
        }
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
    fn the_error_names_the_holder() {
        let (_t, paths) = temp_dir();
        let _held = acquire_as(&paths, "appd", "daemon").unwrap();
        let pid = std::process::id();
        let err = acquire_as(&paths, "appd", "daemon").unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("another daemon is already running (pid Some({pid}))")
        );
        let err = acquire(&paths, "appd").unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("another instance is already running (pid Some({pid}))")
        );
    }

    #[test]
    fn tray_lock_is_separate_from_daemon_lock() {
        let (_t, paths) = temp_dir();
        let _daemon = acquire(&paths, "appd").unwrap();
        let tray = acquire(&paths, "app-tray").unwrap();
        assert!(matches!(
            acquire(&paths, "app-tray"),
            Err(LockError::AlreadyRunning { pid: Some(_), .. })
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
            Err(LockError::AlreadyRunning { pid: Some(_), .. })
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
    fn a_longer_retry_waits_out_a_probe_but_not_a_holder() {
        let (_t, paths) = temp_dir();
        let probe_file = open_lock(&lock_file(&paths, "appd")).unwrap();
        probe_file.try_lock_shared().unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            probe_file.unlock().unwrap();
        });
        let held = acquire_within(&paths, "appd", "instance", Duration::from_secs(30));
        release.join().unwrap();
        assert!(held.is_ok(), "{held:?}");
        let started = Instant::now();
        assert!(matches!(
            acquire_within(&paths, "appd", "instance", Duration::from_secs(30)),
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

    /// A lock file that this user can't write to, as one that an elevated process made can be: the
    /// lock on it is seen, and without one the file still isn't free to take.
    #[test]
    fn acquire_sees_the_holder_of_a_lock_file_it_cannot_write() {
        if cfg!(unix) && crate::is_elevated() {
            return; // root can write to any file
        }
        let (_t, paths) = temp_dir();
        let held = acquire(&paths, "appd").unwrap();
        let path = lock_file(&paths, "appd");
        set_readonly(&path, true);
        let running = acquire_as(&paths, "appd", "daemon");
        drop(held);
        let free = acquire(&paths, "appd");
        set_readonly(&path, false);
        let pid = Some(std::process::id());
        assert!(
            matches!(running, Err(LockError::AlreadyRunning { pid: found, what: "daemon" }) if found == pid),
            "{running:?}"
        );
        assert!(
            matches!(&free, Err(LockError::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied),
            "{free:?}"
        );
    }

    /// A folder that this user can't open, as root can leave one: whether the lock is held isn't
    /// known, and that is an error and never "free".
    #[cfg(unix)]
    #[test]
    fn a_folder_it_cannot_open_is_an_error_not_free() {
        use std::os::unix::fs::PermissionsExt;
        if crate::is_elevated() {
            return; // root can open any folder
        }
        let (t, paths) = temp_dir();
        let _held = acquire(&paths, "appd").unwrap();
        let mode = |mode| std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(mode));
        mode(0o000).unwrap();
        let (state, lock) = (probe(&paths, "appd"), acquire(&paths, "appd"));
        mode(0o700).unwrap();
        assert_eq!(state.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(
            matches!(&lock, Err(LockError::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied),
            "{lock:?}"
        );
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
        let sid = beals_platform::user_id().unwrap();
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
