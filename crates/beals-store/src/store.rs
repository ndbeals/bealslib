//! The store: the files in memory, kept in step with the disk. Edits are in `edit.rs`, writing in `save.rs`.
//!
//! Nothing here reads the clock (the caller passes the time in) or sleeps (it waits with [`Fs::pause`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use beals_config::{Diagnostic, Severity, Value};
use beals_files::{BackupName, Backups, Fs, History, RealFs, Step, is_temp_name};
use tracing::{info, warn};

use crate::edit::{Edit, StepKind};
use crate::files::{Files, Kind, first_problem};
use crate::rules::{FileFolder, Rules};
use crate::tracked::{Look, Read, Tracked};

/// How many times a file that is missing (but was there) or can't be read is tried again, and one that can't be
/// written because another program has it open.
pub(crate) const RETRIES: usize = 3;
pub(crate) const RETRY_WAIT: Duration = Duration::from_millis(50);

/// A larger file isn't read, so it isn't written either: real ones are a few KB.
pub(crate) const MAX_FILE: u64 = 1024 * 1024;

/// Why a change wasn't made. No message shows what a file holds.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// A file is in a state that doesn't allow changes, and `reason` says why.
    #[error("{file} can't be changed: {reason}")]
    Refused { file: String, reason: String },
    /// The change doesn't make sense.
    #[error("{0}")]
    Invalid(String),
    /// The change couldn't be saved.
    #[error("couldn't save {file}: {source}")]
    Save {
        file: String,
        #[source]
        source: io::Error,
    },
}

/// What is wrong with the files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// What isn't about one file's text.
    pub problems: Vec<Problem>,
    /// The [`NamedFile`](crate::NamedFile)s first, then the others by name.
    pub files: Vec<FileStatus>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileStatus {
    /// Its name in [`Files`].
    pub name: String,
    pub path: PathBuf,
    /// Its errors and warnings, by line of the text with normalised line endings.
    pub diagnostics: Vec<Diagnostic>,
    /// Why changes to it are refused now.
    pub refused: Option<String>,
    /// Whether it was good, or known to be missing, at some time since the start. Until then a
    /// [`NamedFile`](crate::NamedFile) has its defaults, and that isn't what the user set.
    pub is_loaded: bool,
}

/// Something wrong that isn't in one file's text. Its `Display` is a sentence without a full stop for the user; an app
/// can match on it for its own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The config folder isn't there, so nothing is loaded or saved.
    NoFolder(PathBuf),
    /// The config folder can't be listed, so nothing is loaded or saved.
    BadFolder { path: PathBuf, error: String },
    /// A folder's files can't be listed, so they aren't looked at.
    NotListed { path: PathBuf, error: String },
    /// A `.toml` file in a folder, by its name in there, whose name isn't one of the app's. It's ignored.
    NotOurs(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NoFolder(path) => write!(
                f,
                "the config folder {} doesn't exist, so nothing is loaded or saved until it does",
                path.display()
            ),
            Problem::BadFolder { path, error } => write!(
                f,
                "the config folder {} can't be read, so nothing is loaded or saved until it can: {error}",
                path.display()
            ),
            Problem::NotListed { path, error } => write!(
                f,
                "the files in {} can't be listed, so they aren't looked at: {error}",
                path.display()
            ),
            Problem::NotOurs(name) => write!(
                f,
                "{name} isn't named like one of our files, so it's ignored"
            ),
        }
    }
}

impl Problem {
    /// Whether nothing is loaded or saved because of it.
    pub(crate) fn is_whole_folder(&self) -> bool {
        matches!(self, Problem::NoFolder(_) | Problem::BadFolder { .. })
    }
}

/// What a [`Store`] shows after a call.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The same `Arc` as before if no value changed.
    pub files: Arc<Files>,
    pub status: Status,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// One file the store knows.
pub(crate) struct Slot {
    pub(crate) kind: Kind,
    pub(crate) path: PathBuf,
    pub(crate) is_private: bool,
    /// The value without a file, for a named one.
    pub(crate) default: Option<Value>,
    pub(crate) file: Tracked,
    /// It couldn't be used when the store opened (or its folder couldn't be listed), and hasn't been seen to be good
    /// or missing since. Its first good load isn't a hand edit: the file was always there.
    pub(crate) is_late: bool,
    /// The text of the file that the program itself made last. While the file holds exactly that, it counts as
    /// missing for undo.
    pub(crate) made: Option<String>,
}

impl Slot {
    fn value(&self) -> Option<&Value> {
        let good = self.file.good.as_ref().map(|good| &good.value);
        good.or(self.default.as_ref())
    }

    pub(crate) fn is_made(&self) -> bool {
        self.made.is_some() && self.made == self.file.text
    }
}

/// The files of a daemon, loaded and followed, and all that can be done to them. See the crate's README.
///
/// Every call may block on the disk, and waits with [`Fs::pause`] while another program holds a file.
pub struct Store<F: Fs = RealFs> {
    pub(crate) fs: F,
    pub(crate) rules: Rules,
    /// Every named file, and each file of a folder that is there or was worth remembering.
    pub(crate) slots: BTreeMap<String, Slot>,
    folder_problem: Option<Problem>,
    /// For each of the rules' folders, the names in it when it was last listed. `None`: it never was.
    listed: BTreeMap<String, Option<Vec<String>>>,
    list_problems: BTreeMap<String, Problem>,
    /// Only [`Store::take_in`] changes it.
    current: Arc<Files>,
    pub(crate) history: History<Files>,
    pub(crate) backups: Backups,
    /// The problems already logged, so each is logged once.
    reported: BTreeSet<String>,
}

/// Only counts: the files can hold secrets.
impl<F: Fs> fmt::Debug for Store<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("files", &self.current)
            .field("history", &self.history)
            .finish_non_exhaustive()
    }
}

/// One look at the files, before any of it is used.
struct Gathered {
    named: Vec<(String, Read)>,
    /// `Err`: why the folder couldn't be listed.
    folders: Vec<(String, Result<Listed, io::Error>)>,
}

/// A folder's files.
struct Listed {
    names: Vec<String>,
    is_missing: bool,
    /// By name in [`Files`].
    reads: Vec<(String, Read)>,
    /// Files that aren't there under their name, though one that differs only in letter case is: they were renamed, and
    /// Windows would still find them under the old one. They count as missing.
    moved: BTreeSet<String>,
}

/// What a look at the files changed.
#[derive(Default)]
struct Scan {
    is_text_changed: bool,
    /// The files whose new value isn't a hand edit.
    not_edits: BTreeSet<String>,
}

impl<F: Fs> Store<F> {
    /// Loads everything. It never fails: a file with an error means defaults for it, and it is never written. Nothing
    /// here is an undo step. Nothing is written either, but a missing config folder is made
    /// ([`Rules::makes_folder`]) and the temporary files that a crash left are deleted.
    pub fn open(fs: F, rules: Rules) -> Self {
        let slots = rules.files.iter().map(|file| {
            let slot = Slot {
                kind: file.kind,
                path: rules.path_of(file),
                is_private: file.is_private,
                default: Some(file.default.clone()),
                file: Tracked::new(file.kind),
                is_late: true,
                made: None,
            };
            (file.name.clone(), slot)
        });
        let mut store = Store {
            slots: slots.collect(),
            folder_problem: None,
            listed: (rules.folders.iter())
                .map(|folder| (folder.name.clone(), None))
                .collect(),
            list_problems: BTreeMap::new(),
            current: Arc::default(),
            history: History::default(),
            backups: Backups::new(rules.backups.clone(), rules.backup_rules()),
            reported: BTreeSet::new(),
            fs,
            rules,
        };
        store.remove_leftovers();
        store.make_folder();
        store.scan();
        store.current = Arc::new(store.values());
        store.report();
        store
    }

    /// Looks at every file again and takes in what changed by hand: all of it is one undo step, if any value changed.
    /// The label is "Edited settings.toml", or "Edited 3 config files".
    ///
    /// Not a step, and no reason to clear redo: a change to comments or the layout only, the first good load of a file
    /// that couldn't be used at the start, and a file renamed in letter case only.
    pub fn rescan(&mut self) {
        let scan = self.scan();
        if scan.is_text_changed {
            self.history.close();
        }
        self.take_in(&scan.not_edits, None);
        self.report();
    }

    /// The value of every file. It's a new `Arc` only if a value changed.
    #[must_use]
    pub fn files(&self) -> Arc<Files> {
        Arc::clone(&self.current)
    }

    /// What there is to undo and redo.
    #[must_use]
    pub fn history(&self) -> &History<Files> {
        &self.history
    }

    #[must_use]
    pub fn view(&self) -> View {
        let (can_undo, can_redo) = self.history.status();
        View {
            files: self.files(),
            status: self.status(),
            can_undo,
            can_redo,
        }
    }

    /// The text that the value of `name` in use was read from, with normalised line endings.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        let good = self.slots.get(name)?.file.good.as_ref()?;
        Some(&good.text)
    }

    /// What is wrong with the files.
    #[must_use]
    pub fn status(&self) -> Status {
        let mut names = self.named();
        names.extend(
            self.slots
                .keys()
                .filter(|name| !self.is_named(name))
                .cloned(),
        );
        let files = names.into_iter().filter_map(|name| {
            let slot = self.slots.get(&name)?;
            Some(FileStatus {
                path: slot.path.clone(),
                diagnostics: slot.file.diagnostics(),
                refused: self.refusal(&name),
                is_loaded: !slot.is_late,
                name,
            })
        });
        Status {
            files: files.collect(),
            problems: self.problems(),
        }
    }

    /// Why changes to the file `name` are refused now, or `None` if they aren't. It never shows what is in it.
    #[must_use]
    pub fn refusal(&self, name: &str) -> Option<String> {
        if let Some(problem) = &self.folder_problem {
            return Some(problem.to_string());
        }
        let error = |name: &str| {
            let file = &self.slots.get(name)?.file;
            file.is_broken().then(|| first_problem(&file.diagnostics()))
        };
        if let Some(error) = error(name) {
            return Some(format!("it can't be used: {error}"));
        }
        if !self.is_named(name) {
            return None;
        }
        let mut named = self.named().into_iter();
        let (other, error) = named.find_map(|other| {
            let error = error(&other)?;
            Some((other, error))
        })?;
        Some(format!(
            "{other} can't be used, and the two are used together: {error}"
        ))
    }

    /// How often a file is backed up before a change, and how many of its backups are kept. The defaults are those of
    /// [`Backups`].
    pub fn set_backup_limits(&mut self, interval: Duration, keep: usize) {
        self.backups.interval = interval;
        self.backups.keep = keep;
    }

    /// The backups, newest first: the name for [`Store::restore`], what it says, and the size.
    ///
    /// # Errors
    ///
    /// The error from listing the folder.
    pub fn backups(&self) -> io::Result<Vec<(String, BackupName, u64)>> {
        self.backups.list(&self.fs)
    }

    // ---- At the start ----

    /// Deletes the unfinished temporary files that a crash can leave beside ours.
    fn remove_leftovers(&self) {
        for folder in self.rules.written_folders() {
            let names = self.fs.list(&folder).unwrap_or_else(|e| {
                warn!(folder = %folder.display(), error = %e, "could not look for leftover temporary files");
                None
            });
            let names = names.unwrap_or_default();
            for name in names
                .iter()
                .filter(|name| is_temp_name(name, self.rules.app))
            {
                match self.fs.remove(&folder.join(name)) {
                    Ok(()) => info!(file = %name, "removed a leftover temporary file"),
                    Err(e) => {
                        warn!(file = %name, error = %e, "could not remove a leftover temporary file");
                    }
                }
            }
        }
    }

    fn make_folder(&self) {
        let folder = &self.rules.folder;
        if !self.rules.makes_folder || !matches!(self.fs.list(folder), Ok(None)) {
            return;
        }
        match self.fs.create_dir(folder, false) {
            Ok(()) => info!(folder = %folder.display(), "created the config folder"),
            Err(e) => {
                warn!(folder = %folder.display(), error = %e, "could not create the config folder");
            }
        }
    }

    // ---- Looking at the files ----

    /// One read of a file, with the retries: a file that was there before and one that can't be read are tried again
    /// before they count as missing or locked.
    fn look_at(&self, path: &Path, was_there: bool) -> Read {
        let mut read = self.read_once(path);
        for _ in 0..RETRIES {
            let retry = match &read {
                Read::Bytes(_) => false,
                Read::Missing => was_there,
                Read::Failed(_) => true,
            };
            if !retry {
                break;
            }
            self.fs.pause(RETRY_WAIT);
            read = self.read_once(path);
        }
        read
    }

    fn read_once(&self, path: &Path) -> Read {
        let is_large = |meta: Option<beals_files::Meta>| meta.is_some_and(|m| m.len > MAX_FILE);
        if self.fs.metadata(path).is_ok_and(is_large) {
            return Read::Failed("it is larger than 1 MiB".to_owned());
        }
        match self.fs.read(path) {
            Ok(Some(bytes)) => Read::Bytes(bytes),
            Ok(None) => Read::Missing,
            Err(e) => Read::Failed(e.to_string()),
        }
    }

    /// Looks at every file once.
    ///
    /// If the config folder can't be listed, nothing is looked at: nothing was deleted. Every file is read before any
    /// is used. If one that was there is missing now, the config folder is listed again first: if it went partway
    /// through the look, every file looks deleted, and the whole look is thrown away.
    fn scan(&mut self) -> Scan {
        if !self.check_folder() {
            return Scan::default();
        }
        let gathered = self.gather();
        if self.lost_something(&gathered) && !self.check_folder() {
            return Scan::default();
        }
        let mut scan = Scan::default();
        for (name, read) in gathered.named {
            if let Some(slot) = self.slots.get_mut(&name) {
                scan.is_text_changed |= slot.file.observe(read);
            }
        }
        scan.not_edits.extend(self.apply_named());
        for (folder, listed) in gathered.folders {
            self.take_folder(folder, listed, &mut scan);
        }
        scan
    }

    /// Lists the config folder, and remembers whether it can be used.
    fn check_folder(&mut self) -> bool {
        let path = &self.rules.folder;
        self.folder_problem = match self.fs.list(path) {
            Ok(Some(_)) => None,
            Ok(None) => Some(Problem::NoFolder(path.clone())),
            Err(e) => Some(Problem::BadFolder {
                path: path.clone(),
                error: e.to_string(),
            }),
        };
        self.folder_problem.is_none()
    }

    /// Reads every file there is to read, and changes nothing.
    fn gather(&self) -> Gathered {
        let named = self.named().into_iter().filter_map(|name| {
            let slot = self.slots.get(&name)?;
            let read = self.look_at(&slot.path, slot.file.was_there());
            Some((name, read))
        });
        Gathered {
            named: named.collect(),
            folders: (self.rules.folders.iter())
                .map(|folder| (folder.name.clone(), self.gather_folder(folder)))
                .collect(),
        }
    }

    fn gather_folder(&self, folder: &FileFolder) -> io::Result<Listed> {
        let dir = self.rules.folder.join(&folder.name);
        let names = self.fs.list(&dir)?;
        let is_missing = names.is_none();
        let names = names.unwrap_or_default();
        let listed: BTreeSet<String> = names.iter().filter_map(|n| folder.name_of(n)).collect();
        let prefix = format!("{}/", folder.name);
        let known = self.slots.keys().filter(|name| name.starts_with(&prefix));
        let all: BTreeSet<&String> = listed.iter().chain(known).collect();
        let (mut reads, mut moved) = (Vec::new(), BTreeSet::new());
        for name in all {
            let file = &name[prefix.len()..];
            let lookalike = names
                .iter()
                .find(|other| *other != file && other.eq_ignore_ascii_case(file));
            let read = match lookalike {
                Some(other)
                    if listed.contains(&format!("{prefix}{other}")) && listed.contains(name) =>
                {
                    Read::Failed(format!(
                        "`{file}` and `{other}` differ only in letter case, which Windows can't keep apart, so neither \
                         is used: remove or rename one"
                    ))
                }
                Some(_) if !listed.contains(name) => {
                    moved.insert(name.clone());
                    Read::Missing
                }
                _ => {
                    let was_there = self.slots.get(name).is_some_and(|s| s.file.was_there());
                    self.look_at(&dir.join(file), was_there)
                }
            };
            reads.push((name.clone(), read));
        }
        Ok(Listed {
            names,
            is_missing,
            reads,
            moved,
        })
    }

    /// Whether a file that was there (or might have been) now reads as missing, or a folder isn't there: what a config
    /// folder that went partway through a look is like.
    fn lost_something(&self, gathered: &Gathered) -> bool {
        let listed = gathered.folders.iter().filter_map(|(_, l)| l.as_ref().ok());
        let mut reads = gathered
            .named
            .iter()
            .chain(listed.clone().flat_map(|l| &l.reads));
        listed.clone().any(|listed| listed.is_missing)
            || reads.any(|(name, read)| {
                let was_there = self.slots.get(name).is_some_and(|s| s.file.was_there());
                was_there && matches!(read, Read::Missing)
            })
    }

    /// Uses what the named files' last looks found, if none of them is broken. Gives the names of those that were
    /// used for the first time.
    pub(crate) fn apply_named(&mut self) -> BTreeSet<String> {
        let mut late = BTreeSet::new();
        let named = self.named();
        let is_broken = |name: &String| self.slots.get(name).is_some_and(|s| s.file.is_broken());
        if named.iter().any(is_broken) {
            return late;
        }
        for name in named {
            if let Some(slot) = self.slots.get_mut(&name) {
                slot.file.apply();
                if std::mem::take(&mut slot.is_late) {
                    late.insert(name);
                }
            }
        }
        late
    }

    fn take_folder(&mut self, folder: String, listed: io::Result<Listed>, scan: &mut Scan) {
        let dir = self.rules.folder.join(&folder);
        let listed = match listed {
            Ok(listed) => listed,
            // Not knowing isn't the same as having no files.
            Err(e) => {
                let error = e.to_string();
                let problem = Problem::NotListed { path: dir, error };
                self.list_problems.insert(folder, problem);
                return;
            }
        };
        self.list_problems.remove(&folder);
        let is_first = !self.listed.get(&folder).is_some_and(Option::is_some);
        self.listed.insert(folder, Some(listed.names));
        scan.not_edits.extend(listed.moved);
        for (name, read) in listed.reads {
            if !self.slots.contains_key(&name) {
                let Some(slot) = self.new_slot(&name, is_first) else {
                    continue;
                };
                self.slots.insert(name.clone(), slot);
            }
            let Some(slot) = self.slots.get_mut(&name) else {
                continue;
            };
            scan.is_text_changed |= slot.file.observe(read);
            slot.file.apply();
            if slot.is_late && matches!(slot.file.look, Look::Good(_) | Look::Missing) {
                slot.is_late = false;
                scan.not_edits.insert(name);
            }
        }
        self.drop_unused();
    }

    /// Forgets the files that aren't there and have no value.
    fn drop_unused(&mut self) {
        self.slots
            .retain(|_, slot| slot.default.is_some() || slot.file.is_worth_keeping());
    }

    /// For a file of one of the folders that the store doesn't know yet. `None` if it can't be one.
    pub(crate) fn new_slot(&self, name: &str, is_late: bool) -> Option<Slot> {
        let folder = self.rules.folder_of(name)?;
        let file = name.strip_prefix(&folder.name)?.strip_prefix('/')?;
        Some(Slot {
            kind: folder.kind,
            path: self.rules.folder.join(&folder.name).join(file),
            is_private: false,
            default: None,
            file: Tracked::new(folder.kind),
            is_late,
            made: None,
        })
    }

    /// The name of another file in the same folder that Windows can't tell from the one called `name`.
    pub(crate) fn lookalike(&self, name: &str) -> Option<&str> {
        let (folder, file) = name.split_once('/')?;
        let names = self.listed.get(folder)?.as_deref()?;
        let other = names
            .iter()
            .find(|other| *other != file && other.eq_ignore_ascii_case(file));
        other.map(String::as_str)
    }

    /// Whether the folder that the file `name` is in was listed at the last look, so that a missing file is known to be.
    pub(crate) fn is_listed(&self, name: &str) -> bool {
        let folder = name.split_once('/').map(|(folder, _)| folder);
        folder.is_none_or(|folder| !self.list_problems.contains_key(folder))
    }

    fn named(&self) -> Vec<String> {
        self.rules.files.iter().map(|f| f.name.clone()).collect()
    }

    pub(crate) fn is_named(&self, name: &str) -> bool {
        self.rules.files.iter().any(|file| file.name == name)
    }

    // ---- The files in use ----

    /// The value that every file gives now.
    fn values(&self) -> Files {
        let mut files = Files::default();
        for (name, slot) in &self.slots {
            files.put(name, slot.value().cloned());
        }
        files
    }

    /// The one place that changes the files in use: to what the slots give now. What changed is the undo step `edit`
    /// (`None`: a hand edit's), but not in the files `not_edits`: those are put in the step's `before` too, because
    /// undoing a step writes what differs in it. Says whether there was a step.
    pub(crate) fn take_in(&mut self, not_edits: &BTreeSet<String>, edit: Option<&Edit>) -> bool {
        self.drop_unused();
        let after = self.values();
        if after == *self.current {
            return false;
        }
        let mut before = Arc::clone(&self.current);
        let is_new = |name: &&String| before.value(name) != after.value(name);
        let quiet: Vec<&String> = not_edits.iter().filter(is_new).collect();
        if !quiet.is_empty() {
            let mut files = Files::clone(&before);
            for name in quiet {
                files.put(name, after.value(name).cloned());
            }
            before = Arc::new(files);
            // A later change that merges into the open step would bring this one into it.
            self.history.close();
        }
        let after = Arc::new(after);
        self.current = Arc::clone(&after);
        if *before == *after {
            return false;
        }
        let step = Step {
            label: edit.map_or_else(|| label_of(&before, &after), |edit| edit.label.clone()),
            target: edit.and_then(|edit| edit.target.clone()),
            before,
            after,
        };
        match edit.map(|edit| edit.step) {
            Some(StepKind::Merge) => self.history.record(step),
            _ => self.history.push(step),
        }
        true
    }

    // ---- What is wrong ----

    fn problems(&self) -> Vec<Problem> {
        let not_ours = self.rules.folders.iter().flat_map(|folder| {
            let names = self.listed.get(&folder.name).and_then(Option::as_ref);
            names.into_iter().flatten().filter_map(|file| {
                let is_toml = Path::new(file)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"));
                let is_ours = is_temp_name(file, self.rules.app) || folder.name_of(file).is_some();
                (is_toml && !is_ours).then(|| Problem::NotOurs(format!("{}/{file}", folder.name)))
            })
        });
        let folder = self.folder_problem.iter().cloned();
        folder
            .chain(self.list_problems.values().cloned())
            .chain(not_ours)
            .collect()
    }

    /// Logs each error and warning once.
    pub(crate) fn report(&mut self) {
        let mut now: BTreeSet<String> = self.problems().iter().map(Problem::to_string).collect();
        for (name, slot) in &self.slots {
            for d in slot.file.diagnostics() {
                let kind = match d.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                };
                now.insert(format!(
                    "{name}:{}:{}: {kind}: {}",
                    d.line, d.column, d.message
                ));
            }
        }
        for line in now.difference(&self.reported) {
            warn!(problem = %line, "config problem");
        }
        self.reported = now;
    }
}

/// A hand edit's label: "Edited settings.toml", or "Edited 3 config files".
fn label_of(before: &Files, after: &Files) -> String {
    let changed = before.changed(after);
    let mut names = changed.iter();
    match (names.next(), names.next()) {
        (Some(name), None) => {
            let verb = match (before.contains(name), after.contains(name)) {
                (false, _) => "Added",
                (_, false) => "Deleted",
                _ => "Edited",
            };
            format!("{verb} {name}")
        }
        _ => format!("Edited {} config files", changed.len()),
    }
}
