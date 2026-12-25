//! Who holds the daemon's lock, and whether that one has gone. Everything that starts, stops or replaces a
//! daemon asks here, so that a new daemon is never taken for the old one.

use std::io;
use std::time::Duration;

use beals_instance::{LockState, Paths, probe};
use tokio::time::Instant;

use crate::StopError;

/// How often the lock is looked at.
const LOOK: Duration = Duration::from_millis(20);
/// How often [`while_held`] tries again.
const RETRY: Duration = Duration::from_millis(100);

/// The daemon that holds the lock `stem`, to see when it has gone.
///
/// The lock doesn't say who holds it, only the PID file beside it does, and for a moment that can be missing
/// or still name a daemon that was killed earlier. So this is only for a daemon whose PID is known for sure, and a
/// missing PID says nothing. If the next daemon gets the same PID, it is taken for the old one: a wait then ends with
/// its limit.
pub(crate) struct Holder<'a> {
    paths: &'a Paths,
    stem: &'a str,
    /// `None`: it wasn't there to read, so only a free lock tells that the daemon has gone.
    pid: Option<u32>,
}

impl<'a> Holder<'a> {
    /// The process `pid`, which is known to hold it.
    pub(crate) fn known(paths: &'a Paths, stem: &'a str, pid: u32) -> Self {
        let pid = Some(pid);
        Holder { paths, stem, pid }
    }

    /// The daemon that was just connected to. It listens, so it has written its PID.
    pub(crate) fn connected(paths: &'a Paths, stem: &'a str) -> io::Result<Self> {
        let pid = match probe(paths, stem)? {
            LockState::Held { pid } => pid,
            LockState::Free => None,
        };
        Ok(Holder { paths, stem, pid })
    }

    /// Whether it has gone: the lock is free, or another process holds it.
    pub(crate) fn has_gone(&self) -> io::Result<bool> {
        Ok(match probe(self.paths, self.stem)? {
            LockState::Free => true,
            LockState::Held { pid } => self.pid.is_some() && pid.is_some() && pid != self.pid,
        })
    }

    /// Waits until it has gone. False when it is still there at `deadline`.
    pub(crate) async fn gone_by(&self, deadline: Instant) -> io::Result<bool> {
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
            let holder = Holder::known(paths, "appd", 7);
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
    fn without_a_pid_only_a_free_lock_counts() {
        held(|paths, write_pid| {
            write_pid("");
            let holder = Holder::connected(paths, "appd").unwrap();
            for pid in ["7", "7", "8"] {
                write_pid(pid);
                assert!(!holder.has_gone().unwrap(), "{pid}");
            }
        });
    }

    #[test]
    fn nobody_holds_a_free_lock() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(dir.path().to_path_buf());
        assert!(
            Holder::connected(&paths, "appd")
                .unwrap()
                .has_gone()
                .unwrap()
        );
        assert!(Holder::known(&paths, "appd", 7).has_gone().unwrap());
    }
}
