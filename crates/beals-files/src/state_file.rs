//! A value the program keeps in a file of its own. See [`StateFile`]. The `serde-file` feature.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::warn;

use crate::fs::Fs;
use crate::serde_file::{self, Problem};

/// How often a file that can't be read is tried again: a virus scanner or a backup may hold it for a moment.
const READ_RETRIES: usize = 5;
const READ_RETRY_WAIT: Duration = Duration::from_millis(100);
/// How long after a save that failed the next one is.
const SAVE_RETRY_WAIT: Duration = Duration::from_secs(5);

/// What a program remembers between runs: a value in memory, in a TOML file that nobody else writes.
///
/// [`StateFile::open`] reads the file once. After that the value in memory counts, and each change of it is saved by
/// a thread of its own, so a slow disk never holds up the caller. While one save runs, any number of changes become
/// one more, with the newest value.
///
/// - A missing file is the default value. One that is broken is too, and is moved to `<file>.bad`.
/// - A file that is there but can't be read (locked, no rights) is tried again for half a second. After that the
///   program starts with the default value, and the file is left alone until the next start: what it holds isn't
///   known, and this run's defaults must not replace it. The same goes for a broken file that can't be moved.
/// - A save that fails is logged (each failure once) and made again after five seconds, with the next change, and by
///   [`StateFile::flush`].
///
/// Call `flush` before the program ends: a save that is still waiting is lost otherwise. A clone is the same file. The
/// thread ends with the last one, after a last save.
///
/// It doesn't keep a second process away from the file, which would forget this one's changes: that takes a lock, such
/// as the one of a daemon's instance.
///
/// ```
/// use beals_files::{RealFs, StateFile};
/// use serde::{Deserialize, Serialize};
/// use std::time::Duration;
///
/// // `#[serde(default)]` lets a file from an older version, without a newer field, still load.
/// #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
/// #[serde(default)]
/// struct State {
///     mode: Option<String>,
///     recent: Vec<String>,
/// }
///
/// # let dir = tempfile::tempdir().unwrap();
/// # let path = dir.path().join("state.toml");
/// const HEADER: &str = "# Written by myappd. Do not edit by hand.\n\n";
/// let (state, problem) = StateFile::<State>::open(RealFs::new("myapp"), path.clone(), HEADER);
/// if let Some(problem) = problem {
///     eprintln!("starting without the state file: {problem}");
/// }
/// state.update(|state| state.recent.insert(0, "game".to_owned()));
/// assert_eq!(state.read(|state| state.recent.len()), 1);
///
/// // At the end, or where a change must be on disk before the program goes on.
/// state.flush(Duration::from_secs(2)).unwrap();
/// # assert!(std::fs::read_to_string(&path).unwrap().contains("game"));
/// ```
pub struct StateFile<T>(Arc<Handle<T>>);

impl<T> Clone for StateFile<T> {
    fn clone(&self) -> Self {
        StateFile(Arc::clone(&self.0))
    }
}

/// Not the value: it's the program's to show.
impl<T> fmt::Debug for StateFile<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StateFile").finish_non_exhaustive()
    }
}

/// Tells the saving thread to end when the last [`StateFile`] is gone. The thread has only the [`Shared`].
struct Handle<T>(Arc<Shared<T>>);

impl<T> Drop for Handle<T> {
    fn drop(&mut self) {
        self.0.lock().is_closing = true;
        self.0.changed.notify_all();
    }
}

struct Shared<T> {
    inner: Mutex<Inner<T>>,
    /// Something in `inner` changed that the saving thread or a flush waits for.
    changed: Condvar,
}

struct Inner<T> {
    value: T,
    /// Whether there's a thread that saves it.
    is_saved: bool,
    /// How many changes there were, and how many of them the file has.
    changes: u64,
    in_file: u64,
    /// When the next save is, if there's something to save.
    due: Option<Instant>,
    /// How many saves were started, which of them failed last, and why.
    saves: u64,
    failed: u64,
    error: Option<(io::ErrorKind, String)>,
    is_closing: bool,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(
        &self,
        inner: MutexGuard<'a, Inner<T>>,
        limit: Duration,
    ) -> MutexGuard<'a, Inner<T>> {
        let waited = self.changed.wait_timeout(inner, limit);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }
}

impl<T> StateFile<T> {
    /// `value` without a file: every change stays in memory.
    #[must_use]
    pub fn in_memory(value: T) -> StateFile<T> {
        StateFile(Arc::new(Handle(Arc::new(Shared {
            inner: Mutex::new(Inner {
                value,
                is_saved: false,
                changes: 0,
                in_file: 0,
                due: None,
                saves: 0,
                failed: 0,
                error: None,
                is_closing: false,
            }),
            changed: Condvar::new(),
        }))))
    }

    /// Gives `look` the value. Other threads that want it wait meanwhile, and `look` must not use this `StateFile`.
    pub fn read<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        look(&self.0.0.lock().value)
    }

    /// Returns once every change made before is in the file, at the latest after `limit`. It blocks: in async code,
    /// call it on a thread that may. It tries at once, also when the last save failed. Without a file there's nothing
    /// to wait for.
    ///
    /// # Errors
    ///
    /// Why the save failed, or `TimedOut`. It's made again later, if the program still runs then.
    pub fn flush(&self, limit: Duration) -> io::Result<()> {
        let shared = &self.0.0;
        let start = Instant::now();
        let mut inner = shared.lock();
        let (wanted, earlier) = (inner.changes, inner.saves);
        if inner.in_file < wanted {
            inner.due = Some(start);
            shared.changed.notify_all();
        }
        while inner.in_file < wanted {
            // Not a save that was running already: it may not have had these changes.
            if inner.failed > earlier
                && let Some((kind, message)) = &inner.error
            {
                return Err(io::Error::new(*kind, message.clone()));
            }
            let Some(left) = limit.checked_sub(start.elapsed()) else {
                return Err(io::ErrorKind::TimedOut.into());
            };
            inner = shared.wait(inner, left);
        }
        Ok(())
    }
}

impl<T: Clone + PartialEq> StateFile<T> {
    /// Changes the value, and saves it soon if it's another one then. Nobody sees a value that `change` panicked on.
    /// `change` must not use this `StateFile`.
    pub fn update<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        self.update_within(Duration::ZERO, change)
    }

    /// As [`StateFile::update`], for what changes all the time: it's saved `wait` after the first such change, or
    /// sooner with another one.
    pub fn update_within<R>(&self, wait: Duration, change: impl FnOnce(&mut T) -> R) -> R {
        let shared = &self.0.0;
        let mut inner = shared.lock();
        let mut value = inner.value.clone();
        let result = change(&mut value);
        if value != inner.value {
            inner.value = value;
            if inner.is_saved {
                inner.changes += 1;
                let due = Instant::now() + wait;
                inner.due = Some(inner.due.map_or(due, |other| other.min(due)));
                shared.changed.notify_all();
            }
        }
        result
    }
}

impl<T> StateFile<T>
where
    T: Clone + Default + Serialize + DeserializeOwned + Send + 'static,
{
    /// Reads the file at `path`, and says what was wrong with it. `header` is comment lines that go above the value,
    /// as for [`serde_file::save`]. A missing folder is made with the first save.
    ///
    /// It never fails, and blocks for half a second if the file can't be read. With a
    /// [`Problem::Unreadable`], or an [`Invalid`](Problem::Invalid) file that couldn't be moved, changes stay in memory.
    #[must_use]
    pub fn open(
        fs: impl Fs,
        path: PathBuf,
        header: &'static str,
    ) -> (StateFile<T>, Option<Problem>) {
        let mut loaded = serde_file::load::<T>(&fs, &path);
        for _ in 0..READ_RETRIES {
            if !matches!(loaded.problem, Some(Problem::Unreadable(_))) {
                break;
            }
            fs.pause(READ_RETRY_WAIT);
            loaded = serde_file::load(&fs, &path);
        }
        let state = StateFile::in_memory(loaded.value);
        let is_unknown = matches!(
            loaded.problem,
            Some(Problem::Unreadable(_) | Problem::Invalid { moved: Err(_), .. })
        );
        if !is_unknown {
            state.0.0.lock().is_saved = true;
            let shared = Arc::clone(&state.0.0);
            let thread = std::thread::Builder::new().name("state-file".to_owned());
            let started = thread.spawn(move || keep_saved(&shared, &fs, &path, header));
            if let Err(e) = started {
                warn!(error = %e, "the state file can't be saved: no thread for it");
                state.0.0.lock().is_saved = false;
            }
        }
        (state, loaded.problem)
    }
}

/// The saving thread: saves the value whenever it's due, until the last [`StateFile`] is gone.
fn keep_saved<T: Clone + Serialize>(shared: &Shared<T>, fs: &impl Fs, path: &Path, header: &str) {
    let mut inner = shared.lock();
    loop {
        if inner.in_file == inner.changes {
            if inner.is_closing {
                return;
            }
            inner.due = None;
            let waited = shared.changed.wait(inner);
            inner = waited.unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        let due = inner.due.filter(|_| !inner.is_closing);
        let left = due.map_or(Duration::ZERO, |due| {
            due.saturating_duration_since(Instant::now())
        });
        if !left.is_zero() {
            inner = shared.wait(inner, left);
            continue;
        }
        inner.due = None;
        inner.saves += 1;
        let (save, changes, value) = (inner.saves, inner.changes, inner.value.clone());
        drop(inner);
        let saved = path
            .parent()
            .map_or(Ok(()), |folder| fs.create_dir(folder, false))
            .and_then(|()| serde_file::save(fs, path, &value, header));
        inner = shared.lock();
        match saved {
            Ok(()) => {
                inner.in_file = changes;
                inner.error = None;
            }
            Err(e) => {
                let error = (e.kind(), e.to_string());
                if inner.error.as_ref() != Some(&error) {
                    warn!(file = %path.display(), error = %e, "could not save the state file");
                }
                inner.error = Some(error);
                inner.failed = save;
                // Sooner if a change or a flush came meanwhile.
                let again = Instant::now() + SAVE_RETRY_WAIT;
                inner.due = Some(inner.due.map_or(again, |due| due.min(again)));
                if inner.is_closing {
                    return;
                }
            }
        }
        shared.changed.notify_all();
    }
}

#[cfg(all(test, feature = "memory"))]
mod tests {
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, Sender, channel};

    use serde::Deserialize;

    use super::*;
    use crate::fs::{Meta, Replaced};
    use crate::memory::MemoryFs;

    const HEADER: &str = "# Written by a test.\n\n";
    const LIMIT: Duration = Duration::from_secs(10);

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Data {
        count: u32,
        names: HashMap<String, u32>,
    }

    /// A [`MemoryFs`] that a test can look into, whose calls can fail and whose writes can wait for the test.
    #[derive(Clone, Default)]
    struct SharedFs(Arc<Mutex<State>>);

    #[derive(Default)]
    struct State {
        fs: MemoryFs,
        failing_reads: usize,
        failing_writes: usize,
        pauses: Vec<Duration>,
        /// What each write wrote.
        writes: Vec<String>,
        /// Says that a write has started, and waits to go on.
        gate: Option<(Sender<()>, Receiver<()>)>,
    }

    fn denied() -> io::Error {
        io::ErrorKind::PermissionDenied.into()
    }

    impl Fs for SharedFs {
        fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
            let mut state = self.0.lock().unwrap();
            if state.failing_reads > 0 {
                state.failing_reads -= 1;
                return Err(denied());
            }
            state.fs.read(path)
        }
        fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
            self.0.lock().unwrap().fs.list(dir)
        }
        fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
            self.0.lock().unwrap().fs.metadata(path)
        }
        fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
            self.0.lock().unwrap().fs.create_dir(dir, private)
        }
        fn replace(
            &self,
            path: &Path,
            expected: Option<&[u8]>,
            new: Option<&[u8]>,
            private: bool,
        ) -> io::Result<Replaced> {
            let gate = self.0.lock().unwrap().gate.take();
            if let Some((started, go_on)) = gate {
                started.send(()).unwrap();
                go_on.recv().unwrap();
            }
            let mut state = self.0.lock().unwrap();
            if state.failing_writes > 0 {
                state.failing_writes -= 1;
                return Err(denied());
            }
            let text = String::from_utf8_lossy(new.unwrap_or_default()).into_owned();
            state.writes.push(text);
            state.fs.replace(path, expected, new, private)
        }
        fn remove(&self, path: &Path) -> io::Result<()> {
            self.0.lock().unwrap().fs.remove(path)
        }
        fn pause(&self, d: Duration) {
            self.0.lock().unwrap().pauses.push(d);
        }
    }

    impl SharedFs {
        fn open(&self) -> (StateFile<Data>, Option<Problem>) {
            StateFile::open(self.clone(), path(), HEADER)
        }

        fn put(&self, text: &str) {
            let state = self.0.lock().unwrap();
            state
                .fs
                .create_dir(path().parent().unwrap(), false)
                .unwrap();
            let old = state.fs.read(&path()).unwrap();
            let new = Some(text.as_bytes());
            state
                .fs
                .replace(&path(), old.as_deref(), new, false)
                .unwrap();
        }

        fn text(&self, path: &Path) -> Option<String> {
            let bytes = self.0.lock().unwrap().fs.read(path).unwrap();
            bytes.map(|bytes| String::from_utf8(bytes).unwrap())
        }

        fn writes(&self) -> Vec<String> {
            self.0.lock().unwrap().writes.clone()
        }

        /// The next write says when it starts, and waits.
        fn hold_next_write(&self) -> (Receiver<()>, Sender<()>) {
            let ((started, has_started), (go_on, may_go_on)) = (channel(), channel());
            self.0.lock().unwrap().gate = Some((started, may_go_on));
            (has_started, go_on)
        }
    }

    fn path() -> PathBuf {
        PathBuf::from("/data/app/state.toml")
    }

    fn count(state: &StateFile<Data>) -> u32 {
        state.read(|data| data.count)
    }

    #[test]
    fn a_change_is_in_the_file_after_a_flush_and_the_next_start_has_it() {
        let fs = SharedFs::default();
        let (state, problem) = fs.open();
        assert!(problem.is_none());
        assert_eq!(count(&state), 0);
        assert_eq!(
            state.update(|data| std::mem::replace(&mut data.count, 3)),
            0
        );
        state.flush(LIMIT).unwrap();
        let text = fs.text(&path()).unwrap();
        assert!(
            text.starts_with(HEADER) && text.contains("count = 3"),
            "{text}"
        );
        assert_eq!(count(&fs.open().0), 3);
        // Nothing new: nothing is written.
        state.update(|data| data.count = 3);
        state.flush(LIMIT).unwrap();
        assert_eq!(fs.writes().len(), 1);
    }

    #[test]
    fn changes_during_a_save_become_one_save_with_the_newest() {
        let fs = SharedFs::default();
        let (state, _) = fs.open();
        let (has_started, go_on) = fs.hold_next_write();
        state.update(|data| data.count = 1);
        has_started.recv_timeout(LIMIT).unwrap();
        // The disk is slow: neither a change nor a look waits for it.
        for n in 2..=50 {
            state.update(|data| data.count = n);
        }
        assert_eq!(count(&state), 50);
        go_on.send(()).unwrap();
        state.flush(LIMIT).unwrap();
        let writes = fs.writes();
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert!(writes[1].contains("count = 50"));
    }

    #[test]
    fn a_broken_file_is_moved_aside_and_a_new_one_is_written() {
        let fs = SharedFs::default();
        fs.put("count = [[[");
        let (state, problem) = fs.open();
        assert!(matches!(
            problem,
            Some(Problem::Invalid { moved: Ok(()), .. })
        ));
        assert_eq!(count(&state), 0);
        state.update(|data| data.count = 2);
        state.flush(LIMIT).unwrap();
        assert!(fs.text(&path()).unwrap().contains("count = 2"));
        let aside = PathBuf::from("/data/app/state.toml.bad");
        assert_eq!(fs.text(&aside).unwrap(), "count = [[[");
    }

    #[test]
    fn a_broken_file_that_cant_be_moved_is_never_overwritten() {
        let fs = SharedFs::default();
        fs.put("count = [[[");
        fs.0.lock().unwrap().failing_writes = 1;
        let (state, problem) = fs.open();
        assert!(matches!(
            problem,
            Some(Problem::Invalid { moved: Err(_), .. })
        ));
        state.update(|data| data.count = 2);
        state.flush(LIMIT).unwrap();
        assert_eq!(fs.text(&path()).unwrap(), "count = [[[");
    }

    #[test]
    fn a_file_locked_for_a_moment_is_read_again() {
        let fs = SharedFs::default();
        fs.put("count = 7");
        fs.0.lock().unwrap().failing_reads = READ_RETRIES;
        let (state, problem) = fs.open();
        assert!(problem.is_none());
        assert_eq!(count(&state), 7);
        let pauses = fs.0.lock().unwrap().pauses.clone();
        assert_eq!(pauses, [READ_RETRY_WAIT; READ_RETRIES]);
    }

    #[test]
    fn a_file_that_cant_be_read_is_never_overwritten() {
        let fs = SharedFs::default();
        fs.put("count = 7");
        fs.0.lock().unwrap().failing_reads = READ_RETRIES + 1;
        let (state, problem) = fs.open();
        assert!(matches!(problem, Some(Problem::Unreadable(_))));
        state.update(|data| data.count = 1);
        assert_eq!(count(&state), 1);
        state.flush(LIMIT).unwrap();
        drop(state);
        assert_eq!(fs.text(&path()).unwrap(), "count = 7");
        assert_eq!(count(&fs.open().0), 7);
    }

    #[test]
    fn a_failed_save_is_reported_by_flush_and_made_again() {
        let fs = SharedFs::default();
        let (state, _) = fs.open();
        fs.0.lock().unwrap().failing_writes = 2;
        state.update(|data| data.count = 4);
        // Either the save that the change asked for or the one that the flush did fails.
        let error = state.flush(LIMIT).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        // Depending on which, there's one more failure.
        let _ = state.flush(LIMIT);
        state.flush(LIMIT).unwrap();
        assert!(fs.text(&path()).unwrap().contains("count = 4"));
    }

    #[test]
    fn a_flush_ends_at_its_limit() {
        let fs = SharedFs::default();
        let (state, _) = fs.open();
        let (has_started, go_on) = fs.hold_next_write();
        state.update(|data| data.count = 1);
        has_started.recv_timeout(LIMIT).unwrap();
        let error = state.flush(Duration::from_millis(20)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        go_on.send(()).unwrap();
        state.flush(LIMIT).unwrap();
        assert!(fs.text(&path()).unwrap().contains("count = 1"));
    }

    #[test]
    fn what_changes_all_the_time_waits_unless_something_else_is_saved() {
        let fs = SharedFs::default();
        let (state, _) = fs.open();
        for n in 1..=5 {
            state.update_within(Duration::from_secs(3600), |data| data.count = n);
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(fs.writes().is_empty());
        state.update(|data| data.names.insert("a".to_owned(), 1));
        // Not through a flush, which saves whatever waits.
        let start = Instant::now();
        while fs.writes().is_empty() && start.elapsed() < LIMIT {
            std::thread::sleep(Duration::from_millis(5));
        }
        let writes = fs.writes();
        assert_eq!(writes.len(), 1);
        assert!(writes[0].contains("count = 5") && writes[0].contains("a = 1"));
    }

    #[test]
    fn the_last_handle_saves_what_waits() {
        let fs = SharedFs::default();
        let (state, _) = fs.open();
        let other = state.clone();
        state.update_within(Duration::from_secs(3600), |data| data.count = 9);
        drop(state);
        drop(other);
        let start = Instant::now();
        while fs.writes().is_empty() && start.elapsed() < LIMIT {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(fs.text(&path()).unwrap().contains("count = 9"));
    }

    #[test]
    fn a_change_that_panics_changes_nothing() {
        let state = StateFile::in_memory(Data::default());
        let clone = state.clone();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            clone.update(|data| {
                data.count = 5;
                panic!("a test panic");
            });
        }));
        assert!(panicked.is_err());
        assert_eq!(count(&state), 0);
        state.update(|data| data.count = 6);
        state.flush(Duration::ZERO).unwrap();
        assert_eq!(count(&state), 6);
    }
}
