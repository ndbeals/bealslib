//! Watching files without running the loop yourself: [`watch_files`] calls back from a thread of its
//! own, and [`file_changes`] is the same watch for async code on any engine.
//!
//! [`Watching`] says when something may have changed and [`Quiet`] when to look. `Follow` puts them
//! together with the rescan and compares the files. It is told the time, and the thread around it
//! only waits. The `watch` feature.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use tokio::sync::mpsc::{Receiver, channel};
use tokio::time::Instant;

use crate::fs::is_temp_name;
use crate::watch::{Hints, Places, Quiet, RESCAN_EVERY, Timing, Watching};

/// Watches `places` on a thread of its own and calls `on_change` there: once per burst of changes,
/// when the files have been quiet for [`Timing::quiet`], and only if one of them really changed. That
/// is a new size or modified time, or a file that appeared or went. A write that changes neither
/// isn't seen, such as one of the same length within the file system's time step.
///
/// It needs no async code and no runtime. A folder may be missing, or go and come back. The files are
/// also compared every [`RESCAN_EVERY`], which is how changes are found if the system's watcher can't
/// start.
///
/// What the files are compared with first is read before this returns, so a change made right after
/// is reported. If `on_change` panics, the watch ends.
///
/// Dropping the [`FileWatch`] stops it.
///
/// # Errors
///
/// The thread couldn't be started.
pub fn watch_files(
    places: Places,
    timing: Timing,
    on_change: impl FnMut() + Send + 'static,
) -> io::Result<FileWatch> {
    start(Follow::new(places, timing, Instant::now()), on_change)
}

/// A running [`watch_files`]. Dropping it ends the thread and waits for that, so nothing is called
/// after the drop returns. It can wait for a call that is running, so don't drop it while you hold
/// something `on_change` waits for. Dropped inside `on_change`, it doesn't wait: that call is the last.
#[derive(Debug)]
#[must_use = "dropping it stops the watch"]
pub struct FileWatch {
    stop: Arc<AtomicBool>,
    hints: Arc<Hints>,
    thread: Option<JoinHandle<()>>,
}

impl FileWatch {
    /// Tells the thread to end, without waiting for it.
    fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.hints.hint();
    }
}

impl Drop for FileWatch {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// [`watch_files`] for async code, on any engine: the future only waits to be woken by the watch's
/// thread, and needs no runtime.
///
/// # Errors
///
/// The thread couldn't be started.
pub fn file_changes(places: Places, timing: Timing) -> io::Result<FileChanges> {
    let (changed, changes) = kept();
    let watch = watch_files(places, timing, changed)?;
    Ok(FileChanges { changes, watch })
}

/// What to call on a change, and where the change is kept until someone asks. There is room for one:
/// a full channel already says there is something to look at.
fn kept() -> (impl FnMut() + Send + 'static, Receiver<()>) {
    let (changed, changes) = channel(1);
    let keep = move || {
        let _ = changed.try_send(());
    };
    (keep, changes)
}

/// The changes [`file_changes`] finds. Dropping it stops the watch, which can block for a moment
/// while the thread ends.
#[derive(Debug)]
#[must_use = "dropping it stops the watch"]
pub struct FileChanges {
    changes: Receiver<()>,
    #[cfg_attr(not(test), allow(dead_code, reason = "held for its drop"))]
    watch: FileWatch,
}

impl FileChanges {
    /// Waits until a listed file has changed. Changes made while nobody waits count as one, and the
    /// next call returns at once. `None` means the watch has ended and no more will come.
    ///
    /// Cancel-safe: dropping the future, as `select!` does, loses no change.
    pub async fn changed(&mut self) -> Option<()> {
        self.changes.recv().await
    }
}

fn start(
    mut follow: Follow,
    mut on_change: impl FnMut() + Send + 'static,
) -> io::Result<FileWatch> {
    let hints = follow.watching.hints();
    let stop = Arc::new(AtomicBool::new(false));
    let thread = thread::Builder::new().name("file-watch".into()).spawn({
        let (hints, stop) = (Arc::clone(&hints), Arc::clone(&stop));
        move || {
            let mut hinted = false;
            while !stop.load(Ordering::SeqCst) {
                if follow.step(hinted, Instant::now()) && !stop.load(Ordering::SeqCst) {
                    on_change();
                }
                hinted = hints.wait_until(follow.due_at());
            }
        }
    })?;
    Ok(FileWatch {
        stop,
        hints,
        thread: Some(thread),
    })
}

/// What the watch does, and when. It never waits or reads the clock.
struct Follow {
    places: Places,
    watching: Watching,
    quiet: Quiet,
    /// The files as they were when a change was last reported.
    seen: Stamps,
    rescan_every: Duration,
    rescan_at: Instant,
    /// Whether the first watches have been made.
    started: bool,
}

impl Follow {
    fn new(places: Places, timing: Timing, now: Instant) -> Follow {
        Follow {
            seen: stamps(&places, &Stamps::new()),
            watching: Watching::new(places.clone()),
            places,
            quiet: Quiet::new(timing),
            rescan_every: RESCAN_EVERY,
            rescan_at: now + RESCAN_EVERY,
            started: false,
        }
    }

    /// Does what is due at `now`. `hinted`: an event arrived. Says whether to report a change.
    fn step(&mut self, hinted: bool, now: Instant) -> bool {
        let rescan = self.rescan_at <= now;
        if rescan {
            self.rescan_at = now + self.rescan_every;
        }
        if hinted {
            self.quiet.note(now);
        }
        let look = self.quiet.take_if_due(now);
        let reset = self.watching.hints().take_reset();
        let reset_due = self.watching.reset_due_at().is_some_and(|due| due <= now);
        if !(hinted || look || rescan || reset || reset_due || !self.started) {
            return false;
        }
        self.started = true;
        // Before a look too: a folder can have appeared while the last watches were being made.
        self.watching.refresh(rescan, reset, now);
        // Compared after the watches are in place, so what changed before them is seen here.
        let files = stamps(&self.places, &self.seen);
        if files == self.seen {
            return false;
        }
        if look {
            self.seen = files;
        } else if self.quiet.due_at().is_none() {
            // No event told of this one. It may still be being written.
            self.quiet.note(now);
        }
        look
    }

    /// When `step` has something to do if no event arrives.
    fn due_at(&self) -> Instant {
        [self.quiet.due_at(), self.watching.reset_due_at()]
            .into_iter()
            .flatten()
            .fold(self.rescan_at, Instant::min)
    }
}

/// The size and modified time of each file that exists.
type Stamps = BTreeMap<PathBuf, (u64, Option<SystemTime>)>;

/// The files in `places` now. One that can't be read for another reason than being gone keeps what
/// `before` says: a file that is locked for a moment hasn't changed.
fn stamps(places: &Places, before: &Stamps) -> Stamps {
    let gone = |e: &io::Error| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
    let mut found = Stamps::new();
    let mut add = |path: &Path| {
        let stamp = match std::fs::metadata(path) {
            Ok(meta) if meta.is_dir() => None,
            Ok(meta) => Some((meta.len(), meta.modified().ok())),
            Err(e) if gone(&e) => None,
            Err(_) => before.get(path).copied(),
        };
        if let Some(stamp) = stamp {
            found.insert(path.to_path_buf(), stamp);
        }
    };
    for file in &places.files {
        add(file);
    }
    for folder in &places.folders {
        match std::fs::read_dir(folder) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    if !name
                        .to_str()
                        .is_some_and(|name| is_temp_name(name, places.app))
                    {
                        add(&entry.path());
                    }
                }
            }
            Err(e) if gone(&e) => {}
            Err(_) => {
                let inside = before.keys().filter(|path| path.parent() == Some(folder));
                inside.for_each(|path| add(path));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::future::Future;
    use std::sync::Mutex;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use tempfile::TempDir;

    /// CI runners, macOS above all, are slow.
    const WAIT: Duration = Duration::from_secs(30);
    /// How long nothing must be reported to count as nothing: many times `FAST`.
    const NOTHING: Duration = Duration::from_millis(600);
    const FAST: Timing = Timing {
        quiet: Duration::from_millis(50),
        longest: None,
    };

    /// A `cfg` folder with `settings.toml` holding "a", and the `profiles` folder, not made yet.
    fn setup() -> (TempDir, PathBuf, Places) {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("cfg");
        fs::create_dir(&config).unwrap();
        let settings = config.join("settings.toml");
        fs::write(&settings, "a").unwrap();
        let places = Places {
            app: "test",
            files: vec![settings.clone()],
            folders: vec![config.join("profiles")],
        };
        (tmp, settings, places)
    }

    /// Watches, sending what `file` holds each time a change is reported.
    fn watch(follow: Follow, file: &Path) -> (FileWatch, mpsc::Receiver<Option<String>>) {
        let (tx, rx) = mpsc::channel();
        let file = file.to_path_buf();
        let watch = start(follow, move || {
            let _ = tx.send(fs::read_to_string(&file).ok());
        });
        (watch.unwrap(), rx)
    }

    fn follow(places: &Places) -> Follow {
        Follow::new(places.clone(), FAST, Instant::now())
    }

    #[track_caller]
    fn nothing(rx: &mpsc::Receiver<Option<String>>) {
        assert_eq!(rx.recv_timeout(NOTHING), Err(RecvTimeoutError::Timeout));
    }

    /// Waits for `want`: a slow disk can split one burst in two.
    #[track_caller]
    fn reported(rx: &mpsc::Receiver<Option<String>>, want: Option<&str>) {
        while rx
            .recv_timeout(WAIT)
            .expect("a change is reported")
            .as_deref()
            != want
        {}
    }

    #[test]
    fn a_change_right_after_the_start_is_reported_once() {
        let (_tmp, settings, places) = setup();
        let (tx, rx) = mpsc::channel();
        let _watch = watch_files(places, Timing::default(), move || tx.send(()).unwrap()).unwrap();
        fs::write(&settings, "ab").unwrap();
        fs::write(&settings, "abc").unwrap();
        rx.recv_timeout(WAIT).unwrap();
        assert_eq!(rx.recv_timeout(NOTHING), Err(RecvTimeoutError::Timeout));
    }

    #[test]
    fn events_that_change_no_listed_file_are_not_reported() {
        let (_tmp, settings, places) = setup();
        let config = settings.parent().unwrap().to_path_buf();
        let profiles = config.join("profiles");
        fs::create_dir(&profiles).unwrap();
        let mut follow = follow(&places);
        // Rescans over and over, too.
        follow.rescan_every = Duration::from_millis(50);
        follow.rescan_at = Instant::now();
        let (_watch, rx) = watch(follow, &settings);
        fs::write(config.join("other.txt"), "x").unwrap();
        fs::write(profiles.join(".p.toml.12-3.test-tmp"), "x").unwrap();
        fs::create_dir(profiles.join("folder")).unwrap();
        nothing(&rx);
        // Control: it was watching.
        fs::write(&settings, "ab").unwrap();
        reported(&rx, Some("ab"));
    }

    #[test]
    fn appearing_going_and_a_rename_over_the_file_are_changes() {
        let (_tmp, settings, places) = setup();
        let (_watch, rx) = watch(follow(&places), &settings);
        let temp = settings.with_extension("tmp");
        fs::write(&temp, "renamed").unwrap();
        fs::rename(&temp, &settings).unwrap();
        reported(&rx, Some("renamed"));
        fs::remove_file(&settings).unwrap();
        reported(&rx, None);
        fs::write(&settings, "back").unwrap();
        reported(&rx, Some("back"));
    }

    #[test]
    fn a_folder_can_be_missing_and_be_deleted_and_made_again() {
        let (_tmp, settings, places) = setup();
        let profile = places.folders[0].join("p.toml");
        fs::remove_dir_all(settings.parent().unwrap()).unwrap();
        let (_watch, rx) = watch(follow(&places), &profile);
        for text in ["one", "second"] {
            fs::create_dir_all(profile.parent().unwrap()).unwrap();
            fs::write(&profile, text).unwrap();
            reported(&rx, Some(text));
            fs::remove_dir_all(settings.parent().unwrap()).unwrap();
            reported(&rx, None);
        }
    }

    #[test]
    fn the_rescan_finds_changes_without_the_system_watcher() {
        let (_tmp, settings, places) = setup();
        let mut follow = follow(&places);
        follow.watching.broken = true;
        follow.rescan_every = Duration::from_millis(50);
        follow.rescan_at = Instant::now();
        let (_watch, rx) = watch(follow, &settings);
        fs::write(&settings, "ab").unwrap();
        reported(&rx, Some("ab"));
        nothing(&rx);
    }

    #[test]
    fn the_rescan_is_every_30_s_and_waits_for_quiet() {
        let (_tmp, settings, places) = setup();
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut follow = Follow::new(places, Timing::default(), start);
        follow.watching.broken = true;
        assert!(!follow.step(false, start));
        assert_eq!(follow.due_at(), after(30_000));
        assert!(!follow.step(false, after(30_000)));
        assert_eq!(follow.due_at(), after(60_000));

        fs::write(&settings, "ab").unwrap();
        assert!(!follow.step(false, after(59_999)));
        assert!(!follow.step(false, after(60_000)));
        assert_eq!(follow.due_at(), after(60_300));
        assert!(follow.step(false, after(60_300)));
        // Reported once.
        assert!(!follow.step(false, after(90_000)));
        assert_eq!(follow.due_at(), after(120_000));
    }

    #[test]
    fn a_steady_stream_is_looked_at_after_the_longest_wait_if_there_is_one() {
        for (longest, reports) in [(Some(Duration::from_millis(400)), true), (None, false)] {
            let (_tmp, settings, places) = setup();
            let start = Instant::now();
            let quiet = Duration::from_millis(100);
            let mut follow = Follow::new(places, Timing { quiet, longest }, start);
            follow.watching.broken = true;
            fs::write(&settings, "ab").unwrap();
            let reported = (0..=20).any(|n| follow.step(true, start + quiet / 2 * n));
            assert_eq!(reported, reports, "{longest:?}");
        }
    }

    #[test]
    fn a_reset_asked_for_too_soon_is_made_when_its_time_comes() {
        let (_tmp, _settings, places) = setup();
        let start = Instant::now();
        let mut follow = Follow::new(places, FAST, start);
        follow.watching.broken = true;
        follow.watching.hints().reset();
        follow.step(false, start);
        follow.watching.hints().reset();
        follow.step(false, start + Duration::from_secs(1));
        let due = start + Duration::from_secs(10);
        assert_eq!(follow.due_at(), due);
        follow.step(false, due);
        assert_eq!(follow.watching.reset_due_at(), None);
    }

    #[test]
    fn dropping_it_ends_a_wait_at_once() {
        let (_tmp, settings, places) = setup();
        let long = Timing {
            quiet: Duration::MAX,
            longest: None,
        };
        let (tx, rx) = mpsc::channel();
        let watch = watch_files(places, long, move || tx.send(()).unwrap()).unwrap();
        fs::write(&settings, "ab").unwrap();
        let start = std::time::Instant::now();
        drop(watch);
        assert!(start.elapsed() < Duration::from_secs(10));
        // The thread is gone, and the callback with it.
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn dropping_it_waits_for_a_call_that_is_running() {
        let (_tmp, settings, places) = setup();
        let (tx, rx) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        let done = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&done);
        let watch = watch_files(places, FAST, move || {
            tx.send(()).unwrap();
            let _ = wait.recv();
            ended.store(true, Ordering::SeqCst);
        })
        .unwrap();
        fs::write(&settings, "ab").unwrap();
        rx.recv_timeout(WAIT).unwrap();
        let dropping = thread::spawn(move || drop(watch));
        go.send(()).unwrap();
        dropping.join().unwrap();
        assert!(done.load(Ordering::SeqCst));
    }

    #[test]
    fn it_can_be_dropped_inside_the_callback() {
        let (_tmp, settings, places) = setup();
        let slot = Arc::new(Mutex::new(None::<FileWatch>));
        let (tx, rx) = mpsc::channel();
        let own = Arc::clone(&slot);
        let mut held = slot.lock().unwrap();
        *held = Some(
            watch_files(places, FAST, move || {
                drop(own.lock().unwrap().take());
                tx.send(()).unwrap();
            })
            .unwrap(),
        );
        drop(held);
        fs::write(&settings, "ab").unwrap();
        rx.recv_timeout(WAIT).unwrap();
        // That was the last call: the thread ends and takes the callback with it.
        assert_eq!(rx.recv_timeout(WAIT), Err(RecvTimeoutError::Disconnected));
    }

    /// Everything the async layer promises, with nothing from any engine.
    async fn any_engine() {
        let (_tmp, settings, places) = setup();
        let mut changes = file_changes(places, FAST).unwrap();
        fs::write(&settings, "ab").unwrap();
        assert_eq!(changes.changed().await, Some(()));

        // Dropped while it waits, and the change still arrives.
        {
            let mut waiting = std::pin::pin!(changes.changed());
            let first = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(waiting.as_mut().poll(cx).is_pending())
            });
            assert!(first.await);
        }
        fs::write(&settings, "abc").unwrap();
        assert_eq!(changes.changed().await, Some(()));

        changes.watch.stop();
        // A slow disk can have split the last burst in two.
        while changes.changed().await.is_some() {}
        assert_eq!(changes.changed().await, None);
    }

    #[tokio::test]
    async fn file_changes_on_tokio() {
        any_engine().await;
    }

    #[test]
    fn file_changes_with_no_runtime() {
        futures_lite::future::block_on(any_engine());
    }

    /// Several changes with nobody waiting are one, and it isn't lost when the watch ends.
    #[test]
    fn changes_nobody_waited_for_are_kept_as_one() {
        let (_tmp, _settings, places) = setup();
        let (mut changed, changes) = kept();
        let watch = watch_files(places, FAST, || {}).unwrap();
        let mut changes = FileChanges { changes, watch };
        assert_eq!(poll_now(changes.changed()), None);
        for _ in 0..3 {
            changed();
        }
        // A future dropped before it was asked takes nothing with it.
        drop(changes.changed());
        assert_eq!(poll_now(changes.changed()), Some(Some(())));
        assert_eq!(poll_now(changes.changed()), None);
        changed();
        drop(changed);
        assert_eq!(poll_now(changes.changed()), Some(Some(())));
        assert_eq!(poll_now(changes.changed()), Some(None));
    }

    fn poll_now<F: Future>(future: F) -> Option<F::Output> {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match std::pin::pin!(future).poll(&mut cx) {
            std::task::Poll::Ready(value) => Some(value),
            std::task::Poll::Pending => None,
        }
    }

    #[test]
    fn the_future_is_send() {
        fn send<T: Send>(value: T) -> T {
            value
        }
        let (_tmp, _settings, places) = setup();
        let mut changes = send(file_changes(places, FAST).unwrap());
        drop(send(changes.changed()));
    }
}
