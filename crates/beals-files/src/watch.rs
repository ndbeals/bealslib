//! Following the config files on disk: which changes to look at, and when to look.
//!
//! What the file system says is only a hint that something changed somewhere. The store looks at
//! the files themselves and compares their contents, so a missed, doubled or unrelated event
//! never changes what the config holds. This module decides two things:
//!
//! - **When** to look: [`Quiet`] waits until the events stop, so one `git checkout` or an editor's
//!   save by renaming is a single look. The store also looks every [`RESCAN_EVERY`], whatever the
//!   watcher said.
//! - **Where** to listen: [`Watching`] keeps watches on the folders of the config files, the folders
//!   whose files all matter and the folders the files are linked to, and puts them back when a
//!   folder appears, goes or comes back. Nothing is ever watched below a `.git` folder. The
//!   watches are not recursive, because that can't leave `.git` out.
//!
//! If the watcher can't be started the store still works, a little slower to notice hand edits:
//! the failure is logged once and every [`RESCAN_EVERY`] it's tried again. When the watcher
//! reports an error or lost events, every watch is made again, but not more than once in 10 s: a
//! reset asked for sooner waits its turn (see `ResetGate`). The `watch` feature.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use notify::event::{EventKind, ModifyKind};
use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::Notify;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::fs::is_temp_name;

/// How long the files must be quiet after an event before they're looked at.
pub const QUIET: Duration = Duration::from_millis(300);
/// The longest a steady stream of events can put a look off.
pub const LONGEST: Duration = Duration::from_secs(2);
/// How often the files are looked at whatever the watcher said, in case it missed something.
pub const RESCAN_EVERY: Duration = Duration::from_secs(30);
/// The shortest time between two sets of watches made from scratch because of an error. One that
/// is asked for sooner waits until this has passed.
const RESET_GAP: Duration = Duration::from_secs(10);

// ---- When to look ----

/// How long to wait for the events to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// How long the files must be quiet after an event before they're looked at.
    pub quiet: Duration,
    /// The longest a steady stream of events can put a look off. `None`: for as long as it lasts.
    pub longest: Option<Duration>,
}

/// [`QUIET`] and [`LONGEST`].
impl Default for Timing {
    fn default() -> Self {
        Timing {
            quiet: QUIET,
            longest: Some(LONGEST),
        }
    }
}

/// Waits for the events to stop: a look is due [`Timing::quiet`] after the last event, but never more
/// than [`Timing::longest`] after the first one that hasn't been looked at. The default is [`QUIET`]
/// and [`LONGEST`].
#[derive(Debug, Default)]
pub struct Quiet {
    timing: Timing,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Quiet {
    #[must_use]
    pub fn new(timing: Timing) -> Quiet {
        Quiet {
            timing,
            ..Quiet::default()
        }
    }

    /// An event arrived at `now`.
    pub fn note(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// When the look is due, if an event is waiting for one.
    #[must_use]
    pub fn due_at(&self) -> Option<Instant> {
        let (first, last) = (self.first?, self.last?);
        // A wait too long for the clock never ends.
        let quiet = last.checked_add(self.timing.quiet);
        let longest = self.timing.longest.and_then(|wait| first.checked_add(wait));
        quiet.into_iter().chain(longest).min()
    }

    /// Whether the look is due at `now`. If it is, the events are used up: the next event starts a
    /// new wait.
    pub fn take_if_due(&mut self, now: Instant) -> bool {
        let due = self.due_at().is_some_and(|due| due <= now);
        if due {
            *self = Quiet::new(self.timing);
        }
        due
    }
}

/// What the watcher tells the store: something may have changed, and perhaps that the watches
/// themselves can't be trusted.
#[derive(Debug, Default)]
pub struct Hints {
    wake: Notify,
    reset: AtomicBool,
    /// The same as `wake`, for a thread that waits without async (see [`Hints::wait_until`]).
    woken: Mutex<bool>,
    waiting: Condvar,
}

impl Hints {
    pub(crate) fn hint(&self) {
        self.wake.notify_one();
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.waiting.notify_all();
    }

    /// Events were lost, or a watched folder is gone or failed: look, and watch again.
    pub(crate) fn reset(&self) {
        self.reset.store(true, Ordering::Relaxed);
        self.hint();
    }

    /// Blocks this thread until a hint has arrived since the last call, or until `until`. Says
    /// whether one had.
    pub(crate) fn wait_until(&self, until: Instant) -> bool {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let left = until.saturating_duration_since(Instant::now());
        let (mut woken, _) = self
            .waiting
            .wait_timeout_while(woken, left, |woken| !*woken)
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *woken)
    }

    /// Resolves once an event has arrived since the last time.
    pub async fn arrived(&self) {
        self.wake.notified().await;
    }

    /// Whether the watches should be made again, and forgets the question.
    pub fn take_reset(&self) -> bool {
        self.reset.swap(false, Ordering::Relaxed)
    }
}

/// When every watch may be made again from scratch because of an error: not twice within
/// [`RESET_GAP`], so a watcher that keeps failing can't keep the store busy. A reset asked for too
/// soon isn't lost. It waits, and [`ResetGate::due_at`] says until when.
#[derive(Debug, Default)]
struct ResetGate {
    last: Option<Instant>,
    waiting: bool,
}

impl ResetGate {
    /// Whether to make every watch again at `now`. The periodic one always does. One that was
    /// `asked` for (events were lost, or a folder went) does unless the last was less than
    /// [`RESET_GAP`] ago, and then it's kept for when that has passed.
    fn decide(&mut self, periodic: bool, asked: bool, now: Instant) -> bool {
        let wanted = asked || self.waiting;
        let allowed = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= RESET_GAP);
        let reset = periodic || (wanted && allowed);
        self.waiting = wanted && !reset;
        if reset {
            self.last = Some(now);
        }
        reset
    }

    /// When a reset that had to wait can be made.
    fn due_at(&self) -> Option<Instant> {
        self.last
            .filter(|_| self.waiting)
            .map(|last| last + RESET_GAP)
    }
}

// ---- Where to listen ----

/// The files the app reads.
#[derive(Clone, Debug)]
pub struct Places {
    /// The app's name, as given to [`RealFs::new`](crate::RealFs::new): another app's leftover
    /// temporary files aren't heard.
    pub app: &'static str,
    /// Files that matter by name, such as `settings.toml`. Their folders are watched, and if one
    /// is a link, so is the folder of the file it points to.
    pub files: Vec<PathBuf>,
    /// Folders whose files all matter, such as `profiles` (except leftover temporary files). Links
    /// among them are followed too.
    pub folders: Vec<PathBuf>,
}

/// What an event is worth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interest {
    Ignore,
    /// Look at the files, once things are quiet.
    Hint,
    /// Look, and make the watches again.
    Reset,
}

/// Which events are about the config files. Names are compared ignoring case, as Windows does.
#[derive(Debug, Clone, Default)]
struct Filter {
    /// The app's name, for telling its temporary files from another app's.
    app: String,
    /// Files that matter by name: the named files and what a link points to.
    files: BTreeSet<String>,
    /// Folders whose files all matter.
    children_of: BTreeSet<String>,
    /// Every folder the files are in, and everything above them, to notice one appearing or going.
    chain: BTreeSet<String>,
    /// The folders with a watch, to notice one that's gone.
    watched: BTreeSet<String>,
}

impl Filter {
    fn interest(&self, event: &notify::Event) -> Interest {
        if event.need_rescan() {
            return Interest::Reset;
        }
        let gone = matches!(
            event.kind,
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        );
        let mut found = Interest::Ignore;
        for path in &event.paths {
            if in_git(path) {
                continue;
            }
            let key = path_key(path);
            if gone && self.watched.contains(&key) {
                return Interest::Reset;
            }
            let in_folder = path
                .parent()
                .is_some_and(|parent| self.children_of.contains(&path_key(parent)))
                && !path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| is_temp_name(name, &self.app));
            if in_folder || self.files.contains(&key) || self.chain.contains(&key) {
                found = Interest::Hint;
            }
        }
        found
    }
}

/// What to watch, worked out from what's on disk.
#[derive(Debug)]
struct Plan {
    /// The folders to watch, not what's below them.
    watch: BTreeSet<PathBuf>,
    filter: Filter,
}

/// Works out what to watch. `links` are the files that the files are links to; `is_dir` says what
/// exists. A folder that doesn't exist yet is replaced by the nearest one above it that does, so
/// that its creation is noticed.
fn plan(places: &Places, links: &[PathBuf], is_dir: impl Fn(&Path) -> bool) -> Plan {
    let mut files = places.files.clone();
    files.extend(links.iter().cloned());
    let mut folders = places.folders.clone();
    folders.extend(
        files
            .iter()
            .filter_map(|file| file.parent().map(Path::to_path_buf)),
    );

    let mut filter = Filter {
        app: places.app.to_owned(),
        files: files.iter().map(|file| path_key(file)).collect(),
        children_of: places.folders.iter().map(|dir| path_key(dir)).collect(),
        ..Filter::default()
    };
    let mut watch = BTreeSet::new();
    for folder in &folders {
        filter.chain.extend(folder.ancestors().map(path_key));
        let anchor = folder.ancestors().find(|dir| is_dir(dir));
        if let Some(anchor) = anchor.filter(|dir| !in_git(dir)) {
            watch.insert(anchor.to_path_buf());
        }
    }
    filter.watched = watch.iter().map(|dir| path_key(dir)).collect();
    Plan { watch, filter }
}

/// The path as a key to compare: the parts in lower case, however they were separated.
fn path_key(path: &Path) -> String {
    let mut key = String::new();
    for part in path.components() {
        if !matches!(part, Component::RootDir | Component::CurDir) {
            key.push('/');
            key.push_str(&part.as_os_str().to_string_lossy().to_lowercase());
        }
    }
    key
}

/// Whether the path is inside a `.git` folder (or is one).
fn in_git(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
}

/// Where `path` points, if it's a link: the file at the end of it, or where it's meant to be when
/// that isn't there (yet).
fn link_target(path: &Path) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_symlink() {
        return None;
    }
    if let Ok(real) = std::fs::canonicalize(path) {
        Some(plain(real))
    } else {
        let to = std::fs::read_link(path).ok()?;
        Some(if to.is_absolute() {
            to
        } else {
            path.parent()?.join(to)
        })
    }
}

/// `\\?\C:\x` as `C:\x`, which is how the watcher reports paths. // path-ok
fn plain(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(rest) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        // `\\?\UNC\server\share` stays as it is.
        if rest.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(rest);
        }
    }
    path
}

/// The files that the config files are links to (dotfile managers do this).
fn link_targets(places: &Places) -> Vec<PathBuf> {
    let mut candidates = places.files.clone();
    for folder in &places.folders {
        if let Ok(entries) = std::fs::read_dir(folder) {
            candidates.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
    candidates
        .iter()
        .filter_map(|path| link_target(path))
        .collect()
}

/// `path` with the links in the part that exists resolved; what doesn't exist yet stays as it is.
fn resolved(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut head = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(head) {
            let mut out = plain(real);
            out.extend(missing.iter().rev());
            return out;
        }
        match (head.parent(), head.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                head = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// `places` with the links in the folders resolved. A file that is itself a link stays a link
/// (see [`link_targets`]), so only its folder is resolved.
fn resolve(places: &Places) -> Places {
    let file = |path: &PathBuf| match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolved(parent).join(name),
        _ => path.clone(),
    };
    Places {
        app: places.app,
        files: places.files.iter().map(file).collect(),
        folders: places.folders.iter().map(|dir| resolved(dir)).collect(),
    }
}

/// The file watcher, and the watches it has.
pub struct Watching {
    places: Places,
    hints: Arc<Hints>,
    filter: Arc<Mutex<Filter>>,
    watcher: Option<RecommendedWatcher>,
    /// The folders that have a watch.
    watched: BTreeSet<PathBuf>,
    resets: ResetGate,
    /// What has been logged and not got better since, so each problem is logged once.
    complained: BTreeSet<String>,
    /// Test fault: the OS watcher never starts.
    #[cfg(test)]
    pub(crate) broken: bool,
}

impl Watching {
    /// Nothing is watched until [`Watching::refresh`].
    #[must_use]
    pub fn new(places: Places) -> Watching {
        Watching {
            places,
            hints: Arc::new(Hints::default()),
            filter: Arc::new(Mutex::new(Filter::default())),
            watcher: None,
            watched: BTreeSet::new(),
            resets: ResetGate::default(),
            complained: BTreeSet::new(),
            #[cfg(test)]
            broken: false,
        }
    }

    #[must_use]
    pub fn hints(&self) -> Arc<Hints> {
        Arc::clone(&self.hints)
    }

    /// When a reset that was asked for too soon after the last can be made (see
    /// [`Watching::refresh`]), so the store looks again then.
    #[must_use]
    pub fn reset_due_at(&self) -> Option<Instant> {
        self.resets.due_at()
    }

    /// Puts the watches where they should be now: it picks up folders that have appeared and
    /// drops the ones that have gone. With `periodic`, or when `reset` is asked for (events were
    /// lost, or a folder went) and the last one wasn't within the last 10 s, every watch is made
    /// again from scratch, since a folder that was deleted and made again isn't watched any more.
    /// A reset asked for too soon is kept and made once that time has passed
    /// ([`Watching::reset_due_at`]). Blocks: it reads folders.
    ///
    /// The app must call this after each hint (and after a reset): a folder that has just
    /// appeared only gets its own watch here.
    pub fn refresh(&mut self, periodic: bool, reset: bool, now: Instant) {
        let from_scratch = self.resets.decide(periodic, reset, now);
        // The watcher reports paths with their links resolved (macOS above all), so that's how
        // the filter must know them.
        let places = resolve(&self.places);
        let plan = plan(&places, &link_targets(&places), std::path::Path::is_dir);
        *self.filter.lock().unwrap_or_else(PoisonError::into_inner) = plan.filter;
        if self.watcher.is_none() {
            self.watcher = self.start_watcher();
        }
        let Some(watcher) = self.watcher.as_mut() else {
            return;
        };
        for gone in self
            .watched
            .difference(&plan.watch)
            .cloned()
            .collect::<Vec<_>>()
        {
            let _ = watcher.unwatch(&gone);
            self.watched.remove(&gone);
        }
        for dir in plan.watch {
            if self.watched.contains(&dir) && !from_scratch {
                continue;
            }
            if self.watched.remove(&dir) {
                let _ = watcher.unwatch(&dir);
            }
            let problem = format!("watch {}", dir.display());
            match watcher.watch(&dir, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    if self.complained.remove(&problem) {
                        info!(folder = %dir.display(), "watching the folder again");
                    }
                    self.watched.insert(dir);
                }
                Err(e) => {
                    if self.complained.insert(problem) {
                        warn!(
                            folder = %dir.display(),
                            error = %e,
                            "can't watch the folder for changes; its files are still looked at \
                             every {RESCAN_EVERY:?}"
                        );
                    }
                }
            }
        }
    }

    fn start_watcher(&mut self) -> Option<RecommendedWatcher> {
        #[cfg(test)]
        if self.broken {
            return None;
        }
        let filter = Arc::clone(&self.filter);
        let hints = Arc::clone(&self.hints);
        let handler = move |result: notify::Result<notify::Event>| match result {
            Ok(event) => {
                let interest = filter
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .interest(&event);
                match interest {
                    Interest::Ignore => {}
                    Interest::Hint => hints.hint(),
                    Interest::Reset => hints.reset(),
                }
            }
            Err(e) => {
                debug!(error = %e, "the file watcher reported an error");
                hints.reset();
            }
        };
        // Access events are left out: the store reads the files itself, and each read would
        // otherwise make an event that makes another look.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        match RecommendedWatcher::new(handler, config) {
            Ok(watcher) => {
                self.complained.remove("start");
                Some(watcher)
            }
            Err(e) => {
                if self.complained.insert("start".to_owned()) {
                    warn!(error = %e, "can't watch the config files for changes; they're looked at every {RESCAN_EVERY:?} instead");
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, Flag, RemoveKind};

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    /// A look is due 300 ms after the last event and never more than 2 s after the first.
    #[test]
    fn the_files_are_looked_at_when_the_events_have_stopped() {
        let start = Instant::now();
        let mut quiet = Quiet::default();
        assert_eq!(quiet.due_at(), None);
        assert!(!quiet.take_if_due(after(start, 10_000)));

        quiet.note(after(start, 0));
        assert_eq!(quiet.due_at(), Some(after(start, 300)));
        quiet.note(after(start, 200));
        assert_eq!(quiet.due_at(), Some(after(start, 500)));
        assert!(!quiet.take_if_due(after(start, 499)));
        assert!(quiet.take_if_due(after(start, 500)));
        // The events are used up, and the next one starts a new wait.
        assert_eq!(quiet.due_at(), None);
        quiet.note(after(start, 900));
        assert_eq!(quiet.due_at(), Some(after(start, 1200)));
        assert!(quiet.take_if_due(after(start, 1200)));

        // Events that never stop: still looked at 2 s after the first.
        let mut quiet = Quiet::default();
        for ms in (0..=2500).step_by(100) {
            quiet.note(after(start, ms));
        }
        assert_eq!(quiet.due_at(), Some(after(start, 2000)));
        assert!(quiet.take_if_due(after(start, 2500)));
        assert_eq!(quiet.due_at(), None);
    }

    #[test]
    fn the_waits_can_be_chosen() {
        let start = Instant::now();
        let mut quiet = Quiet::new(Timing {
            quiet: Duration::from_millis(200),
            longest: None,
        });
        // No longest wait: an endless stream puts the look off for as long as it lasts. The choice
        // holds for the next wait too.
        for from in [0, 60_000] {
            for ms in (from..=from + 30_000).step_by(100) {
                quiet.note(after(start, ms));
            }
            assert_eq!(quiet.due_at(), Some(after(start, from + 30_200)));
            assert!(quiet.take_if_due(after(start, from + 30_200)));
        }
        let mut quiet = Quiet::new(Timing {
            quiet: Duration::MAX,
            longest: Some(Duration::from_secs(5)),
        });
        quiet.note(start);
        assert_eq!(quiet.due_at(), Some(after(start, 5_000)));
    }

    /// A reset asked for too soon after the last isn't lost, and can't be made more than once
    /// every 10 s.
    #[test]
    fn a_reset_asked_for_too_soon_waits_for_its_turn() {
        let start = Instant::now();
        let mut gate = ResetGate::default();
        // The first is made at once, and nothing asked means nothing to do.
        assert!(gate.decide(false, true, after(start, 0)));
        assert!(!gate.decide(false, false, after(start, 100)));
        assert_eq!(gate.due_at(), None);

        // Asked for 1 s later: kept, with the time it can be made.
        assert!(!gate.decide(false, true, after(start, 1_000)));
        assert_eq!(gate.due_at(), Some(after(start, 10_000)));
        assert!(!gate.decide(false, false, after(start, 9_999)));
        assert_eq!(gate.due_at(), Some(after(start, 10_000)));
        // Its turn: made without being asked for again.
        assert!(gate.decide(false, false, after(start, 10_000)));
        assert_eq!(gate.due_at(), None);

        // Failing again at once waits again, so there's no tight loop.
        assert!(!gate.decide(false, true, after(start, 10_001)));
        assert_eq!(gate.due_at(), Some(after(start, 20_000)));
        // The periodic one is always made, and covers what was waiting.
        assert!(gate.decide(true, false, after(start, 15_000)));
        assert_eq!(gate.due_at(), None);
    }

    fn places() -> Places {
        let root = std::env::temp_dir().join("beals-watch-test");
        Places {
            app: "test",
            files: vec![
                root.join("cfg").join("settings.toml"),
                root.join("data").join("secrets.toml"),
            ],
            folders: vec![root.join("cfg").join("profiles")],
        }
    }

    fn event(kind: EventKind, path: &Path) -> notify::Event {
        notify::Event::new(kind).add_path(path.to_path_buf())
    }

    fn interest(plan: &Plan, kind: EventKind, path: &Path) -> Interest {
        plan.filter.interest(&event(kind, path))
    }

    /// Hand edits to the settings, a panel's file and the secrets are heard; the data folder's
    /// other files, editors' leftovers and everything in `.git` are not.
    #[test]
    fn only_the_config_files_are_listened_to() {
        let places = places();
        let settings = places.files[0].clone();
        let secrets = places.files[1].clone();
        let config_dir = settings.parent().unwrap().to_path_buf();
        let modified = EventKind::Modify(ModifyKind::Any);
        let profiles = places.folders[0].clone();
        let data = secrets.parent().unwrap().to_path_buf();
        let all_exist = plan(&places, &[], |_| true);

        assert_eq!(
            all_exist.watch,
            BTreeSet::from([config_dir.clone(), profiles.clone(), data.clone()])
        );
        for heard in [
            settings,
            profiles.join("a1.toml"),
            secrets.clone(),
            // Windows ignores case.
            profiles.join("A1.TOML"),
            // A folder in the chain coming or going.
            profiles.clone(),
        ] {
            assert_eq!(
                interest(&all_exist, modified, &heard),
                Interest::Hint,
                "{heard:?}"
            );
        }
        for ignored in [
            data.join("state.toml"),
            data.join("logs").join("app.log"),
            data.join("backups").join("settings-1.toml"),
            config_dir.join("README.md"),
            config_dir.join(".git").join("index"),
            config_dir.join(".git"),
            profiles.join(".a1.toml.1-1.test-tmp"),
        ] {
            assert_eq!(
                interest(&all_exist, modified, &ignored),
                Interest::Ignore,
                "{ignored:?}"
            );
        }
        // Lost events, and a watched folder going, mean the watches need making again.
        let rescan = notify::Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert_eq!(all_exist.filter.interest(&rescan), Interest::Reset);
        assert_eq!(
            interest(&all_exist, EventKind::Remove(RemoveKind::Folder), &profiles),
            Interest::Reset
        );

        // Nothing exists yet: the nearest folder above each is watched instead, so that its
        // creation is heard, and the one below is watched once it's there.
        let root = config_dir.parent().unwrap().to_path_buf();
        let only_root = plan(&places, &[], |dir| dir == root);
        assert_eq!(only_root.watch, BTreeSet::from([root]));
        assert_eq!(
            interest(
                &only_root,
                EventKind::Create(CreateKind::Folder),
                &config_dir
            ),
            Interest::Hint
        );
        let no_profiles = plan(&places, &[], |dir| dir != profiles);
        assert_eq!(
            no_profiles.watch,
            BTreeSet::from([config_dir.clone(), data])
        );
        assert_eq!(
            interest(
                &no_profiles,
                EventKind::Create(CreateKind::Folder),
                &profiles
            ),
            Interest::Hint
        );
        // Nothing to watch, nothing breaks.
        assert!(plan(&places, &[], |_| false).watch.is_empty());

        // A file the settings are linked to: its folder is watched too, and only its name heard.
        let target = std::env::temp_dir()
            .join("beals-watch-test-dotfiles")
            .join("settings.toml");
        let linked = plan(&places, std::slice::from_ref(&target), |_| true);
        assert!(linked.watch.contains(target.parent().unwrap()));
        assert_eq!(interest(&linked, modified, &target), Interest::Hint);
        let other = target.with_file_name("notes.txt");
        assert_eq!(interest(&linked, modified, &other), Interest::Ignore);

        // Nothing is watched in `.git`, even where a link points into it.
        let inside_git = config_dir.join(".git").join("settings.toml");
        let git = plan(&places, &[inside_git], |_| true);
        assert!(git.watch.iter().all(|dir| !in_git(dir)));
    }

    #[test]
    fn another_apps_leftover_temp_files_are_not_heard() {
        let places = places();
        let profiles = places.folders[0].clone();
        let all_exist = plan(&places, &[], |_| true);
        let modified = EventKind::Modify(ModifyKind::Any);
        assert_eq!(
            interest(
                &all_exist,
                modified,
                &profiles.join(".a1.toml.1-1.other-tmp")
            ),
            Interest::Hint,
            "not ours, so it's a file like any other in the folder"
        );
        assert_eq!(
            interest(
                &all_exist,
                modified,
                &profiles.join(".a1.toml.1-1.test-tmp")
            ),
            Interest::Ignore
        );
    }

    /// Takes the hints that are already waiting, so the next wait is for something new.
    async fn drain(hints: &Hints) {
        while tokio::time::timeout(Duration::from_millis(200), hints.arrived())
            .await
            .is_ok()
        {}
    }

    #[cfg(unix)]
    #[test]
    fn links_in_the_folders_are_resolved_but_the_files_stay_links() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        std::fs::create_dir_all(root.join("real").join("cfg")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        let places = Places {
            app: "test",
            files: vec![root.join("link").join("cfg").join("settings.toml")],
            folders: vec![root.join("link").join("cfg").join("profiles")],
        };

        let got = resolve(&places);
        assert_eq!(
            got.files,
            [root.join("real").join("cfg").join("settings.toml")]
        );
        // Not made yet: the part that exists is resolved, the rest is kept.
        assert_eq!(
            got.folders,
            [root.join("real").join("cfg").join("profiles")]
        );
        assert_eq!(got.app, "test");
    }

    /// The real watcher, on a folder this test made: a hand edit is heard, and so is a folder
    /// that wasn't there at the start. Generous timeouts: CI runners, macOS above all, are slow.
    #[tokio::test]
    async fn a_real_change_is_heard() {
        const WAIT: Duration = Duration::from_secs(30);
        let tmp = tempfile::tempdir().unwrap();
        // Left as the system made it: on macOS `/var` is a link to `/private/var`, and the
        // watcher reports the second.
        let root = tmp.path().to_path_buf();
        let config = root.join("cfg");
        let profiles = config.join("profiles");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(config.join("settings.toml"), b"a").unwrap();

        let mut watching = Watching::new(Places {
            app: "test",
            files: vec![config.join("settings.toml")],
            folders: vec![profiles.clone()],
        });
        let hints = watching.hints();
        watching.refresh(false, false, Instant::now());

        std::fs::write(config.join("settings.toml"), b"b").unwrap();
        tokio::time::timeout(WAIT, hints.arrived())
            .await
            .expect("a hand edit to the settings is heard");

        // `profiles` doesn't exist yet: its creation is heard through `cfg`, and once the watches
        // are made again, so is what's put in it.
        tokio::time::sleep(Duration::from_millis(500)).await;
        drain(&hints).await;
        std::fs::create_dir(&profiles).unwrap();
        tokio::time::timeout(WAIT, hints.arrived())
            .await
            .expect("the new folder is heard");
        watching.refresh(false, false, Instant::now());
        tokio::time::sleep(Duration::from_millis(500)).await;
        drain(&hints).await;
        std::fs::write(profiles.join("p.toml"), b"x").unwrap();
        tokio::time::timeout(WAIT, hints.arrived())
            .await
            .expect("a file in the new folder is heard");
    }
}
