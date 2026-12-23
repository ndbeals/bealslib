//! Where a form's values come from and go to.

use std::path::{Path, PathBuf};
use std::{fmt, io};

use beals_config::{
    ConfigFile, Diagnostic, KeyPath, Mode, Node, Parsed, PatchError, ReadCx, SaveError, Seg,
    Severity, Shape, Value, changed_paths, merge, save_over,
};
use beals_files::{Fs, RealFs};
use gpui_kit::{App, Task};

use super::Problem;
use super::form::{RULES, note_text};

const PKL: &str = "a .pkl file is only changed by hand";
const UNMERGEABLE: &str = "the file was changed by hand in a way that can't be merged";
const RAW_ITEM: &str = "the file has an item that can't be read; fix it by hand first";
const BY_HAND: &str = "fix this in the file by hand";
/// How many times a save starts again because the file changed under it.
const ATTEMPTS: usize = 3;

/// Where a [`Form`](super::Form)'s values come from and go to: a config file ([`FileStore`]), or an app's own
/// daemon.
pub trait Store: 'static {
    /// The value now, as `FileType::to_value` gives it.
    fn value(&self) -> Value;

    fn shape(&self) -> Shape;

    /// Problems that only the type finds, besides those of its shape. Called on every change.
    fn check(&self, draft: &Value) -> Vec<Problem> {
        let _ = draft;
        Vec::new()
    }

    /// Why nothing can be changed, such as a `.pkl` file.
    fn read_only(&self) -> Option<String> {
        None
    }

    /// Told on [`Form::reload`](super::Form::reload), for a store that keeps something about what it holds.
    fn reloaded(&mut self) {}

    /// Saves what changed from `saved` to `draft`.
    ///
    /// A `secret` field is in neither, as it isn't in the shape. In a struct read back from `draft` it has its
    /// *default*: never write that over the real secret.
    fn save(&mut self, saved: &Value, draft: &Value, cx: &mut App)
    -> Task<Result<Stored, Failure>>;
}

/// What a store holds after a save.
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    /// The draft, with what else changed meanwhile.
    pub value: Value,
    /// What was settled between the two, for the user to read.
    pub notes: Vec<String>,
}

/// Why a save failed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failure {
    pub message: String,
    /// Those that belong to a setting.
    pub problems: Vec<Problem>,
}

/// A form's values in a config file. Comments stay, and hand edits made meanwhile are merged.
pub struct FileStore<T, F = RealFs> {
    fs: F,
    path: PathBuf,
    value: T,
    lenient: bool,
    private: bool,
    /// What was wrong with the file when it was last looked at.
    warnings: Vec<Diagnostic>,
    read_only: Option<String>,
}

/// Why a file couldn't be opened.
#[derive(Debug)]
pub enum OpenError {
    Io(io::Error),
    /// Every diagnostic of the file.
    Bad(Vec<Diagnostic>),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Io(error) => write!(f, "couldn't read the file: {error}"),
            OpenError::Bad(diagnostics) => f.write_str(&first_error(diagnostics)),
        }
    }
}

impl std::error::Error for OpenError {}

impl<T: ConfigFile> FileStore<T> {
    /// Opens the file at `path`, which must have no errors. A missing one is the type's defaults.
    pub fn open(app: &'static str, path: impl Into<PathBuf>) -> Result<Self, OpenError> {
        Self::with_fs(RealFs::new(app), path.into(), false)
    }

    /// Opens a file with bad fields too. Each is a problem that doesn't block a save.
    pub fn lenient(app: &'static str, path: impl Into<PathBuf>) -> Result<Self, OpenError> {
        Self::with_fs(RealFs::new(app), path.into(), true)
    }
}

impl<T: ConfigFile, F: Fs> FileStore<T, F> {
    pub fn with_fs(fs: F, path: PathBuf, lenient: bool) -> Result<Self, OpenError> {
        let loaded = beals_config::load::<T>(&fs, &path, &mode(lenient)).map_err(OpenError::Io)?;
        let Parsed { value, problems } = loaded.read.map_err(OpenError::Bad)?;
        let read_only = why_read_only(&path, lenient, &value);
        Ok(FileStore {
            fs,
            path,
            value,
            lenient,
            private: false,
            warnings: problems,
            read_only,
        })
    }

    /// Only the user can read the file.
    #[must_use]
    pub fn private(self) -> Self {
        FileStore {
            private: true,
            ..self
        }
    }

    /// Reads the file again for what is wrong with it: that may be fixed by now, or new. Not if it can't be read,
    /// which a save says.
    fn look(&mut self) {
        let loaded = beals_config::load::<T>(&self.fs, &self.path, &mode(self.lenient));
        if let Ok(Ok(read)) = loaded.map(|loaded| loaded.read) {
            self.took(&read);
        }
    }

    /// Merges once, into the file as it is now, and writes that. If it changes in between, all of it again.
    fn write(&mut self, saved: &Value, draft: &Value) -> Result<Stored, Failure> {
        let whole = read_back::<T>(draft)?;
        let io_failed = |error| Failure {
            message: format!("couldn't write the file: {error}"),
            problems: Vec::new(),
        };
        if let Some(folder) = self
            .path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            self.fs
                .create_dir(folder, self.private)
                .map_err(io_failed)?;
        }
        for _ in 0..ATTEMPTS {
            let loaded = beals_config::load::<T>(&self.fs, &self.path, &mode(self.lenient));
            let loaded = loaded.map_err(io_failed)?;
            let (value, notes) = if loaded.bytes.is_some() {
                let current = loaded.read.map_err(|diagnostics| {
                    let error = SaveError::Patch(PatchError::Unreadable(diagnostics));
                    self.failure(error, saved, draft)
                })?;
                self.took(&current);
                if let Some(message) = self.read_only.clone() {
                    let problems = Vec::new();
                    return Err(Failure { message, problems });
                }
                let current = current.value.to_value();
                let merged = merge(saved, draft, &current, &T::shape(), &RULES);
                let value = typed::<T>(&merged.value).map_err(|errors| Failure {
                    message: format!(
                        "{UNMERGEABLE}: {}",
                        errors.first().map_or("", |error| &error.message)
                    ),
                    problems: Vec::new(),
                })?;
                (value, merged.notes)
            } else {
                // Nobody's settings are in a file that is gone, so all of the user's go in the new one.
                (whole.clone(), Vec::new())
            };
            let bytes = loaded.bytes.as_deref();
            let mode = mode(self.lenient);
            let file = save_over(&self.fs, &self.path, &value, bytes, &mode, self.private)
                .map_err(|error| self.failure(error, saved, draft))?;
            if let Some(file) = file {
                let value = file.value.to_value();
                self.value = file.value;
                let notes = notes.iter().map(note_text).collect();
                return Ok(Stored { value, notes });
            }
        }
        Err(self.failure(SaveError::Busy, saved, draft))
    }

    /// What is wrong with the file, as it was just read.
    fn took(&mut self, read: &Parsed<T>) {
        self.warnings.clone_from(&read.problems);
        self.read_only = why_read_only(&self.path, self.lenient, &read.value);
    }

    /// Why a save failed, for the user. Never with the file's text in it.
    fn failure(&self, error: SaveError, saved: &Value, draft: &Value) -> Failure {
        let mut problems = Vec::new();
        let message = match error {
            SaveError::Io(error) => format!("couldn't write the file: {error}"),
            SaveError::Busy => "the file keeps changing; try again".to_owned(),
            SaveError::ReadOnly => PKL.to_owned(),
            SaveError::Unmergeable => UNMERGEABLE.to_owned(),
            SaveError::Patch(PatchError::Mismatch) if self.lenient => {
                let changed = changed_paths(saved, draft, &T::shape());
                let is_changed = |path: &KeyPath| {
                    let mut changed = changed.iter();
                    changed
                        .any(|other| path.0.starts_with(&other.0) || other.0.starts_with(&path.0))
                };
                let bad = self
                    .warnings
                    .iter()
                    .filter(|warning| is_changed(&warning.path));
                problems = bad
                    .map(|warning| Problem {
                        path: on_the_list(warning.clone()).path,
                        message: BY_HAND.to_owned(),
                        text: None,
                        blocks: false,
                    })
                    .collect();
                BY_HAND.to_owned()
            }
            SaveError::Patch(PatchError::Mismatch) => {
                "the file can't hold these settings".to_owned()
            }
            SaveError::Patch(PatchError::Unreadable(diagnostics)) => first_error(&diagnostics),
            SaveError::Patch(PatchError::Layout { line }) => {
                format!("line {line} is laid out in a way that can't be edited; change it by hand")
            }
        };
        Failure { message, problems }
    }
}

impl<T: ConfigFile + 'static, F: Fs> Store for FileStore<T, F> {
    fn value(&self) -> Value {
        self.value.to_value()
    }

    fn shape(&self) -> Shape {
        T::shape()
    }

    fn check(&self, draft: &Value) -> Vec<Problem> {
        let errors = typed::<T>(draft).err().unwrap_or_default();
        // A form keeps the first problem of each path, so those that block come first.
        let errors = errors.into_iter().map(|error| problem(error, true));
        let warnings = self.warnings.iter().cloned().map(on_the_list);
        errors
            .chain(warnings.map(|warning| problem(warning, false)))
            .collect()
    }

    fn read_only(&self) -> Option<String> {
        self.read_only.clone()
    }

    fn reloaded(&mut self) {
        self.look();
    }

    fn save(&mut self, saved: &Value, draft: &Value, _: &mut App) -> Task<Result<Stored, Failure>> {
        // Right here: config files are small.
        Task::ready(self.write(saved, draft))
    }
}

fn why_read_only<T: ConfigFile>(path: &Path, lenient: bool, value: &T) -> Option<String> {
    let ext = path.extension();
    if ext.is_some_and(|ext| ext.eq_ignore_ascii_case("pkl")) {
        return Some(PKL.to_owned());
    }
    // A raw item can't be made from a `Value` again.
    (lenient && T::check(value).is_err()).then(|| RAW_ITEM.to_owned())
}

fn mode(lenient: bool) -> Mode<'static> {
    if lenient {
        Mode::Lenient { on_problem: None }
    } else {
        Mode::Strict
    }
}

/// `value` as a `T`, or what is wrong with it.
fn typed<T: ConfigFile>(value: &Value) -> Result<T, Vec<Diagnostic>> {
    let mut cx = ReadCx::new();
    let read = T::from_node(&Node::from_value(value), &mut cx);
    let mut errors = T::clean_diagnostics(cx.into_diagnostics(""), false);
    errors.retain(|diagnostic| diagnostic.severity == Severity::Error);
    read.filter(|_| errors.is_empty()).ok_or(errors)
}

/// [`typed`] for a save.
fn read_back<T: ConfigFile>(value: &Value) -> Result<T, Failure> {
    typed(value).map_err(|errors| Failure {
        message: "some settings can't be read back".to_owned(),
        problems: errors
            .into_iter()
            .map(|error| problem(error, true))
            .collect(),
    })
}

/// A list leaves out an item it can't read, so an index of the file may not be that item's in the value.
fn on_the_list(mut diagnostic: Diagnostic) -> Diagnostic {
    let mut segs = diagnostic.path.0.iter();
    if let Some(index) = segs.position(|seg| matches!(seg, Seg::Index(_))) {
        diagnostic.path.0.truncate(index);
        diagnostic.message = format!("line {}: {}", diagnostic.line, diagnostic.message);
    }
    diagnostic
}

fn problem(diagnostic: Diagnostic, blocks: bool) -> Problem {
    Problem {
        path: diagnostic.path,
        message: diagnostic.message,
        text: None,
        blocks,
    }
}

/// `line 3: ..` of the first error, and how many more there are.
fn first_error(diagnostics: &[Diagnostic]) -> String {
    let mut errors = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error);
    let Some(first) = errors.next() else {
        return "the file couldn't be read".to_owned();
    };
    let text = format!("line {}: {}", first.line, first.message);
    match errors.count() {
        0 => text,
        more => format!("{text} (and {more} more)"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fmt;
    use std::fs;
    use std::path::Path;

    use beals_config::{
        ConfigFile, Entry, FileType, KeyRule, MapOptions, Node, ReadCx, Shape, StrCheck, Value,
        read_map,
    };
    use gpui_kit::{AppContext, Entity, TestAppContext};

    use super::{BY_HAND, FileStore, OpenError, PKL, RAW_ITEM, UNMERGEABLE};
    use crate::settings::{Form, Problem, SaveMode, Status, key_path};

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Config {
        delay: i64,
        enabled: bool,
        title: String,
    }

    impl Default for Config {
        fn default() -> Self {
            Config {
                delay: 5,
                enabled: false,
                title: "me".into(),
            }
        }
    }

    impl ConfigFile for Config {
        const VERSION: Option<i64> = Some(1);
    }

    /// The parser refuses a name that the check lets through.
    #[derive(Clone, Debug, PartialEq)]
    struct Name(String);

    impl fmt::Display for Name {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    const NAME: StrCheck = StrCheck {
        valid: |text| !text.is_empty(),
        rule: "a name that is free",
    };

    beals_config::string_type!(Name, NAME, |text| (text != "nobody")
        .then(|| Name(text.to_owned())));

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Owner {
        name: Name,
    }

    impl Default for Owner {
        fn default() -> Self {
            Owner {
                name: Name("me".into()),
            }
        }
    }

    impl ConfigFile for Owner {}

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Item {
        size: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct List {
        items: Vec<Entry<Item>>,
    }

    impl ConfigFile for List {}

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Login {
        host: String,
        #[file(secret = "`token` in secrets.toml")]
        token: String,
    }

    impl ConfigFile for Login {}

    fn form<T: ConfigFile + 'static>(path: &Path, cx: &mut TestAppContext) -> Entity<Form> {
        let store = FileStore::<T>::open("test", path).unwrap();
        cx.new(|_| Form::new(store))
    }

    fn set(form: &Entity<Form>, key: &str, value: Value, cx: &mut TestAppContext) {
        form.update(cx, |form, cx| form.set(&key_path(key), value, cx));
    }

    fn get(form: &Entity<Form>, key: &str, cx: &mut TestAppContext) -> Option<Value> {
        form.read_with(cx, |form, _| form.get(&key_path(key)))
    }

    fn save(form: &Entity<Form>, cx: &mut TestAppContext) -> Status {
        form.update(cx, |form, cx| form.save(cx));
        cx.run_until_parked();
        form.read_with(cx, |form, _| form.status().clone())
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn text(value: &str) -> Value {
        Value::Str(value.into())
    }

    #[gpui_kit::test]
    fn a_save_changes_only_the_value(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        let before = "version = 1\n# how long\ntitle   =   \"mine\"  # odd\n\nenabled = true\ndelay = 3 # s\n";
        fs::write(&path, before).unwrap();
        let form = form::<Config>(&path, cx);
        set(&form, "delay", Value::Int(9), cx);
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(read(&path), before.replace("delay = 3", "delay = 9"));
    }

    #[gpui_kit::test]
    fn a_hand_edit_is_merged(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "version = 1\ndelay = 1\ntitle = \"a\"\n").unwrap();
        let form = form::<Config>(&path, cx);
        fs::write(&path, "version = 1\ndelay = 1\ntitle = \"by hand\" # new\n").unwrap();
        set(&form, "delay", Value::Int(9), cx);
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(
            read(&path),
            "version = 1\ndelay = 9\ntitle = \"by hand\" # new\n"
        );
        assert_eq!(get(&form, "title", cx), Some(text("by hand")));
    }

    #[gpui_kit::test]
    fn a_change_back_after_a_reload_is_saved(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "version = 1\ndelay = 1\n").unwrap();
        let form = form::<Config>(&path, cx);
        fs::write(&path, "version = 1\ndelay = 2\n").unwrap();
        let new = Config {
            delay: 2,
            ..Config::default()
        };
        form.update(cx, |form, cx| form.reload(new.to_value(), cx));
        set(&form, "delay", Value::Int(1), cx);
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(read(&path), "version = 1\ndelay = 1\n");
    }

    #[gpui_kit::test]
    fn a_rule_of_the_type_is_a_problem_before_saving(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        let form = form::<Owner>(&path, cx);
        set(&form, "name", text("nobody"), cx);
        form.read_with(cx, |form, _| {
            let problem = form.problem(&key_path("name")).unwrap();
            assert!(problem.blocks && problem.message == NAME.rule);
        });
        assert_eq!(
            save(&form, cx),
            Status::Failed("1 setting needs fixing".into())
        );
        assert!(!path.exists());
    }

    #[gpui_kit::test]
    fn the_first_save_makes_the_folder_and_file(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("app").join("config.toml");
        let form = form::<Config>(&path, cx);
        assert_eq!(get(&form, "delay", cx), Some(Value::Int(5)));
        assert!(!path.parent().unwrap().exists());
        set(&form, "delay", Value::Int(9), cx);
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(Config::read(&read(&path)).unwrap().value.delay, 9);
    }

    #[test]
    fn a_broken_file_does_not_open() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        let error = |content: &str| {
            fs::write(&path, content).unwrap();
            let Err(error) = FileStore::<Config>::open("test", &path) else {
                panic!("opened");
            };
            assert!(matches!(error, OpenError::Bad(_)));
            error.to_string()
        };
        let broken = error("version = 1\ndelay = \n");
        assert!(broken.starts_with("line 2: "), "{broken}");
        let two = error("version = 1\ndelay = \"a\"\nenabled = 3\n");
        assert!(
            two.starts_with("line 2: ") && two.ends_with("(and 1 more)"),
            "{two}"
        );
    }

    #[gpui_kit::test]
    fn a_bad_field_is_left_for_the_user_to_fix(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "version = 1\ndelay = \"soon\"\n").unwrap();
        let store = FileStore::<Config>::lenient("test", &path).unwrap();
        let form = cx.new(|_| Form::new(store));
        form.read_with(cx, |form, _| {
            assert!(!form.problem(&key_path("delay")).unwrap().blocks);
        });
        set(&form, "title", text("x"), cx);
        assert_eq!(save(&form, cx), Status::Idle);
        let saved = read(&path);
        assert!(
            saved.contains("delay = \"soon\"") && saved.contains("title = \"x\""),
            "{saved}"
        );
        set(&form, "delay", Value::Int(9), cx);
        assert_eq!(save(&form, cx), Status::Failed(BY_HAND.into()));
        assert_eq!(read(&path), saved);
        // Once it is fixed, the same store saves it.
        fs::write(&path, saved.replace("\"soon\"", "7")).unwrap();
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(read(&path), saved.replace("\"soon\"", "9"));
    }

    #[gpui_kit::test]
    fn a_bad_field_does_not_hold_up_the_others(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "version = 1\ndelay = \"soon\"\n").unwrap();
        let store = FileStore::<Config>::lenient("test", &path).unwrap();
        let form = cx.new(|_| Form::new(store).save_mode(SaveMode::Each));
        set(&form, "delay", Value::Int(9), cx);
        cx.run_until_parked();
        form.read_with(cx, |form, _| {
            assert_eq!(*form.status(), Status::Failed(BY_HAND.into()));
            assert_eq!(form.problem(&key_path("delay")).unwrap().message, BY_HAND);
        });
        set(&form, "title", text("x"), cx);
        cx.run_until_parked();
        let saved = read(&path);
        assert!(
            saved.contains("delay = \"soon\"") && saved.contains("title = \"x\""),
            "{saved}"
        );
    }

    #[gpui_kit::test]
    fn an_item_that_cannot_be_read_makes_the_file_read_only(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        // Not `{ size = "big" }`: a bad field with a default takes it, so the item is read.
        fs::write(&path, "items = [{ size = 1 }, \"big\"]\n").unwrap();
        let store = FileStore::<List>::lenient("test", &path).unwrap();
        let form = cx.new(|_| Form::new(store));
        form.read_with(cx, |form, _| assert_eq!(form.read_only(), Some(RAW_ITEM)));
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Plain {
        name: String,
        items: Vec<Item>,
    }

    impl ConfigFile for Plain {}

    /// An item that is left out moves those after it, so the file's index isn't the form's.
    #[gpui_kit::test]
    fn a_problem_in_a_list_is_put_on_the_list(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        let open = |content: &str, cx: &mut TestAppContext| {
            fs::write(&path, content).unwrap();
            let store = FileStore::<Plain>::lenient("test", &path).unwrap();
            cx.new(|_| Form::new(store).save_mode(SaveMode::Each))
        };
        let on_the_list = |message: &str| Problem {
            path: key_path("items"),
            message: message.to_owned(),
            text: None,
            blocks: false,
        };

        let left_out = "name = \"a\"\nitems = [\"big\", { size = 1 }, { size = 2 }]\n";
        let form = open(left_out, cx);
        let wanted = on_the_list("line 2: expected a table, found a string");
        form.read_with(cx, |form, _| assert_eq!(form.problems(), [wanted]));

        // So is that of a save that is refused.
        let form = open("items = [{ size = 1 }, { size = \"big\" }]\n", cx);
        let fixed = vec![Item { size: 1 }, Item { size: 9 }];
        set(&form, "items", fixed.to_value(), cx);
        cx.run_until_parked();
        form.read_with(cx, |form, _| {
            assert_eq!(form.problems(), [on_the_list(BY_HAND)]);
        });
    }

    #[gpui_kit::test]
    fn an_item_that_cannot_be_read_by_now_is_said(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "items = [{ size = 1 }]\n").unwrap();
        let store = FileStore::<List>::lenient("test", &path).unwrap();
        let form = cx.new(|_| Form::new(store));
        let by_hand = "items = [{ size = 1 }, \"big\"]\n";
        fs::write(&path, by_hand).unwrap();
        set(&form, "items", Value::List(Vec::new()), cx);
        assert_eq!(save(&form, cx), Status::Failed(RAW_ITEM.into()));
        assert_eq!(read(&path), by_hand);
    }

    #[gpui_kit::test]
    fn a_warning_goes_when_the_file_is_fixed(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        for by_reload in [true, false] {
            fs::write(&path, "version = 1\ndelay = \"soon\"\n").unwrap();
            let store = FileStore::<Config>::lenient("test", &path).unwrap();
            let form = cx.new(|_| Form::new(store));
            assert!(form.read_with(cx, |form, _| !form.problems().is_empty()));
            fs::write(&path, "version = 1\ndelay = 5\n").unwrap();
            if by_reload {
                // The value is the same: a bad field has its default.
                let value = Config::default().to_value();
                form.update(cx, |form, cx| form.reload(value, cx));
            } else {
                set(&form, "title", text("x"), cx);
                assert_eq!(save(&form, cx), Status::Idle);
            }
            assert!(form.read_with(cx, |form, _| form.problems().is_empty()));
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Look {
        accent: Option<String>,
        font: Option<String>,
    }

    impl ConfigFile for Look {}

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Themed {
        look: Look,
    }

    impl ConfigFile for Themed {}

    /// Its fields are all optional, so beals-config takes the table as one value.
    #[gpui_kit::test]
    fn an_edit_of_one_field_keeps_the_others_hand_edit(cx: &mut TestAppContext) {
        fn check<T: ConfigFile + 'static>(
            (table, prefix): (&str, &str),
            by_reload: bool,
            cx: &mut TestAppContext,
        ) {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("config.toml");
            let file = |font: &str| format!("{table}accent = \"red\"\nfont = \"{font}\"\n");
            fs::write(&path, file("Old")).unwrap();
            let form = form::<T>(&path, cx);
            set(&form, &format!("{prefix}accent"), text("blue"), cx);
            fs::write(&path, file("New")).unwrap();
            if by_reload {
                let now = FileStore::<T>::open("test", &path)
                    .unwrap()
                    .value
                    .to_value();
                form.update(cx, |form, cx| form.reload(now, cx));
                assert_eq!(get(&form, &format!("{prefix}font"), cx), Some(text("New")));
            }
            assert_eq!(save(&form, cx), Status::Idle);
            assert_eq!(read(&path), file("New").replace("red", "blue"));
            assert_eq!(get(&form, &format!("{prefix}font"), cx), Some(text("New")));
        }
        for by_reload in [true, false] {
            check::<Look>(("", ""), by_reload, cx);
            check::<Themed>(("[look]\n", "look."), by_reload, cx);
        }
    }

    /// The derive has no maps.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Map<T>(BTreeMap<String, T>);

    impl<T: FileType> FileType for Map<T> {
        fn shape() -> Shape {
            Shape::Map {
                keys: KeyRule::ANY,
                value: Box::new(T::shape()),
                options: MapOptions::default(),
            }
        }

        fn to_value(&self) -> Value {
            let entries = self.0.iter();
            let entries = entries.map(|(key, value)| (key.clone(), value.to_value()));
            Value::Table(entries.collect())
        }

        fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
            let entries = read_map(node, cx, |key, value, cx| {
                Some((key.name.clone(), T::from_node(value, cx)?))
            })?;
            Some(Map(entries.into_iter().collect()))
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Maps {
        flags: Map<bool>,
        sizes: Map<Item>,
        looks: Map<Look>,
    }

    impl ConfigFile for Maps {}

    /// A map has no fixed fields, so it isn't a choice of optional ones.
    #[gpui_kit::test]
    fn an_edit_of_one_entry_keeps_the_hand_edits_of_the_others(cx: &mut TestAppContext) {
        const FILE: &str = "[flags]\nmine = false\nchanged = false\ngone = false\n\n\
            [sizes.mine]\nsize = 1\n\n[sizes.changed]\nsize = 1\n\n[sizes.gone]\nsize = 1\n\n\
            [looks.mine]\naccent = \"red\"\n\n[looks.changed]\naccent = \"red\"\n\n[looks.gone]\naccent = \"red\"\n";
        const BY_HAND: &str = "[flags]\nmine = false\nchanged = true\nadded = true\n\n\
            [sizes.mine]\nsize = 1\n\n[sizes.changed]\nsize = 2\n\n[sizes.added]\nsize = 3\n\n\
            [looks.mine]\naccent = \"red\"\nfont = \"New\"\n\n[looks.changed]\naccent = \"green\"\n\n[looks.added]\naccent = \"red\"\n";
        let wanted = BY_HAND
            .replacen("mine = false", "mine = true", 1)
            .replacen("size = 1", "size = 9", 1)
            .replacen("red", "blue", 1);
        let wanted = Maps::read(&wanted).unwrap().value;
        for by_reload in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("config.toml");
            fs::write(&path, FILE).unwrap();
            let form = form::<Maps>(&path, cx);
            set(&form, "flags.mine", Value::Bool(true), cx);
            set(&form, "sizes.mine.size", Value::Int(9), cx);
            set(&form, "looks.mine.accent", text("blue"), cx);
            fs::write(&path, BY_HAND).unwrap();
            if by_reload {
                let now = Maps::read(BY_HAND).unwrap().value.to_value();
                form.update(cx, |form, cx| form.reload(now, cx));
            }
            assert_eq!(save(&form, cx), Status::Idle);
            let saved = Maps::read(&read(&path)).unwrap().value;
            assert_eq!(saved, wanted, "by reload: {by_reload}");
        }
    }

    /// The form never had the font, so it isn't the form's to take out.
    #[gpui_kit::test]
    fn a_table_written_as_a_whole_keeps_what_is_new_in_the_file(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "[look]\naccent = \"red\"\n").unwrap();
        let form = form::<Themed>(&path, cx);
        let whole = Value::Table(vec![("accent".into(), text("blue"))]);
        set(&form, "look", whole, cx);
        fs::write(&path, "[look]\nfont = \"New\"\n").unwrap();
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(get(&form, "look.accent", cx), Some(text("blue")));
        assert_eq!(get(&form, "look.font", cx), Some(text("New")));
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Maybe {
        look: Option<Look>,
        item: Option<Item>,
        login: Option<Config>,
    }

    impl ConfigFile for Maybe {}

    /// A change made the table, and a reset takes it away again. The user reset one field, not the table.
    #[gpui_kit::test]
    fn a_reset_that_empties_a_table_keeps_a_hand_edit_in_it(cx: &mut TestAppContext) {
        for by_reload in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("config.toml");
            let form = form::<Maybe>(&path, cx);
            set(&form, "look.accent", text("blue"), cx);
            set(&form, "login.delay", Value::Int(9), cx);
            set(&form, "item.size", Value::Int(9), cx);
            assert_eq!(save(&form, cx), Status::Idle);
            form.update(cx, |form, cx| {
                for path in ["look.accent", "login.delay", "item.size"] {
                    form.reset(&key_path(path), cx);
                }
            });
            assert_eq!(get(&form, "look", cx), None);
            let mut now = Maybe::read(&read(&path)).unwrap().value;
            now.look.as_mut().unwrap().font = Some("New".to_owned());
            now.login.as_mut().unwrap().enabled = true;
            let by_hand = now.to_value();
            let written = {
                let store = FileStore::<Maybe>::open("test", &path).unwrap();
                let other = cx.new(|_| Form::new(store));
                set(&other, "look.font", text("New"), cx);
                set(&other, "login.enabled", Value::Bool(true), cx);
                save(&other, cx)
            };
            assert_eq!(written, Status::Idle);
            if by_reload {
                form.update(cx, |form, cx| form.reload(by_hand, cx));
            }
            assert_eq!(save(&form, cx), Status::Idle);
            let wanted = Maybe {
                look: Some(Look {
                    accent: None,
                    font: Some("New".to_owned()),
                }),
                // Nobody else changed it.
                item: None,
                login: Some(Config {
                    enabled: true,
                    ..Config::default()
                }),
            };
            let saved = Maybe::read(&read(&path)).unwrap().value;
            assert_eq!(saved, wanted, "by reload: {by_reload}");
        }
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(tag = "type")]
    enum Action {
        Open { app: String, name: String },
        Play { name: String, sound: String },
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Acting {
        action: Option<Action>,
        delay: i64,
    }

    impl ConfigFile for Acting {}

    #[gpui_kit::test]
    fn another_kind_of_a_single_table_is_saved(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        let file = |delay| {
            format!(
                "delay = {delay}\n\n# Why.\n[action]\ntype = \"open\" # tag\napp = \"a\"\nname = \"n\" # name\n"
            )
        };
        fs::write(&path, file(1)).unwrap();
        let form = form::<Acting>(&path, cx);
        let play = Action::Play {
            name: "n".to_owned(),
            sound: "s".to_owned(),
        };
        set(&form, "action", play.to_value(), cx);
        // By hand meanwhile.
        fs::write(&path, file(2)).unwrap();
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(
            read(&path),
            "delay = 2\n\n# Why.\n[action]\ntype = \"play\" # tag\nname = \"n\" # name\nsound = \"s\"\n"
        );
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Limits {
        #[file(default = 0)]
        low: i64,
        #[file(default = 9)]
        high: i64,
    }

    /// Both have to fit each other.
    #[derive(Clone, Debug, PartialEq)]
    struct Checked(Limits);

    impl Default for Checked {
        fn default() -> Self {
            Checked(Limits { low: 0, high: 9 })
        }
    }

    impl FileType for Checked {
        fn shape() -> Shape {
            Limits::shape()
        }

        fn to_value(&self) -> Value {
            self.0.to_value()
        }

        fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
            let limits = Limits::from_node(node, cx)?;
            if limits.low > limits.high {
                cx.error(&node.span, "`low` is above `high`");
                return None;
            }
            Some(Checked(limits))
        }
    }

    impl ConfigFile for Checked {}

    #[gpui_kit::test]
    fn a_merge_that_is_not_valid_changes_nothing(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "low = 1\nhigh = 5\n").unwrap();
        let form = form::<Checked>(&path, cx);
        set(&form, "low", Value::Int(4), cx);
        let by_hand = "low = 1\nhigh = 2 # less\n";
        fs::write(&path, by_hand).unwrap();
        let message = format!("{UNMERGEABLE}: `low` is above `high`");
        assert_eq!(save(&form, cx), Status::Failed(message.into()));
        assert_eq!(read(&path), by_hand);
        assert_eq!(get(&form, "low", cx), Some(Value::Int(4)));
        assert_eq!(get(&form, "high", cx), Some(Value::Int(5)));
        // With one that fits it goes.
        set(&form, "low", Value::Int(2), cx);
        assert_eq!(save(&form, cx), Status::Idle);
        assert_eq!(read(&path), "low = 2\nhigh = 2 # less\n");
    }

    #[gpui_kit::test]
    fn a_secret_is_not_written(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        let form = form::<Login>(&path, cx);
        set(&form, "host", text("here"), cx);
        assert_eq!(save(&form, cx), Status::Idle);
        let saved = read(&path);
        assert!(
            saved.contains("here") && !saved.contains("token"),
            "{saved}"
        );
    }

    #[gpui_kit::test]
    fn a_pkl_file_is_read_only(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.pkl");
        fs::write(&path, "version = 1\ndelay = 2\n").unwrap();
        let form = form::<Config>(&path, cx);
        form.read_with(cx, |form, _| assert_eq!(form.read_only(), Some(PKL)));
    }
}
