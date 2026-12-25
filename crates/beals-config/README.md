# beals-config

Comment-preserving TOML settings. A type says what its file looks like (its *shape*); the crate
then reads the file with line-numbered problems, patches it without touching anything you didn't
change, merges hand edits with the program's own, and can describe the shape as a JSON Schema.

Features, all off by default: `json-schema` (`schema_for`), `files` (`load` and `OpenFile`),
`regex` and `regress` (the two pattern dialects), `pkl` (reading `.pkl` files), `testing` (random files, with `proptest`). The examples here need `json-schema` and
`files`, so they are only compiled as doc tests with those on.

## Declaring a settings type

Derive `FileType` and implement `ConfigFile`. Field docs become descriptions, the type's
`Default` gives each field's default, and `#[file(..)]` sets ranges and the rest.

```rust
use beals_config::{ConfigFile, FileType};

#[derive(Clone, Debug, PartialEq, FileType)]
pub struct Settings {
    /// How long to wait before showing the window.
    #[file(range = 0..=5000)]
    pub delay_ms: u32,
    /// Whether the window shows at all.
    pub enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { delay_ms: 150, enabled: true }
    }
}

impl ConfigFile for Settings {
    /// Files start with `version = 1`; newer ones are refused.
    const VERSION: Option<i64> = Some(1);
    /// Named in that error: "this file is from a newer version of MyApp: …".
    const PROGRAM: &'static str = "MyApp";
}
```

A type that parses itself from a string, such as an id, takes one line:
`string_type!(ProfileId, StrCheck::ID, |text| ProfileId::new(text).ok());`. The `StrCheck` gives the
error's text, and the type's `Display` gives what's written. Only the `StrCheck` reaches the shape, so a
value that only the parser refuses passes `check_field` and the JSON Schema and fails on reading:
make the check refuse everything the parser does.

## Types from another crate

An app can keep its domain types in a core crate that doesn't depend on beals-config. Its config
crate describes them: the orphan rule forbids `impl FileType for Dpi` there, but allows
`impl FileType<MyApp> for Dpi` when `MyApp` is a type of the config crate. `FileType`,
`FileFields`, `Values` and `FieldKind` take that marker as a second parameter that defaults to
`()`, so code for local types never names it. Declare the marker once, and add `in MyApp` to the
macros (or write `impl FileType<MyApp> for ..` by hand, as for a local type):

```rust
use app_core::{Dpi, Icon};
use beals_config::{ConfigFile, FileType, file_enum, file_struct};

pub struct MyApp;

file_enum!(Icon in MyApp { Material => "material", Lucide => "lucide" });
file_struct!(Dpi in MyApp, default = Dpi::default(), { shift in 0..=100 });

// A whole file is a local type: a struct of your own, with the foreign one as a field.
#[derive(Clone, Debug, PartialEq, Default, FileType)]
pub struct SettingsFile {
    pub icon: Icon,
    #[file(flatten)]
    pub dpi: Dpi,
}

impl ConfigFile for SettingsFile {}

let parsed = SettingsFile::read("icon = \"lucide\"\nshift = 7\n").unwrap();
assert_eq!(parsed.value, SettingsFile { icon: Icon::Lucide, dpi: Dpi { shift: 7 } });
```

- **A field's marker is inferred**, so a type can mix fields with and without one. A derived
  struct, a list, an `Entry`, an `Option`, `flatten` and `#[file(values = ..)]` all take foreign
  types. The built-in types (numbers, `bool`, `String`, `Sides`) only have the `()` marker.
- **`ConfigFile`, `load`, `OpenFile`, `patch`, `rebase` and `schema_for` have no marker**, so a whole
  file is a local struct, as above, or a newtype, `struct SettingsFile(pub Settings);`, which is its
  one field flattened. Its type description, labels and unknown-key setting are that struct's.
- **An app has one marker.** Using a type that is described with two markers is `E0283` ("type
  annotations needed"), which lists both impls: remove one.
- **A map or another wrapper kind of your own** (an `impl FieldKind<..> for Map`) takes foreign
  items only if it is generic over the marker: `impl<C, V: FileType<C>> FieldKind<BTreeMap<String, V>, C> for Map`.
- **A foreign type nobody described**, or one used as a whole file, is `E0277` with a note that shows
  the fix.
- **With `json-schema`**, descriptions come from the core crate's doc comments, so its types derive
  `JsonSchema`, and every type, field and variant has a doc comment (`file_struct!` and
  `file_enum!` panic when the schema is built if one doesn't).

## A key that decides what the rest of the file allows

In a file where `model = "small"` at the top says which controls exist further down, the file is a
`Shape::Tagged` on `model`, and the nested types are described once for each model: generically, over a
marker (the `C` of `FileType<C>`, above) that names the model. The Rust types stay the same for all
models. `MapOptions::all_keys` lists what a map allows, so that an editor with the JSON Schema flags
the rest:

```rust
use std::collections::BTreeMap;
use std::marker::PhantomData;

use beals_config::{
    ConfigFile, FileType, KeyRule, MapOptions, Node, ReadCx, Shape, TableShape, Value,
    read_choice, read_map_with, read_table, schema_for,
};

trait Model: 'static {
    fn controls() -> Vec<String>;
}
struct Small;
struct Tall;
/// Every model's controls, to read the rest of a file whose `model` is wrong.
struct AnyModel;
impl Model for Small { fn controls() -> Vec<String> { vec!["k1".into(), "k2".into()] } }
impl Model for Tall { fn controls() -> Vec<String> { vec!["k1".into(), "s1".into()] } }
impl Model for AnyModel { fn controls() -> Vec<String> { [Small::controls(), Tall::controls()].concat() } }

/// The marker.
struct On<M>(PhantomData<M>);

/// The level of each control: one type for all models.
#[derive(Clone, Debug, Default, PartialEq)]
struct Levels(BTreeMap<String, u8>);

fn options<M: Model>() -> MapOptions {
    MapOptions { all_keys: Some(M::controls), ..MapOptions::default() }
}

impl<M: Model> FileType<On<M>> for Levels {
    fn shape() -> Shape {
        fn shape<M: Model>() -> Shape {
            Shape::Map {
                keys: KeyRule { rule: "a control of this model", ..KeyRule::ANY },
                value: Box::new(u8::shape()),
                options: options::<M>(),
            }
        }
        // One name: the schema has `Levels` and `Levels_2`.
        Shape::Named("Levels", shape::<M>)
    }
    fn to_value(&self) -> Value {
        Value::Table(self.0.iter().map(|(key, level)| (key.clone(), level.to_value())).collect())
    }
    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        let entry = |key: &beals_config::NodeKey, node: &Node, cx: &mut ReadCx| {
            Some((key.name.clone(), u8::from_node(node, cx)?))
        };
        let entries = read_map_with(node, cx, options::<M>(), entry)?;
        Some(Levels(entries.into_iter().collect()))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct GadgetFile { is_tall: bool, levels: Levels }

fn variant<M: Model>(name: &'static str) -> (&'static str, TableShape) {
    let levels = beals_config::Field {
        name: "levels",
        doc: String::new(),
        shape: <Levels as FileType<On<M>>>::shape(),
        presence: beals_config::Presence::Default(Value::Table(Vec::new())),
        labels: beals_config::Labels::default(),
        layout: beals_config::Layout::Auto,
    };
    TableShape::variant("model", name, "Which gadget this is.", vec![levels])
}

impl FileType for GadgetFile {
    fn shape() -> Shape {
        let variants = vec![variant::<Small>("small"), variant::<Tall>("tall")];
        Shape::Tagged { tag: "model", variants }
    }
    fn to_value(&self) -> Value {
        let model = if self.is_tall { "tall" } else { "small" };
        let levels = FileType::<On<AnyModel>>::to_value(&self.levels);
        Value::Table(vec![
            ("model".into(), Value::Str(model.into())),
            ("levels".into(), levels),
        ])
    }
    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let choices = [("small", false), ("tall", true)];
            let is_tall = table.required("model", cx, |node, cx| read_choice(node, cx, choices));
            let read = match is_tall {
                Some(false) => <Levels as FileType<On<Small>>>::from_node,
                Some(true) => <Levels as FileType<On<Tall>>>::from_node,
                // Reported already. The file's other mistakes still are.
                None => <Levels as FileType<On<AnyModel>>>::from_node,
            };
            let levels = table.optional("levels", cx, read);
            Some(GadgetFile { is_tall: is_tall?, levels: levels?.unwrap_or_default() })
        })
    }
}

impl ConfigFile for GadgetFile {}

assert!(GadgetFile::read("model = \"tall\"\nlevels = { s1 = 3 }\n").is_ok());
let errors = GadgetFile::read("model = \"small\"\nlevels = { s1 = 3 }\n").unwrap_err();
assert_eq!((errors[0].line, errors[0].column), (2, 12));
assert_eq!(errors[0].message, "unknown key; use one of `k1`, `k2`");

let schema = schema_for::<GadgetFile>().to_value();
assert_eq!(schema["$defs"]["Levels"]["additionalProperties"], false);
assert!(schema["$defs"]["Levels_2"]["properties"]["s1"].is_object());
```

- `tests/file_key.rs` has the whole pattern: a list of profiles, keys with shapes of their own
  (`KeyRule::value_for` can be a generic function, `control_shape::<M>`) and references to the keys.
- **A hand edit that changes the key** makes `rebase` a conflict of the whole file: the draft wins, and
  the one note has an empty `path`. An app that doesn't want to undo the edit looks for that note and
  refuses to save.
- **`all_keys` is optional.** Without it, a map's schema only has the rule as text. Each listed key must be
  one that `value_for` allows, or making the schema panics: a test that makes it once is enough. A key
  that `value_for` allows and the list lacks is refused by `read_map_with`, the derive, the merge and
  `check_field`. Only a reader that uses the bare `read_map` can disagree with it.
- **In the derive** it is `#[file(all_keys = path)]`, with a `fn() -> Vec<String>`, on a map field.

## Where a tagged item's tag goes

An enum with `#[file(tag = "..")]` writes its tag first. `tag_after` writes it right after another key:

```rust
use beals_config::{ConfigFile, FileType};

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "action", tag_after = "keys", rename_all = "kebab-case")]
pub enum Shortcut {
    Switch { #[file(required)] keys: String },
    ToggleLabel { #[file(required)] keys: String, #[file(required)] label: String },
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
pub struct Settings {
    #[file(rename = "shortcut")]
    pub shortcuts: Vec<Shortcut>,
}

impl ConfigFile for Settings {}

let text = "[[shortcut]]\nkeys = \"Alt+Tab\"\naction = \"switch\"\n";
let mut settings = Settings::read(text).unwrap().value;
settings.shortcuts.push(Shortcut::ToggleLabel { keys: "Alt+L".into(), label: "work".into() });
let added = "\n[[shortcut]]\nkeys = \"Alt+L\"\naction = \"toggle-label\"\nlabel = \"work\"\n";
assert_eq!(settings.patch(text).unwrap(), format!("{text}{added}"));
```

- It holds for new items, and for where a key added to an existing item goes: after the nearest key
  that comes before it in this order. Nothing already in a file moves. Reading takes the tag anywhere.
- If the named field isn't written (it has its default), the tag goes where it would have been.
- Every variant needs that field. One without it is a compile error, or a panic when the shape is first
  made if its fields are another type's.
- A hand-written `Shape::Tagged` says it with `TableShape::tag_after` on each variant.

## An item that becomes another variant

Changing `action = "switch"` to `action = "toggle-label"` makes another kind of item, so by default its block is
deleted and written again, without its comments. An option on the list keeps the block:

```rust
use beals_config::{ConfigFile, FileType};

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "action", tag_after = "keys", rename_all = "kebab-case")]
pub enum Shortcut {
    Switch { #[file(required)] keys: String, all: bool },
    ToggleLabel { #[file(required)] keys: String, #[file(required)] label: String },
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
pub struct Settings {
    #[file(rename = "shortcut", match_by = "keys")]
    pub shortcuts: Vec<Shortcut>,
}

impl ConfigFile for Settings {}

let text = "# Work.\n[[shortcut]]\nkeys = \"Alt+L\" # left\naction = \"switch\" # for now\nall = true\n";
let mut settings = Settings::read(text).unwrap().value;
settings.shortcuts[0] = Shortcut::ToggleLabel { keys: "Alt+L".into(), label: "work".into() };
let edited = "# Work.\n[[shortcut]]\nkeys = \"Alt+L\" # left\naction = \"toggle-label\" # for now\nlabel = \"work\"\n";
assert_eq!(settings.patch(text).unwrap(), edited);
```

- **`match_by = "keys"`**: two items with the same `keys` are the same item, whatever their variant and place, if
  no other old or new item has that value.
- **`edit_variants`** alone, or an item that `match_by` doesn't find: by place, and only if exactly one old and one
  new item are left between two matched ones.
- The tag's value changes where it is. Fields that both variants have stay, with their comments and order. Those of
  the old variant go, and the new one's are added in its order.
- **It's off by default**, because a deleted item and an unrelated new one in its place look the same as a changed
  one: the new one would get the old one's comments.
- A block that can't be edited into the new variant (a part of it can't be read, say) is written again, as without the
  option. One such block does that to every item that changes its variant in the same save.
- A hand-written `Shape::List` says it with `variants: Some(VariantMatch { by: Some("keys") })`.

A tagged table that isn't in a list, or is in a `fixed` one, is always edited like this, without an option: there is no doubt
that it is the same one.

## A new list as `[[blocks]]`

A list that the file doesn't have yet is written in one line if its items have a tag:
`shortcut = [{ keys = "..", action = ".." }]`. With `#[file(blocks)]` on the field it is blocks:

```rust
use beals_config::{ConfigFile, FileType};

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "action", tag_after = "keys")]
pub enum Shortcut {
    Switch { #[file(required)] keys: String },
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
pub struct Settings {
    pub enabled: bool,
    #[file(rename = "shortcut", blocks)]
    pub shortcuts: Vec<Shortcut>,
}

impl ConfigFile for Settings {}

let text = "# Mine.\nenabled = true\n";
let mut settings = Settings::read(text).unwrap().value;
settings.shortcuts.push(Shortcut::Switch { keys: "Alt+Tab".into() });
let added = "\n[[shortcut]]\nkeys = \"Alt+Tab\"\naction = \"switch\"\n";
assert_eq!(settings.patch(text).unwrap(), format!("{text}{added}"));
```

- The first block goes after the other tables that the file has, and comments at the top stay there, also in a file
  that has nothing else.
- A list that is `shortcut = [..]` in the file stays inline, `shortcut = []` too.
- An empty list is `shortcut = []` where that isn't the same as leaving it out (an `Option<Vec<..>>`, say).
- Inside a map's entries and dotted keys, where nothing gets a header of its own, it does nothing (a map's field can
  have `own_section`).
- A hand-written `Field` says it with `layout: Layout::Blocks`.

## A list where a missing item means "as shipped"

A program can ship items of a list (presets, response curves) that the file only has once they're
changed. To the merge, one that's missing would look deleted. `shipped` on the `Shape::List` names them:

```rust
use beals_config::{MergeRules, Shape, Value, merge};

fn curve(id: &str, gain: i64) -> Value {
    Value::Table(vec![("id".into(), Value::Str(id.into())), ("gain".into(), Value::Int(gain))])
}

let shape = Shape::List {
    item: Box::new(Shape::Any),
    id_key: Some("id"),
    kind_key: None,
    fixed: false,
    shipped: Some(|| vec![curve("linear", 1), curve("soft", 2)]),
    variants: None,
};
let (base, draft) = (Value::List(vec![curve("soft", 9)]), Value::List(vec![]));
let current = Value::List(vec![curve("soft", 9), curve("mine", 5)]);
// The draft reset `soft`, and the file got `mine` by hand.
let merged = merge(&base, &draft, &current, &shape, &MergeRules::default());
assert_eq!(merged.value, Value::List(vec![curve("mine", 5)]));
assert!(merged.notes.is_empty());
```

- Each version is merged as if it had every shipped item, those first. So a hand edit of one field of a
  shipped item and the draft's change to another are both kept, and a shipped item that's missing from
  the draft is reset and never reported as deleted. The result leaves out what is as shipped.
- **It's for a field kind of your own** (`#[file(with = ..)]`) that fills in the shipped items when it
  reads and leaves unchanged ones out when it writes: `tests/shipped.rs` has one. The derive has no
  attribute for it, because a plain `Vec` does neither, and would lose the items that the merge leaves out.
- **A file may list an unchanged shipped item**, and it should stay there. The patcher wants every item that
  the file has in the values it compares, so the file's type also overrides
  `ConfigFile::values_to_patch`, as that test does. Without it, saving another change to such a file is
  `PatchError::Layout`.
- The list needs an `id_key` and can't be `fixed`. The first merge, patch, `check_field` or schema that
  gets to such a list panics.

## Reading, strictly and leniently

`ConfigFile::read` is strict: any error fails the read, and every problem comes back with its line
and column. Messages never repeat what the file holds.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
use beals_config::Mode;

let good = Settings::read("version = 1\ndelay_ms = 300\n").unwrap();
assert_eq!(good.value, Settings { delay_ms: 300, enabled: true });

let bad = "version = 1\ndelay_ms = 99999\n";
let problems = Settings::read(bad).unwrap_err();
assert_eq!(problems[0].line, 2);

// Lenient: a bad field with a default takes it, and the problem is a warning.
let lenient = Settings::read_with(bad, &Mode::Lenient { on_problem: None }).unwrap();
assert_eq!(lenient.value.delay_ms, 150);
assert_eq!(lenient.problems.len(), 1);
```

## Patching

`patch` changes a file's text to hold a new value and leaves everything else (comments, order,
line endings, a missing final newline) as it was.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
let text = "version = 1\n# keep me\ndelay_ms = 300\nenabled = true\n";
let mut settings = Settings::read(text).unwrap().value;
settings.delay_ms = 400;

let patched = settings.patch(text).unwrap();
assert_eq!(patched, "version = 1\n# keep me\ndelay_ms = 400\nenabled = true\n");
```

## Merging a template into any TOML file

`patch_from_template` is for a tool that updates a file its user also edits, such as a `mise.toml` made from a
template. There is no shape: `merge` decides the values, and this changes the file's text to hold them.

```rust
use beals_config::{
    Conflicts, Deletions, MergeRules, Node, Shape, Value, merge, patch_from_template,
};

fn value(text: &str) -> Value {
    Node::parse(text).unwrap().to_value()
}

// The template as it was last time, the user's file, and the template now.
let base = "run = [\n  \"a\", # one\n  \"b\",\n]\n";
let file = "run = [\n  \"a\", # one\n  \"b\", # mine\n]\n";
let template = "run = [\n  \"a x\", # first\n  \"b\",\n]\n";

let rules = MergeRules {
    conflicts: Conflicts::KeepCurrent,
    deletions: Deletions::Report,
    ..MergeRules::default()
};
let old = value(file);
let new = merge(&value(base), &value(template), &old, &Shape::Any, &rules).value;

// Merges the text of one value. A real one is a three-way line merge, and gives `None` on a conflict.
let merge_text = |_base: &str, ours: &str, _theirs: &str| {
    Some(ours.replace("\"a\", # one", "\"a x\", # first"))
};
let text = patch_from_template(file, &old, &new, base, template, &merge_text).unwrap();
assert_eq!(text, "run = [\n  \"a x\", # first\n  \"b\", # mine\n]\n");

// Nothing has checked the result yet.
assert_eq!(value(&text), new);
```

- **Read the result back before you write it**, as the last line does, and refuse it if it isn't TOML or holds
  other values. `ConfigFile::patch` does that itself; `patch`, `patch_from` and this function don't.
- This function also skips a check that `patch` and `patch_from` make: that `toml_edit` can write the file back
  unchanged. Reading the values back doesn't show a change in the text around them.
- `merge_text` is asked only about a value in a line that both templates have, and that is still the base's in the file.
  If it gives `None` or a text with another value, only the value is edited, and the template's new comments
  inside it don't come along.
- A part whose layout can't be edited safely is written anew, without the comments in it. `patch_from` gives
  `PatchError::Layout` there.

## Keeping a file's line endings

The patch functions do this themselves. For text that you edit in another way, with LF line endings,
`keep_endings` gives it those of the original:

```rust
use beals_config::keep_endings;

let original = "a\r\nb\nc\r\nd\n";
assert_eq!(keep_endings(original, "a\nB\nc\nd\n".into()), "a\r\nB\r\nc\r\nd\n");
```

- All LF or all CRLF stays so. In a file with both, a line that's still there keeps its own, and a new or changed
  line gets the more common one, CRLF on a tie (as here).
- It doesn't add or remove a byte order mark or a final newline. The edited text needs the mark if the original
  has it.

## What a settings page shows

A field's labels and hints say what a settings page, or a docs page, needs besides the shape. They are only data, in
`Field.labels` and its `hints`: nothing in this crate draws.

```rust
use beals_config::{FileFields, FileType};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
pub struct Settings {
    /// How long to wait before showing the window.
    #[file(title = "Delay", group = "Timing", unit = "ms", step = 50, keywords("wait", "pause"))]
    pub delay_ms: u32,
    /// Where the log goes.
    #[file(advanced, placeholder = "The default folder")]
    pub log_folder: String,
}

let fields = Settings::fields();
assert_eq!(fields[0].labels.title.as_deref(), Some("Delay"));
assert_eq!(fields[0].labels.hints.unit, Some("ms"));
assert!(fields[1].labels.hints.advanced);
```

| Attribute | Says | In the JSON Schema | On a `flatten` field |
|---|---|---|---|
| `title = ".."` | the field's name on the page | `x-title` | goes on its first field |
| `group = ".."` | the heading it's under; a field without one joins the field before it | `x-group` | goes on its first field |
| `icon = ".."` | an icon, by name | `x-icon` | goes on its first field |
| `custom = ".."` | which control of the app's own draws it | `x-custom` | goes on its first field |
| `wants = ".."` | what to enter, in words | `x-wants` | goes on its first field |
| `advanced` | shown only when asked for such fields | `x-advanced` | goes on each of its fields |
| `hidden` | never on a page; still in the file and its schema | `x-hidden` | goes on each of its fields |
| `keywords("..", ..)` | other words that a search finds it by | `x-keywords` | error |
| `unit = ".."` | what a number counts | `x-unit` | error |
| `step = n` | what one step of a number's control adds, above 0 | `x-step` | error |
| `placeholder = ".."` | what an empty input shows | `x-placeholder` | error |
| `item_title = "key"` | the field that an item of a list or map is called by | `x-item-title` | error |

- The labels (the first five) go on a struct too. The hints are for fields only.
- The labels on a `flatten` field replace all of its first field's own, but not that field's hints.
- A newtype's field counts as a `flatten` field. A `secret` field isn't in the shape, so it has no labels, and a hint
  on it is an error.
- `unit` and `step` on a bool, a `String` or a `Vec` are compile errors.
- `file_struct!` takes the labels, not the hints.

## A JSON Schema

`schema_for_file` (or `schema_for` for a type without a `version`) builds the schema from the
same shape the reader uses, so the two can't disagree.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
let schema = beals_config::schema_for_file::<Settings>();
let json = serde_json::to_value(&schema).unwrap();
assert_eq!(json["properties"]["delay_ms"]["maximum"], 5000);
```

## Reading Pkl

With the feature `pkl`, `read_pkl` reads a file written in [Pkl](https://pkl-lang.org) as the same type,
with the same keys, checks and `version`, and `load` and `OpenFile` do so for a path that ends in `.pkl`. What the file
inherits, imports or works out is done by then: the type sees plain values.

- **Such a file is read-only.** A save gives `SaveError::ReadOnly`: a value can come from a loop or another
  file, so there may be no one place to change. An app's settings window has to say so: `OpenFile::read_only`
  tells it before a save.
- **Only a syntax error has a line.** Go by the `path` of any other diagnostic.
- **Never name a key `default` in a Pkl class.** pklr 7.1 takes it for Pkl's own `default` and drops it
  without an error.
- A failed evaluation's message can hold what the file passes to `throw`.

## Loading and saving files

With the feature `files`, an `OpenFile` reads and saves one settings file, through a `beals_files::Fs`. It keeps the path,
the mode, whether the file is `private` and the `rules` of a merge. A save writes only what the program changed, merges
into a file that was edited by hand meanwhile, and tries again if it changes while saving. It makes a missing
file, but a missing folder only with `make_folder`.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
use beals_config::{Mode, OpenFile};
use beals_files::RealFs;

let folder = tempfile::tempdir().unwrap();
let path = folder.path().join("settings.toml");
let fs = RealFs::new("example");

// A missing file reads as an empty one, so the defaults apply.
let mut file = OpenFile::<Settings>::open(fs, &path, Mode::Strict).unwrap();
let base = file.value().clone();

let mut draft = base.clone();
draft.delay_ms = 400;
file.save(&base, &draft).unwrap();

let text = std::fs::read_to_string(&path).unwrap();
assert_eq!(Settings::read(&text).unwrap().value.delay_ms, 400);
```

- **`base` is what the file held when the draft was made from it.** That isn't always `OpenFile::value`, which is as the file
  was last read. A value that the program migrated after reading is a draft: in the base too, it never reaches the file.
- **A program that has only a `Value`**, such as a settings page, saves with `save_value`. That refuses a file with an item
  that can't be read (`Entry::Raw`), which `save` keeps.
- **`load` only reads**, and gives the file's bytes too.

## Testing your file types

With the feature `testing`, as a dev-dependency, `testing::RandomFiles` makes random files from a type's shape, and
`testing::check_round_trip` checks that one can be written, read back and patched into another with every comment either kept or
gone with what it was about. A setting added later is tested without a change to the test.

```rust
# #[cfg(feature = "testing")] {
use beals_config::testing::{RandomFiles, check_round_trip, config, proptest::prelude::*};
use beals_config::{ConfigFile, FileType, StrCheck, string_type};
use std::fmt;

/// `none`, or a key such as `f13`.
#[derive(Clone, Debug, PartialEq)]
struct Key(String);

fn is_key(text: &str) -> bool {
    text == "none" || text.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok())
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

string_type!(Key, StrCheck { valid: is_key, rule: "not a key" }, |text| is_key(text).then(|| Key(text.to_owned())));

#[derive(Clone, Debug, PartialEq, FileType)]
struct Settings {
    key: Key,
    apps: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { key: Key("none".into()), apps: vec![] }
    }
}

impl ConfigFile for Settings {}

fn files() -> BoxedStrategy<Settings> {
    // What a rule of your own allows can't be guessed. Each text is used wherever a rule allows it.
    RandomFiles::new().texts(["none", "f13", "f24"]).files()
}

proptest! {
    #![proptest_config(config())]
    # /*
    #[test]
    # */
    fn settings_files(a in files(), b in files()) {
        check_round_trip(&a, &b)?;
    }
}
# settings_files();
# }
```

Where the shape doesn't say all about a value, such as two numbers of which one can't be above the other, `field` makes it by the
field's key and `named` by the type's name. `files_with` puts a value right by a rule about the whole file, and
`check_round_trip_from` starts from a text, such as one of an older version. Use `testing::proptest`, so the versions match.
