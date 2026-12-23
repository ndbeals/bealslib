//! Where a form's values come from and go to.

use std::path::PathBuf;
use std::{fmt, io};

use beals_config::{
    ConfigFile, Diagnostic, KeyPath, Mode, Node, Parsed, PatchError, ReadCx, SaveError, Severity,
    Shape, Value, changed_paths,
};
use beals_files::{Fs, RealFs};
use gpui_kit::{App, Task};

use super::Problem;
use super::form::note_text;

const PKL: &str = "a .pkl file is only changed by hand";
const RAW_ITEM: &str = "the file has an item that can't be read; fix it by hand first";
const BY_HAND: &str = "fix this in the file by hand";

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
    /// The file as it was last read or written. `None`: there was none.
    bytes: Option<Vec<u8>>,
    lenient: bool,
    private: bool,
    /// What was wrong with the file when it was opened.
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
        let is_pkl = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pkl"));
        let read_only = if is_pkl {
            Some(PKL.to_owned())
        } else {
            // A raw item can't be made from a `Value` again.
            (lenient && T::check(&value).is_err()).then(|| RAW_ITEM.to_owned())
        };
        Ok(FileStore {
            fs,
            path,
            value,
            bytes: loaded.bytes,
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

    fn write(&mut self, saved: &Value, draft: &Value) -> Result<Stored, Failure> {
        // The merge's base is `saved`, not `self.value`: after a reload they differ.
        let (base, new) = (read_back::<T>(saved)?, read_back::<T>(draft)?);
        let failed = |error| self.failure(error, saved, draft);
        let io_failed = |error| failed(SaveError::Io(error));
        if let Some(folder) = self
            .path
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            self.fs
                .create_dir(folder, self.private)
                .map_err(io_failed)?;
        }
        // `save` patches `seen` before it looks at the file, and that can fail for a file that was fixed by hand
        // since. So bytes that are out of date aren't passed: it then merges with what is there.
        let now = self.fs.read(&self.path).map_err(io_failed)?;
        let seen = self
            .bytes
            .as_deref()
            .filter(|&bytes| now.as_deref() == Some(bytes));
        let mode = mode(self.lenient);
        let file = beals_config::save(&self.fs, &self.path, &base, &new, seen, &mode, self.private)
            .map_err(failed)?;
        let stored = Stored {
            value: file.value.to_value(),
            notes: file.notes.iter().map(note_text).collect(),
        };
        self.value = file.value;
        self.bytes = Some(file.bytes);
        Ok(stored)
    }

    /// Why a save failed, for the user. Never with the file's text in it.
    fn failure(&self, error: SaveError, saved: &Value, draft: &Value) -> Failure {
        let mut problems = Vec::new();
        let message = match error {
            SaveError::Io(error) => format!("couldn't write the file: {error}"),
            SaveError::Busy => "the file keeps changing; try again".to_owned(),
            SaveError::ReadOnly => PKL.to_owned(),
            SaveError::Unmergeable => {
                "the file was changed by hand in a way that can't be merged".to_owned()
            }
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
                        path: warning.path.clone(),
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
        let warnings = self.warnings.iter().cloned();
        errors
            .chain(warnings.map(|warning| problem(warning, false)))
            .collect()
    }

    fn read_only(&self) -> Option<String> {
        self.read_only.clone()
    }

    fn save(&mut self, saved: &Value, draft: &Value, _: &mut App) -> Task<Result<Stored, Failure>> {
        // Right here: config files are small.
        Task::ready(self.write(saved, draft))
    }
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
    use std::fmt;
    use std::fs;
    use std::path::Path;

    use beals_config::{ConfigFile, Entry, FileType, StrCheck, Value};
    use gpui_kit::{AppContext, Entity, TestAppContext};

    use super::{BY_HAND, FileStore, OpenError, PKL, RAW_ITEM};
    use crate::settings::{Form, SaveMode, Status, key_path};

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
