//! `files`: [`OpenFile::save_value`], as a settings page uses it: by field, onto a file changed by hand meanwhile.

#![cfg(feature = "files")]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use beals_config::{
    ConfigFile, Entry, FileType, KeyRule, MapOptions, MergeRules, Mode, Node, OpenError, OpenFile,
    PatchError, ReadCx, ReadOnly, SaveError, SavedFile, Shape, Value, read_map,
};
use beals_files::{MemoryFs, Op, RealFs, TestFs};

const LENIENT: Mode = Mode::Lenient { on_problem: None };

/// A daemon moves its open files to another thread.
const _: () = {
    const fn is_send_and_sync<T: Send + Sync>() {}
    is_send_and_sync::<OpenFile<Config, RealFs>>();
    is_send_and_sync::<OpenFile<Config, MemoryFs>>();
};

/// An open file, and what the user made of its values.
struct Page<T> {
    _tmp: tempfile::TempDir,
    fs: TestFs,
    path: PathBuf,
    file: OpenFile<T, TestFs>,
    base: Value,
    draft: Value,
}

impl<T: ConfigFile> Page<T> {
    fn open(text: &str) -> Self {
        Self::with_mode(text, Mode::Strict)
    }

    fn with_mode(text: &str, mode: Mode<'static>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("app").join("config.toml");
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let fs = TestFs::new();
        let file = OpenFile::<T, _>::open(fs.clone(), &path, mode).unwrap();
        let file = file.rules(MergeRules {
            by_field: true,
            ..MergeRules::default()
        });
        let base = file.value().to_value();
        Page {
            _tmp: tmp,
            fs,
            path,
            file,
            draft: base.clone(),
            base,
        }
    }

    fn set(&mut self, path: &str, value: Value) {
        let mut at = &mut self.draft;
        for key in path.split('.') {
            let Value::Table(entries) = at else {
                panic!("{path} isn't in a table")
            };
            let index = entries.iter().position(|(name, _)| name == key);
            let index = index.unwrap_or_else(|| {
                entries.push((key.to_owned(), Value::Table(Vec::new())));
                entries.len() - 1
            });
            at = &mut entries[index].1;
        }
        *at = value;
    }

    fn by_hand(&self, text: &str) {
        fs::write(&self.path, text).unwrap();
    }

    /// Changes the file by hand just before a save replaces it.
    fn in_the_save(&self, text: String) {
        let path = self.path.clone();
        self.fs.before(Op::Replace, &self.path, move || {
            fs::write(path, text).unwrap();
        });
    }

    fn save(&mut self) -> Result<SavedFile<T>, SaveError> {
        self.file.save_value(&self.base, &self.draft)
    }

    fn text(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }
}

fn text(value: &str) -> Value {
    Value::Str(value.into())
}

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

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Item {
    size: i64,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct List {
    name: String,
    items: Vec<Entry<Item>>,
}

impl ConfigFile for List {}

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

// ---- Opening ----

#[test]
fn a_broken_file_does_not_open() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.toml");
    let error = |content: &str| {
        fs::write(&path, content).unwrap();
        let Err(error) = OpenFile::<Config, _>::open(TestFs::new(), &path, Mode::Strict) else {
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

// ---- The base, and what is new in the file ----

/// The draft was made from what a reload brought, which this file never read.
#[test]
fn a_change_back_to_the_value_read_last_is_saved() {
    let mut page = Page::<Config>::open("version = 1\ndelay = 1\n");
    page.by_hand("version = 1\ndelay = 2\n");
    page.base = Config {
        delay: 2,
        ..Config::default()
    }
    .to_value();
    assert_eq!(page.file.value().to_value(), page.draft);
    page.save().unwrap();
    assert_eq!(page.text(), "version = 1\ndelay = 1\n");
}

#[test]
fn a_value_migrated_after_opening_is_a_draft() {
    let mut page = Page::<Config>::open("version = 1\ndelay = 1\n");
    let base = page.file.value().clone();
    let migrated = Config {
        delay: 1000,
        ..base.clone()
    };
    page.by_hand("version = 1\ndelay = 1\nenabled = true\n");
    page.file.save(&base, &migrated).unwrap();
    assert_eq!(page.text(), "version = 1\ndelay = 1000\nenabled = true\n");

    // As the base it says that the file has it already, so what the file has instead is a hand edit.
    page.by_hand("version = 1\ndelay = 1\n");
    let titled = Config {
        title: "x".to_owned(),
        ..migrated.clone()
    };
    page.file.save(&migrated, &titled).unwrap();
    assert_eq!(page.text(), "version = 1\ndelay = 1\ntitle = \"x\"\n");
}

/// Its fields are all optional, so without `by_field` the table is one value.
#[test]
fn an_edit_of_one_field_keeps_the_others_hand_edit() {
    fn check<T: ConfigFile>(table: &str, accent: &str) {
        let file = |font: &str| format!("{table}accent = \"red\"\nfont = \"{font}\"\n");
        for in_the_save in [false, true] {
            let mut page = Page::<T>::open(&file("Old"));
            page.set(accent, text("blue"));
            if in_the_save {
                page.in_the_save(file("New"));
            } else {
                page.by_hand(&file("New"));
            }
            let saved = page.save().unwrap();
            assert_eq!(page.text(), file("New").replace("red", "blue"));
            assert_eq!(saved.notes, []);
            assert!(saved.value == *page.file.value());
        }
    }
    check::<Look>("", "accent");
    check::<Themed>("[look]\n", "look.accent");
}

#[test]
fn a_save_of_the_type_itself_uses_the_same_rules() {
    let file = |font: &str| format!("[look]\naccent = \"red\"\nfont = \"{font}\"\n");
    let mut page = Page::<Themed>::open(&file("Old"));
    let base = page.file.value().clone();
    let mut draft = base.clone();
    draft.look.accent = Some("blue".to_owned());
    page.by_hand(&file("New"));
    page.file.save(&base, &draft).unwrap();
    assert_eq!(page.text(), file("New").replace("red", "blue"));
}

/// The draft never had the font, so it isn't the draft's to take out.
#[test]
fn a_table_written_as_a_whole_keeps_what_is_new_in_the_file() {
    let mut page = Page::<Themed>::open("[look]\naccent = \"red\"\n");
    page.set("look", Value::Table(vec![("accent".into(), text("blue"))]));
    page.by_hand("[look]\nfont = \"New\"\n");
    let look = page.save().unwrap().value.look;
    assert_eq!(look.accent.as_deref(), Some("blue"));
    assert_eq!(look.font.as_deref(), Some("New"));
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
#[test]
fn an_edit_of_one_entry_keeps_the_hand_edits_of_the_others() {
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
    let mut page = Page::<Maps>::open(FILE);
    page.set("flags.mine", Value::Bool(true));
    page.set("sizes.mine.size", Value::Int(9));
    page.set("looks.mine.accent", text("blue"));
    page.by_hand(BY_HAND);
    page.save().unwrap();
    let saved = Maps::read(&page.text()).unwrap().value;
    assert_eq!(saved, Maps::read(&wanted).unwrap().value);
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

#[test]
fn another_kind_of_a_single_table_is_saved() {
    let file = |delay| {
        format!(
            "delay = {delay}\n\n# Why.\n[action]\ntype = \"open\" # tag\napp = \"a\"\nname = \"n\" # name\n"
        )
    };
    let mut page = Page::<Acting>::open(&file(1));
    let play = Action::Play {
        name: "n".to_owned(),
        sound: "s".to_owned(),
    };
    page.set("action", play.to_value());
    page.by_hand(&file(2));
    page.save().unwrap();
    assert_eq!(
        page.text(),
        "delay = 2\n\n# Why.\n[action]\ntype = \"play\" # tag\nname = \"n\" # name\nsound = \"s\"\n"
    );
}

// ---- What a save refuses ----

#[test]
fn a_file_that_keeps_changing_is_busy_and_never_overwritten() {
    let mut page = Page::<Config>::open("version = 1\n");
    page.set("title", text("x"));
    let by_hand = |delay| format!("version = 1\ndelay = {delay}\n");
    for delay in 1..=3 {
        page.in_the_save(by_hand(delay));
    }
    let result = page.save();
    assert!(matches!(result, Err(SaveError::Busy)), "{result:?}");
    assert_eq!(page.text(), by_hand(3));
    // Now it has stopped.
    let saved = page.save().unwrap().value;
    assert_eq!((saved.delay, &*saved.title), (3, "x"));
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

#[test]
fn a_draft_that_does_not_fit_the_file_or_itself_says_why() {
    let by_hand = "low = 1\nhigh = 2 # less\n";
    let mut page = Page::<Checked>::open("low = 1\nhigh = 5\n");
    let base = page.file.value().clone();
    page.set("low", Value::Int(4));
    page.by_hand(by_hand);
    let draft = Checked(Limits { low: 4, high: 5 });
    for result in [page.save(), page.file.save(&base, &draft)] {
        let Err(SaveError::Unmergeable(errors)) = result else {
            panic!("{result:?}")
        };
        assert_eq!(errors[0].message, "`low` is above `high`");
    }

    page.set("low", Value::Int(7));
    let Err(SaveError::Invalid(errors)) = page.save() else {
        panic!("saved")
    };
    assert_eq!(errors, page.file.check(&page.draft));
    assert_eq!(errors[0].message, "`low` is above `high`");
    assert_eq!(page.text(), by_hand);
}

// ---- A file that is gone or not there yet ----

#[test]
fn the_first_save_makes_the_folder_and_file() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("a").join("b").join("config.toml");
    let file = OpenFile::<Config, _>::open(TestFs::new(), &path, Mode::Strict).unwrap();
    let mut file = file.private().make_folder();
    assert!(!tmp.path().join("a").exists());
    let base = file.value().to_value();
    let draft = Config {
        delay: 9,
        ..Config::default()
    };
    file.save_value(&base, &draft.to_value()).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(Config::read(&text).unwrap().value, draft);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(path.parent().unwrap()), 0o700);
        assert_eq!(mode(&path), 0o600);
    }
}

/// The user may have mistyped it, or its drive isn't there.
#[test]
fn a_missing_folder_is_an_error_unless_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("a").join("config.toml");
    let mut file = OpenFile::<Config, _>::open(TestFs::new(), &path, Mode::Strict).unwrap();
    let base = file.value().clone();
    let result = file.save(&base, &base);
    let Err(SaveError::Io(error)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(!tmp.path().join("a").exists());
}

#[test]
fn a_file_deleted_with_its_folder_is_made_again_without_its_problems() {
    let start = "version = 1\nenabled = true\ndelay = \"soon\"\n";
    let mut page = Page::<Config>::with_mode(start, LENIENT);
    assert_eq!(page.file.problems().len(), 1);
    page.file = page.file.make_folder();
    page.set("title", text("x"));
    fs::remove_dir_all(page.path.parent().unwrap()).unwrap();
    page.save().unwrap();
    let wanted = Config {
        delay: 5,
        enabled: true,
        title: "x".to_owned(),
    };
    assert_eq!(Config::read(&page.text()).unwrap().value, wanted);
    assert_eq!(page.file.problems(), []);
}

// ---- What can't be read ----

#[test]
fn a_bad_field_is_left_until_it_is_fixed_by_hand() {
    let mut page = Page::<Config>::with_mode("version = 1\ndelay = \"soon\"\n", LENIENT);
    page.set("title", text("x"));
    let saved = page.save().unwrap();
    assert_eq!(saved.untouched.len(), 1);
    let left = "version = 1\ndelay = \"soon\"\ntitle = \"x\"\n";
    assert_eq!(page.text(), left);

    page.base = page.draft.clone();
    page.set("delay", Value::Int(9));
    let result = page.save();
    let is_refused = matches!(result, Err(SaveError::Patch(PatchError::Mismatch)));
    assert!(is_refused, "{result:?}");
    assert_eq!(page.text(), left);
    assert_eq!(page.file.problems().len(), 1);

    page.by_hand(&left.replace("\"soon\"", "7"));
    page.save().unwrap();
    assert_eq!(page.text(), left.replace("\"soon\"", "9"));
    assert_eq!(page.file.problems(), []);
}

/// The type itself can hold such an item, a value can't.
#[test]
fn a_file_with_an_item_that_cannot_be_read_is_only_saved_from_the_type() {
    let by_hand = "name = \"a\"\nitems = [{ size = 1 }, \"big\"]\n";
    let mut page = Page::<List>::with_mode("name = \"a\"\nitems = [{ size = 1 }]\n", LENIENT);
    assert_eq!(page.file.read_only(), None);
    page.set("items", Value::List(Vec::new()));
    page.by_hand(by_hand);
    let result = page.save();
    let is_refused = matches!(result, Err(SaveError::ReadOnly(ReadOnly::RawItem)));
    assert!(is_refused, "{result:?}");
    assert_eq!(page.file.read_only(), Some(ReadOnly::RawItem));
    assert_eq!(page.text(), by_hand);

    let base = page.file.value().clone();
    let mut draft = base.clone();
    draft.name = "b".to_owned();
    page.file.save(&base, &draft).unwrap();
    assert_eq!(page.text(), by_hand.replace("\"a\"", "\"b\""));

    page.by_hand("items = []\n");
    page.file.reload().unwrap();
    assert_eq!(page.file.read_only(), None);
}
