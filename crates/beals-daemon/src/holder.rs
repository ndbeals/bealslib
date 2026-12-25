//! Who holds the daemon's lock, and whether that one has gone. Everything that starts, stops or replaces a
//! daemon asks here, so that a new daemon is never taken for the old one.

use std::io;
use std::time::Duration;

use beals_instance::{LockState, Paths, probe};
use tokio::time::Instant;

use crate::StopError;

/// How often the lock is looked at. Short: a holder isn't known before two looks.
const LOOK: Duration = Duration::from_millis(20);
/// How often [`while_held`] tries again.
const RETRY: Duration = Duration::from_millis(100);

/// The process that holds the lock `stem`, to see when it has gone.
///
/// The lock doesn't say who holds it, only the PID file beside it does, and for a moment that can be missing
/// or still name a daemon that was killed earlier. So a missing PID says nothing, and one that was only read
/// is believed once two looks in a row find it. If the next daemon gets the same PID, it is taken for the old one:
/// a wait then ends with its limit.
pub(crate) struct Holder<'a> {
    paths: &'a Paths,
    stem: &'a str,
    pid: Option<u32>,
    /// What the last look read, while `pid` isn't known.
    read: Option<u32>,
}

impl<'a> Holder<'a> {
    /// Whoever holds it now.
    pub(crate) fn now(paths: &'a Paths, stem: &'a str) -> Self {
        Holder {
            paths,
            stem,
            pid: None,
            read: None,
        }
    }

    /// The process `pid`, which is known to hold it.
    pub(crate) fn known(paths: &'a Paths, stem: &'a str, pid: u32) -> Self {
        Holder {
            pid: Some(pid),
            ..Self::now(paths, stem)
        }
    }

    /// The daemon that was just connected to. It listens, so it has written its PID.
    pub(crate) fn connected(paths: &'a Paths, stem: &'a str) -> io::Result<Self> {
        Ok(match probe(paths, stem)? {
            LockState::Held { pid: Some(pid) } => Self::known(paths, stem, pid),
            _ => Self::now(paths, stem),
        })
    }

    /// Whether it has gone: the lock is free, or another process holds it.
    pub(crate) fn has_gone(&mut self) -> io::Result<bool> {
        let read = match probe(self.paths, self.stem)? {
            LockState::Free => return Ok(true),
            LockState::Held { pid } => pid,
        };
        if self.pid.is_some() {
            return Ok(read.is_some() && read != self.pid);
        }
        if read == self.read {
            self.pid = read;
        }
        self.read = read;
        Ok(false)
    }

    /// Waits until it has gone. False when it is still there at `deadline`.
    pub(crate) async fn gone_by(&mut self, deadline: Instant) -> io::Result<bool> {
        by(deadline, || self.has_gone()).await
    }
}

/// Waits until nothing holds the lock `stem`. False when something still does at `deadline`.
pub(crate) async fn free_by(paths: &Paths, stem: &str, deadline: Instant) -> io::Result<bool> {
    by(deadline, || Ok(probe(paths, stem)? == LockState::Free)).await
}

async fn by(deadline: Instant, mut done: impl FnMut() -> io::Result<bool>) -> io::Result<bool> {
    loop {
        if done()? {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(LOOK).await;
    }
}

/// What `get` finds, which is called again for as long as something holds the lock `stem`. `None`: nothing does.
///
/// # Errors
///
/// That of `get` or of the lock, and `StopError::Timeout` at `deadline`.
pub(crate) async fn while_held<T, E>(
    paths: &Paths,
    stem: &str,
    deadline: Instant,
    mut get: impl AsyncFnMut() -> Result<Option<T>, StopError<E>>,
) -> Result<Option<T>, StopError<E>> {
    loop {
        if let Some(found) = get().await? {
            return Ok(Some(found));
        }
        if probe(paths, stem)? == LockState::Free {
            return Ok(None);
        }
        if Instant::now() >= deadline {
            return Err(StopError::Timeout);
        }
        tokio::time::sleep(RETRY).await;
    }
}

#[cfg(test)]
mod tests {
    use beals_instance::{acquire, pid_file};

    use super::*;

    /// Runs `test` with the lock taken. It gets the folder, and a function that writes the PID file.
    fn held(test: impl FnOnce(&Paths, &dyn Fn(&str))) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(dir.path().to_path_buf());
        let lock = acquire(&paths, "appd").unwrap();
        test(&paths, &|pid| {
            std::fs::write(pid_file(&paths, "appd"), pid).unwrap();
        });
        drop(lock);
    }

    #[test]
    fn a_holder_has_gone_once_another_one_is_there() {
        held(|paths, write_pid| {
            let mut holder = Holder::known(paths, "appd", 7);
            // The file is removed just before the lock is given up, and written just after it is taken.
            for pid in ["7", "", "7"] {
                write_pid(pid);
                assert!(!holder.has_gone().unwrap(), "{pid:?}");
            }
            write_pid("8");
            assert!(holder.has_gone().unwrap());
        });
    }

    #[test]
    fn a_pid_a_killed_daemon_left_is_not_the_holders() {
        held(|paths, write_pid| {
            let mut holder = Holder::now(paths, "appd");
            for pid in ["7", "", "8", "8"] {
                write_pid(pid);
                assert!(!holder.has_gone().unwrap(), "{pid:?}");
            }
            write_pid("9");
            assert!(holder.has_gone().unwrap());
        });
    }

    #[test]
    fn nobody_holds_a_free_lock() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(dir.path().to_path_buf());
        assert!(Holder::now(&paths, "appd").has_gone().unwrap());
        assert!(Holder::known(&paths, "appd", 7).has_gone().unwrap());
    }
}
