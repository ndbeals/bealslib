//! A [`RealFs`] for tests that can fail chosen calls and never sleeps. The `testing` feature.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::fs::{Fs, Meta, RealFs, Replaced, Times};

const REAL: RealFs = RealFs::new("test");

/// A kind of [`Fs`] call, for choosing which ones fail. `Fs::exists`, `walk` and `copy_new` are made of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `Fs::read` and `Fs::read_range`.
    Read,
    List,
    ListFolders,
    Metadata,
    CreateDir,
    Replace,
    WriteNew,
    /// By the path the file is moved from.
    RenameNew,
    SetTimes,
    Remove,
}

struct Failure {
    op: Op,
    path: PathBuf,
    left: usize,
    error: fn() -> io::Error,
}

/// Something to do just before a call, once.
struct Hook {
    op: Op,
    path: PathBuf,
    run: Option<Box<dyn FnOnce() + Send>>,
}

#[derive(Default)]
struct State {
    failures: Vec<Failure>,
    hooks: Vec<Hook>,
    pauses: Vec<Duration>,
}

/// Wraps [`RealFs`]. Clones share their failures, so a test can keep a handle after giving one
/// away. The app name is always `test`, so leftover temporary files end in `.test-tmp`.
#[derive(Clone, Default)]
pub struct TestFs {
    state: Arc<Mutex<State>>,
}

impl TestFs {
    #[must_use]
    pub fn new() -> TestFs {
        TestFs::default()
    }

    /// Makes the next `times` calls of `op` on exactly `path` fail with a permission error.
    pub fn fail(&self, op: Op, path: &Path, times: usize) {
        self.fail_with(op, path, times, || {
            io::Error::new(io::ErrorKind::PermissionDenied, "injected failure")
        });
    }

    /// Like [`TestFs::fail`], with the error to return (for example a raw OS error).
    ///
    /// # Panics
    ///
    /// Panics if the internal state lock is poisoned.
    pub fn fail_with(&self, op: Op, path: &Path, times: usize, error: fn() -> io::Error) {
        self.state.lock().unwrap().failures.push(Failure {
            op,
            path: path.to_path_buf(),
            left: times,
            error,
        });
    }

    /// Runs `run` once, just before the next `op` on exactly `path` (and before any failure that
    /// was set for it), for a change that happens between two of the store's calls.
    ///
    /// # Panics
    ///
    /// Panics if the internal state lock is poisoned.
    pub fn before(&self, op: Op, path: &Path, run: impl FnOnce() + Send + 'static) {
        self.state.lock().unwrap().hooks.push(Hook {
            op,
            path: path.to_path_buf(),
            run: Some(Box::new(run)),
        });
    }

    /// The waits asked for so far, none of which actually happened.
    ///
    /// # Panics
    ///
    /// Panics if the internal state lock is poisoned.
    #[must_use]
    pub fn pauses(&self) -> Vec<Duration> {
        self.state.lock().unwrap().pauses.clone()
    }

    fn check(&self, op: Op, path: &Path) -> io::Result<()> {
        // Outside the lock: the hook may use this file system too.
        let hook = {
            let mut state = self.state.lock().unwrap();
            let hit = state
                .hooks
                .iter_mut()
                .find(|h| h.op == op && h.path == path && h.run.is_some());
            hit.and_then(|h| h.run.take())
        };
        if let Some(run) = hook {
            run();
        }
        let mut state = self.state.lock().unwrap();
        let hit = state
            .failures
            .iter_mut()
            .find(|f| f.op == op && f.left > 0 && f.path == path);
        match hit {
            Some(failure) => {
                failure.left -= 1;
                Err((failure.error)())
            }
            None => Ok(()),
        }
    }
}

impl Fs for TestFs {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.check(Op::Read, path)?;
        REAL.read(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.check(Op::List, dir)?;
        REAL.list(dir)
    }

    fn list_folders(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.check(Op::ListFolders, dir)?;
        REAL.list_folders(dir)
    }

    fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        self.check(Op::Metadata, path)?;
        REAL.metadata(path)
    }

    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Option<Vec<u8>>> {
        self.check(Op::Read, path)?;
        REAL.read_range(path, offset, len)
    }

    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
        self.check(Op::CreateDir, dir)?;
        REAL.create_dir(dir, private)
    }

    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced> {
        self.check(Op::Replace, path)?;
        REAL.replace(path, expected, new, private)
    }

    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
        self.check(Op::WriteNew, path)?;
        REAL.write_new(path, bytes, private)
    }

    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.check(Op::RenameNew, from)?;
        REAL.rename_new(from, to)
    }

    fn set_times(&self, path: &Path, times: Times) -> io::Result<()> {
        self.check(Op::SetTimes, path)?;
        REAL.set_times(path, times)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.check(Op::Remove, path)?;
        REAL.remove(path)
    }

    fn pause(&self, d: Duration) {
        self.state.lock().unwrap().pauses.push(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_behaves_and_can_fail_the_newer_calls() {
        let tmp = tempfile::tempdir().unwrap();
        let fs = TestFs::new();
        crate::fs::tests::behaves(&fs, tmp.path());

        let path = tmp.path().join("x.toml");
        std::fs::write(&path, b"x").unwrap();
        for op in [Op::Metadata, Op::Read, Op::RenameNew, Op::SetTimes] {
            fs.fail(op, &path, 1);
        }
        fs.fail(Op::ListFolders, tmp.path(), 1);
        assert!(fs.exists(&path).is_err());
        assert!(fs.read_range(&path, 0, 1).is_err());
        assert!(fs.rename_new(&path, &tmp.path().join("y.toml")).is_err());
        assert!(fs.set_times(&path, Times::default()).is_err());
        assert!(fs.walk(tmp.path()).is_err());
        assert!(fs.exists(&path).unwrap());
    }

    #[test]
    fn a_failed_replace_fails_once_and_then_works() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.toml");
        std::fs::write(&path, b"old").unwrap();
        let fs = TestFs::new();
        fs.fail(Op::Replace, &path, 1);

        let first = fs.replace(&path, Some(b"old"), Some(b"new"), false);
        assert_eq!(first.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read(&path).unwrap(), b"old");

        let second = fs.replace(&path, Some(b"old"), Some(b"new"), false);
        assert_eq!(second.unwrap(), Replaced::Done);
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
    }
}
