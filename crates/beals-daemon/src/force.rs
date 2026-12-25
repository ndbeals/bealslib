//! Killing the daemon when asking it to stop is not enough, but only once it is proven to be
//! the lock holder.

use std::convert::Infallible;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

#[cfg(not(target_os = "linux"))]
use beals_instance::pid_file;
use beals_instance::{LockState, Paths, probe, read_pid};

use crate::holder::Holder;
use crate::platform::Proof;
use crate::{ExeSpec, StopError, StopOutcome};

/// How long [`force_stop`] waits for the daemon to go after the kill.
const FORCE_STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`force_stop`] waits for the PID file to name a verifiable daemon (a just-started
/// daemon writes it right after taking the lock).
const FORCE_VERIFY_TIMEOUT: Duration = Duration::from_secs(1);

/// Whether an executable's file name is `exe_name` (ignoring case, and a ` (deleted)` Linux adds
/// once the file was replaced).
fn is_daemon_exe(image: &Path, exe_name: &str) -> bool {
    image.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        name.strip_suffix(" (deleted)")
            .unwrap_or(&name)
            .eq_ignore_ascii_case(exe_name)
    })
}

/// Whether the text of a Linux `/proc/<pid>/fdinfo/<fd>` says an exclusive flock is held through
/// that descriptor: `lock:\t1: FLOCK  ADVISORY  WRITE 4242 00:2b:1234 0 EOF`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn has_exclusive_flock(fdinfo: &str) -> bool {
    fdinfo
        .lines()
        .filter_map(|line| line.strip_prefix("lock:"))
        .any(|lock| {
            let mut words = lock.split_whitespace();
            words.nth(1) == Some("FLOCK") && words.nth(1) == Some("WRITE")
        })
}

/// Whether `proof` is the process that holds the lock: the kernel says so. When root acts for a
/// user (`owner`), the lock file must also be that user's: they could otherwise make their
/// lock file a link to another user's, whose daemon really holds it.
#[cfg(target_os = "linux")]
fn is_holder(
    proof: &Proof,
    paths: &Paths,
    stem: &str,
    owner: Option<(u32, u32)>,
) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let lock = beals_instance::open_lock_file(paths, stem)?;
    if let Some((uid, _)) = owner
        && lock.metadata()?.uid() != uid
    {
        return Ok(false);
    }
    proof.holds(&lock)
}

/// Whether `proof` is the process that holds the lock, as far as this OS can tell: it started no
/// later than the PID file was written (one started afterwards got a reused PID). On macOS a user
/// root acts for (`owner`) could have forged that file, so the process must be one they run and
/// could end themselves.
#[cfg(not(target_os = "linux"))]
fn is_holder(
    proof: &Proof,
    paths: &Paths,
    stem: &str,
    owner: Option<(u32, u32)>,
) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    if let Some((uid, _)) = owner
        && proof.real_uid()? != uid
    {
        return Ok(false);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = owner; // never set on Windows; on other Unix systems `Proof::open` has refused already
    let written = std::fs::metadata(pid_file(paths, stem))?.modified()?;
    Ok(proof.started()? <= written)
}

/// Opens `pid` if it is provably the lock holder's process and the PID file still names it: its
/// executable's file name is `exe_name` (see [`is_daemon_exe`]), and [`is_holder`] (any error
/// counts as no). The process is opened first: on Linux a pidfd means the signal can only reach
/// this process (if it died and `/proc/<pid>` is another one by now, the kill fails), and on
/// Windows the handle pins it. `owner` is who root acts for (`Paths::owner`), if anyone.
fn open_daemon_process(
    paths: &Paths,
    stem: &str,
    exe_name: &str,
    pid: u32,
    owner: Option<(u32, u32)>,
) -> Option<Proof> {
    let proof = Proof::open(pid).ok()?;
    let image = proof.image().ok()?;
    if !is_daemon_exe(&image, exe_name) || !is_holder(&proof, paths, stem, owner).ok()? {
        return None;
    }
    (read_pid(paths, stem) == Some(pid)).then_some(proof)
}

/// Kills the daemon process holding the lock `lock_stem`.
///
/// Kills only a process that is provably the lock holder: the lock must be held, and the PID in
/// the PID file must belong to the daemon executable `exe` names, and to a process that holds the
/// lock. On Linux the kernel says so (an exclusive flock through one of the process's open files,
/// so a PID file someone forged can only name the holder or be refused; when root acts for a user,
/// the lock file must also be that user's). Windows and macOS can't
/// ask that, so the process must have started no later than the PID file was written; on macOS,
/// when root acts for a user, it must also be one that user runs, so a root-run daemon is refused
/// (`StopError::UnverifiedPid`) there. Other Unix systems have no proof at all, so there it always
/// refuses. A stale PID (left by a killed daemon, or read while a
/// new daemon has the lock but hasn't written its PID yet) is re-checked for a moment and then
/// refused rather than killed.
///
/// The outcome is about the daemon that was killed: it is `StopOutcome::Stopped` also when a new one has the
/// lock already, as when a tray's [`Supervisor`](crate::Supervisor) starts it at once.
///
/// # Errors
///
/// Fails when the lock cannot be probed, when the lock holder's PID is unknown or cannot be
/// verified as the daemon (`StopError::UnknownPid`, `StopError::UnverifiedPid`), when the kill
/// fails and the daemon is still there, or when it is still there 5 s after the kill.
pub fn force_stop(
    paths: &Paths,
    lock_stem: &str,
    exe: &ExeSpec,
) -> Result<StopOutcome, StopError<Infallible>> {
    let exe_name = crate::exe::file_name(exe.name);
    let verify_deadline = Instant::now() + FORCE_VERIFY_TIMEOUT;
    let (pid, proof) = loop {
        let pid = match probe(paths, lock_stem)? {
            LockState::Free => return Ok(StopOutcome::NotRunning),
            LockState::Held { pid } => pid,
        };
        if let Some(pid) = pid
            && let Some(proof) =
                open_daemon_process(paths, lock_stem, &exe_name, pid, paths.owner())
        {
            break (pid, proof);
        }
        if Instant::now() >= verify_deadline {
            return Err(match pid {
                None => StopError::UnknownPid,
                Some(pid) => StopError::UnverifiedPid { pid, exe: exe_name },
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut daemon = Holder::known(paths, lock_stem, pid);
    if let Err(e) = proof.kill() {
        // It may have exited on its own in the meantime.
        if daemon.has_gone()? {
            return Ok(StopOutcome::Stopped);
        }
        return Err(StopError::Io(e));
    }
    let deadline = Instant::now() + FORCE_STOP_TIMEOUT;
    while !daemon.has_gone()? {
        if Instant::now() >= deadline {
            return Err(StopError::Timeout);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(StopOutcome::Stopped)
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    #[test]
    fn daemon_exe_check() {
        assert!(is_daemon_exe(Path::new("/x/appd"), "appd"));
        assert!(is_daemon_exe(Path::new("/x/APPD.EXE"), "appd.exe"));
        assert!(!is_daemon_exe(Path::new("/x/notepad.exe"), "appd.exe"));
        assert!(!is_daemon_exe(Path::new("/x/appd-old"), "appd"));
    }

    #[test]
    fn a_replaced_exe_still_matches() {
        assert!(is_daemon_exe(Path::new("/usr/bin/appd (deleted)"), "appd"));
    }

    #[test]
    fn an_exclusive_flock_is_found_in_fdinfo() {
        let fdinfo =
            |lock: &str| format!("pos:\t0\nflags:\t02100002\nmnt_id:\t30\nino:\t1234\n{lock}");
        assert!(has_exclusive_flock(&fdinfo(
            "lock:\t1: FLOCK  ADVISORY  WRITE 4242 00:2b:1234 0 EOF\n"
        )));
        assert!(!has_exclusive_flock(&fdinfo(
            "lock:\t1: FLOCK  ADVISORY  READ 4242 00:2b:1234 0 EOF\n"
        )));
        assert!(!has_exclusive_flock(&fdinfo(
            "lock:\t1: POSIX  ADVISORY  WRITE 4242 00:2b:1234 0 EOF\n"
        )));
        assert!(!has_exclusive_flock(&fdinfo("")));
    }

    /// With this process as the daemon: only the lock holder is verified, and a PID file written by
    /// hand (as a user could forge one) is not enough on Linux.
    #[test]
    fn only_the_lock_holder_is_verified() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(dir.path().to_path_buf());
        let pid = std::process::id();
        let exe = std::env::current_exe().unwrap();
        let exe_name = exe.file_name().unwrap().to_string_lossy().into_owned();
        let verified = |name: &str, owner| open_daemon_process(&paths, "appd", name, pid, owner);

        let held = beals_instance::acquire(&paths, "appd").unwrap();
        assert!(verified(&exe_name, None).is_some());
        assert!(verified("another-name", None).is_none());
        #[cfg(unix)]
        {
            let uid = rustix::process::getuid().as_raw();
            assert!(verified(&exe_name, Some((uid, 0))).is_some());
            assert!(verified(&exe_name, Some((uid + 1, 0))).is_none());
        }

        // The lock is gone, and a PID file names this process anyway.
        drop(held);
        let pid_path = beals_instance::pid_file(&paths, "appd");
        std::fs::write(&pid_path, pid.to_string()).unwrap();
        if cfg!(target_os = "linux") {
            assert!(verified(&exe_name, None).is_none());
        } else {
            assert!(verified(&exe_name, None).is_some());
            let file = std::fs::OpenOptions::new()
                .write(true)
                .open(&pid_path)
                .unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
            assert!(verified(&exe_name, None).is_none());
        }
    }

    #[test]
    fn force_proof_inspects_our_own_process() {
        let me = Proof::open(std::process::id()).unwrap();
        assert_eq!(me.image().unwrap(), std::env::current_exe().unwrap());
        #[cfg(not(target_os = "linux"))]
        {
            let started = me.started().unwrap();
            let now = SystemTime::now();
            assert!(started <= now, "{started:?} is after {now:?}");
            assert!(started > now - Duration::from_hours(24));
        }
    }
}
