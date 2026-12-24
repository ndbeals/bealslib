//! Where a form's values come from and go to.

use std::path::PathBuf;

pub use beals_config::OpenError;
use beals_config::{
    ConfigFile, Diagnostic, KeyPath, Mode, OpenFile, PatchError, ReadOnly, SaveError, Seg, Shape,
    Value, changed_paths,
};
use beals_files::{Fs, RealFs};
use gpui_kit::{App, Task};

use super::Problem;
use super::form::{RULES, note_text};

const PKL: &str = "a .pkl file is only changed by hand";
const UNMERGEABLE: &str = "the file was changed by hand in a way that can't be merged";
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
    file: OpenFile<T, F>,
}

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
        let mode = if lenient {
            Mode::Lenient { on_problem: None }
        } else {
            Mode::Strict
        };
        let file = OpenFile::open(fs, path, mode)?.make_folder().rules(RULES);
        Ok(FileStore { file })
    }

    /// Only the user can read the file.
    #[must_use]
    pub fn private(self) -> Self {
        FileStore {
            file: self.file.private(),
        }
    }

    fn write(&mut self, saved: &Value, draft: &Value) -> Result<Stored, Failure> {
        let file = self.file.save_value(saved, draft);
        let file = file.map_err(|error| self.failure(error, saved, draft))?;
        Ok(Stored {
            value: file.value.to_value(),
            notes: file.notes.iter().map(note_text).collect(),
        })
    }

    /// Why a save failed, for the user. Never with the file's text in it.
    fn failure(&self, error: SaveError, saved: &Value, draft: &Value) -> Failure {
        let mut problems = Vec::new();
        let message = match error {
            SaveError::Io(error) => format!("couldn't write the file: {error}"),
            SaveError::Busy => "the file keeps changing; try again".to_owned(),
            SaveError::ReadOnly(reason) => read_only_text(reason).to_owned(),
            SaveError::Invalid(errors) => {
                problems = errors.into_iter().map(|e| problem(e, true)).collect();
                "some settings can't be read back".to_owned()
            }
            SaveError::Unmergeable(errors) => {
                let error = errors.first().map_or("", |error| &error.message);
                format!("{UNMERGEABLE}: {error}")
            }
            SaveError::Patch(PatchError::Mismatch)
                if matches!(self.file.mode(), Mode::Lenient { .. }) =>
            {
                let changed = changed_paths(saved, draft, &T::shape());
                let is_changed = |path: &KeyPath| {
                    let mut changed = changed.iter();
                    changed
                        .any(|other| path.0.starts_with(&other.0) || other.0.starts_with(&path.0))
                };
                let bad = self
                    .file
                    .problems()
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
            SaveError::Patch(PatchError::Unreadable(diagnostics)) => {
                OpenError::Bad(diagnostics).to_string()
            }
            SaveError::Patch(PatchError::Layout { line }) => {
                format!("line {line} is laid out in a way that can't be edited; change it by hand")
            }
        };
        Failure { message, problems }
    }
}

impl<T: ConfigFile + 'static, F: Fs> Store for FileStore<T, F> {
    fn value(&self) -> Value {
        self.file.value().to_value()
    }

    fn shape(&self) -> Shape {
        T::shape()
    }

    fn check(&self, draft: &Value) -> Vec<Problem> {
        // A form keeps the first problem of each path, so those that block come first.
        let errors = self
            .file
            .check(draft)
            .into_iter()
            .map(|error| problem(error, true));
        let warnings = self.file.problems().iter().cloned().map(on_the_list);
        errors
            .chain(warnings.map(|warning| problem(warning, false)))
            .collect()
    }

    fn read_only(&self) -> Option<String> {
        let reason = self.file.read_only()?;
        Some(read_only_text(reason).to_owned())
    }

    fn reloaded(&mut self) {
        // What was wrong with the file may be fixed by now, or new. If it can't be read, a save says so.
        let _ = self.file.reload();
    }

    fn save(&mut self, saved: &Value, draft: &Value, _: &mut App) -> Task<Result<Stored, Failure>> {
        // Right here: config files are small.
        Task::ready(self.write(saved, draft))
    }
}

fn read_only_text(reason: ReadOnly) -> &'static str {
    match reason {
        ReadOnly::Pkl => PKL,
        ReadOnly::RawItem => RAW_ITEM,
    }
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

#[cfg(test)]
mod tests {
    use std::fmt;
    use std::fs;
    use std::path::Path;

    use beals_config::{ConfigFile, Entry, FileType, Node, ReadCx, Shape, StrCheck, Value};
    use gpui_kit::{AppContext, Entity, TestAppContext};

    use super::{BY_HAND, FileStore, PKL, RAW_ITEM, UNMERGEABLE};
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
    fn a_warning_goes_with_the_reload_of_a_fixed_file(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.toml");
        fs::write(&path, "version = 1\ndelay = \"soon\"\n").unwrap();
        let store = FileStore::<Config>::lenient("test", &path).unwrap();
        let form = cx.new(|_| Form::new(store));
        assert!(form.read_with(cx, |form, _| !form.problems().is_empty()));
        fs::write(&path, "version = 1\ndelay = 5\n").unwrap();
        // The value is the same: a bad field has its default.
        let value = Config::default().to_value();
        form.update(cx, |form, cx| form.reload(value, cx));
        assert!(form.read_with(cx, |form, _| form.problems().is_empty()));
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Look {
        accent: Option<String>,
        font: Option<String>,
    }

    impl ConfigFile for Look {}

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
