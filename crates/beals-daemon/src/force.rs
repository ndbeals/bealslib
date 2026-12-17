//! Killing the daemon when asking it to stop is not enough, but only once it is proven to be
//! the lock holder.

use std::convert::Infallible;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use beals_instance::{LockState, Paths, pid_file, probe, read_pid};

use crate::platform::Proof;
use crate::{ExeSpec, StopError, StopOutcome};

/// How long [`force_stop`] waits for the lock to come free after the kill.
const FORCE_STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`force_stop`] waits for the PID file to name a verifiable daemon (a just-started
/// daemon writes it right after taking the lock).
const FORCE_VERIFY_TIMEOUT: Duration = Duration::from_secs(1);

/// Whether a process is provably the daemon that wrote the PID file: its executable's file name
/// is `exe_name` (ignoring case, and a ` (deleted)` Linux adds once the file was replaced), and
/// it started no later than the PID file was written (one started afterwards got a reused PID).
fn is_daemon_process(
    image: &Path,
    exe_name: &str,
    started: SystemTime,
    pid_written: SystemTime,
) -> bool {
    let is_daemon_exe = image.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        name.strip_suffix(" (deleted)")
            .unwrap_or(&name)
            .eq_ignore_ascii_case(exe_name)
    });
    is_daemon_exe && started <= pid_written
}

/// Opens `pid` if it is provably the lock holder's process (see [`is_daemon_process`]) and the
/// PID file still names it.
fn open_daemon_process(paths: &Paths, stem: &str, exe_name: &str, pid: u32) -> Option<Proof> {
    let written = std::fs::metadata(pid_file(paths, stem))
        .ok()?
        .modified()
        .ok()?;
    let proof = Proof::open(pid).ok()?;
    let image = proof.image().ok()?;
    let started = proof.started().ok()?;
    let unchanged = read_pid(paths, stem) == Some(pid);
    (unchanged && is_daemon_process(&image, exe_name, started, written)).then_some(proof)
}

/// Kills the daemon process holding the lock `lock_stem`.
///
/// Kills only a process that is provably the lock holder: the lock must be held, and the PID in
/// the PID file must belong to the daemon executable `exe` names, started before the file was
/// written. A stale PID (left by a killed daemon, or read while a new daemon has the lock but
/// hasn't written its PID yet) is re-checked for a moment and then refused rather than killed.
///
/// # Errors
///
/// Fails when the lock cannot be probed, when the lock holder's PID is unknown or cannot be
/// verified as the daemon (`StopError::UnknownPid`, `StopError::UnverifiedPid`), when the kill
/// fails while the lock is still held, or when the lock is still held after the kill.
pub fn force_stop(
    paths: &Paths,
    lock_stem: &str,
    exe: &ExeSpec,
) -> Result<StopOutcome, StopError<Infallible>> {
    let exe_name = crate::exe::file_name(exe.name);
    let verify_deadline = Instant::now() + FORCE_VERIFY_TIMEOUT;
    let proof = loop {
        let pid = match probe(paths, lock_stem)? {
            LockState::Free => return Ok(StopOutcome::NotRunning),
            LockState::Held { pid } => pid,
        };
        if let Some(proof) =
            pid.and_then(|pid| open_daemon_process(paths, lock_stem, &exe_name, pid))
        {
            break proof;
        }
        if Instant::now() >= verify_deadline {
            return Err(match pid {
                None => StopError::UnknownPid,
                Some(pid) => StopError::UnverifiedPid { pid, exe: exe_name },
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if let Err(e) = proof.kill() {
        // It may have exited on its own in the meantime.
        if probe(paths, lock_stem)? == LockState::Free {
            return Ok(StopOutcome::Stopped);
        }
        return Err(StopError::Io(e));
    }
    let deadline = Instant::now() + FORCE_STOP_TIMEOUT;
    while probe(paths, lock_stem)? != LockState::Free {
        if Instant::now() >= deadline {
            return Err(StopError::Timeout);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(StopOutcome::Stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: SystemTime = SystemTime::UNIX_EPOCH;

    fn later() -> SystemTime {
        T0 + Duration::from_secs(1)
    }

    #[test]
    fn daemon_process_check() {
        let daemon = Path::new("/x/appd");
        assert!(is_daemon_process(daemon, "appd", T0, later()));
        assert!(is_daemon_process(daemon, "appd", T0, T0));
        assert!(is_daemon_process(
            Path::new("/x/APPD.EXE"),
            "appd.exe",
            T0,
            later()
        ));
        assert!(!is_daemon_process(
            Path::new("/x/notepad.exe"),
            "appd.exe",
            T0,
            later()
        ));
        assert!(!is_daemon_process(
            Path::new("/x/appd-old"),
            "appd",
            T0,
            later()
        ));
    }

    #[test]
    fn a_replaced_exe_still_matches() {
        assert!(is_daemon_process(
            Path::new("/usr/bin/appd (deleted)"),
            "appd",
            T0,
            later()
        ));
    }

    #[test]
    fn a_process_started_after_the_pid_file_is_refused() {
        assert!(!is_daemon_process(
            Path::new("/usr/bin/appd"),
            "appd",
            later(),
            T0
        ));
    }

    #[test]
    fn force_proof_inspects_our_own_process() {
        let me = Proof::open(std::process::id()).unwrap();
        assert_eq!(me.image().unwrap(), std::env::current_exe().unwrap());
        let started = me.started().unwrap();
        let now = SystemTime::now();
        assert!(started <= now, "{started:?} is after {now:?}");
        assert!(started > now - Duration::from_hours(24));
    }
}
