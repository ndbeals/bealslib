# beals-gui slice 5: the settings tree and form, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-05-tree-form.md`. Spec:
[slice 5](../specs/2026-12-22-beals-gui-05-tree-form-design.md). Limits as in slice 1's plan. Not compiled: the types below are what later
slices rely on, the rest is yours.

## Task 1: types and wiring **[self]**, first

- [ ] Feature `settings = ["dep:beals-config", "dep:beals-files"]`, with `beals-config`'s `files`. Add it to the `features` task. `tempfile` for tests.
- [ ] `src/settings/mod.rs` with the re-exports, and these:

```rust
// tree.rs
pub struct Tree { pub sections: Vec<Section> }
pub struct Section {
    /// Stable: the path as text, `group:<name>` for a group of the root, or `group:` for "General" (the root may have a table `general`).
    pub id: String,
    pub path: KeyPath,
    pub title: String,
    pub doc: String,
    pub icon: Option<&'static str>,
    pub advanced: bool,
    pub groups: Vec<Group>,
    pub sections: Vec<Section>,
}
pub struct Group { pub title: Option<&'static str>, pub items: Vec<Rc<Item>> }
pub struct Item {
    pub path: KeyPath,
    pub title: String,
    pub doc: String,
    pub icon: Option<&'static str>,
    pub shape: Shape,               // resolved, never `Named`
    pub type_name: Option<&'static str>, // the `Named` it was
    pub presence: Presence,
    pub custom: Option<&'static str>,
    pub hints: Hints,
}
/// What the app changes from outside the struct.
#[derive(Default)]
pub struct TreeOptions<'a> {
    /// Tables to keep as one item.
    pub whole: Option<&'a dyn Fn(&KeyPath, Option<&'static str>) -> bool>, // path, type name
    pub hints: Option<&'a dyn Fn(&KeyPath, &mut Hints)>,
}
impl Tree {
    pub fn new(shape: &Shape) -> Tree;
    pub fn with(shape: &Shape, prefix: &KeyPath, options: &TreeOptions) -> Tree; // slice 11: the shape of a list's item (of a tagged one, its variant's table) and the item's path
    pub fn items(&self) -> impl Iterator<Item = (&Section, &Rc<Item>)>; // depth first
}

// form.rs
pub struct Problem { pub path: KeyPath, pub message: String, pub text: Option<String>, pub blocks: bool }
pub enum SaveMode { Draft, Each }
pub enum Status { Idle, Saving, Failed(SharedString) }
pub enum FormEvent {
    /// A control changed it.
    Edited(KeyPath),
    /// Reset or discarded: every control under the path shows the draft again, even a focused one.
    Restored(KeyPath),
    /// A new value from outside. A focused input keeps its text.
    Reloaded(Vec<String>),  // the merge's notes
    Saved(Vec<String>),
    SaveFailed(SharedString),
}
pub struct Stored { pub value: Value, pub notes: Vec<String> }
pub struct Failure { pub message: String, pub problems: Vec<Problem> }
impl Form {
    pub fn new(store: impl Store, cx: &mut Context<Self>) -> Self;
    pub fn save_mode(self, mode: SaveMode) -> Self;       // and set_save_mode(&mut self, ..)
    pub fn shape(&self) -> &Shape;
    pub fn get(&self, path: &KeyPath) -> Option<Value>;   // as the spec's table says
    pub fn set(&mut self, path: &KeyPath, value: Value, cx: &mut Context<Self>);
    pub fn clear(&mut self, path: &KeyPath, cx: &mut Context<Self>); // an optional field or a map's entry
    pub fn refuse(&mut self, path: &KeyPath, text: String, message: String, cx: &mut Context<Self>);
    pub fn problem(&self, path: &KeyPath) -> Option<&Problem>;
    pub fn problems(&self) -> &[Problem];
    pub fn default_at(&self, path: &KeyPath) -> Option<Value>;
    pub fn is_default(&self, path: &KeyPath) -> bool;
    pub fn can_reset(&self, path: &KeyPath) -> bool;      // not default, and optional or with a default
    pub fn reset(&mut self, path: &KeyPath, cx: &mut Context<Self>);
    pub fn unsaved(&self) -> &[KeyPath];                  // kept up to date by set
    pub fn is_dirty(&self) -> bool;
    pub fn discard(&mut self, cx: &mut Context<Self>);
    pub fn save(&mut self, cx: &mut Context<Self>);
    pub fn reload(&mut self, value: Value, cx: &mut Context<Self>);
    pub fn status(&self) -> &Status;
    pub fn read_only(&self) -> Option<&str>;
}
impl EventEmitter<FormEvent> for Form {}
/// `"overlay.x"` as a path; keys only.
pub fn key_path(text: &str) -> KeyPath;
```

## Task 2: `src/settings/values.rs` **[gemini]**, crate-private

```rust
pub fn at<'a>(value: &'a Value, path: &[Seg]) -> Option<&'a Value>;
/// Sets or removes. Missing tables on the way are made from their defaults, keys go in the shape's field order.
pub fn put(value: &mut Value, shape: &Shape, path: &[Seg], new: Option<Value>);
/// The outermost default that covers the path and has a value there, else the field's own; after an index, only from the item's type on.
/// `value` (the draft) picks a tagged table's variant.
pub fn default_at(shape: &Shape, value: &Value, path: &[Seg]) -> Option<Value>;
/// The shape of what is at `path`; `value` picks a tagged table's variant.
pub fn shape_at(shape: &Shape, value: &Value, path: &[Seg]) -> Option<Shape>;
pub fn resolved(shape: &Shape) -> (Shape, Option<&'static str>); // through `Named`
```

Tests: nested get; put into a missing optional table, into a list item, removal; the outer default beats the inner type's, but not under a list item; no default for a
required field; a map's entry by key; a tagged table's variant, and a default in it.

## Task 3: `src/settings/tree.rs` **[sonnet]**

The spec's Tree rules, and `words("theme_mode") == "Theme mode"`. Tests use one derived struct with nested, flattened, grouped, hidden,
advanced, optional and recursive tables, and compare a small text outline of the tree with `assert_eq!`:

- sections, subsections and groups in field order; "General" first, also beside a table `general`, with ids that differ; a root group is a section, an inner one a heading
- label order field, type, name; `advanced` reaches the fields inside; nothing hidden is there
- `custom`, `whole` and a type inside itself give one item
- `unit` on an enum is dropped; `hints` can change them

## Task 4: `src/settings/form.rs` **[self]**

- `set`, `clear`: `put`, drop the refused texts at and under the path, check, emit `Edited`, notify; in `Each` mode, save.
- Check: `check_field` of the whole draft from the root, then `store.check`, one problem for each path; both replace all but the refused texts. Also in
  `new`, after a reset, a discard, a reload and a save that came back.
- A problem of a deeper or missing path is found by `problem(path)` for the nearest item above it.
- `save`: in `Draft` mode with a blocking problem: `SaveFailed("2 settings need fixing")`. What is sent: the draft, and in `Each` mode
  with bad fields put back to their saved value (cut the problem's path before its first index, and at the first table that `saved` lacks); nothing
  if that equals `saved`. When it comes back: `saved = stored.value`, and
  `draft = merge(sent, draft, stored.value, shape)`. Run it in a detached task that holds the form strongly (`cx.entity()`) until no save is left,
  or the remembered one is lost when the window closes.
- A read-only form ignores `set`, `reset` and `save`.

Tests with a store that records its calls and can be told to fail or to wait:

- set, get, clear (also where the outer default has a value: get then gives nothing), `unsaved`, `is_default`, reset (default, optional, required), discard
- a value out of range is a problem at its field and blocks `Draft`, while `Each` sends the others; the same for a bad field in a list whose first item was deleted, and in a new
  optional table with a required field
- refused text stays until the next set, and blocks
- an edit during a save survives it, and is saved after it in `Each` mode, also when nothing else holds the form any more
- a failed save keeps the draft and says why; its problems land on their fields
- `reload` keeps an unsaved change and takes the rest
- events: `Edited`, `Restored`, `Reloaded`

## Task 5: `src/settings/store.rs` **[sonnet]**, after task 4's types

```rust
pub struct FileStore<T, F = RealFs> { /* fs, path, value: T (for `value()`), bytes, mode, private, warnings */ }
pub enum OpenError { Io(io::Error), Bad(Vec<Diagnostic>) }   // Display, Error
impl<T: ConfigFile> FileStore<T> {
    pub fn open(app: &'static str, path: impl Into<PathBuf>) -> Result<Self, OpenError>;
    pub fn lenient(app: &'static str, path: impl Into<PathBuf>) -> Result<Self, OpenError>;
    pub fn private(self) -> Self;  // owner-only file
}
impl<T: ConfigFile, F: Fs> FileStore<T, F> { pub fn with_fs(fs: F, path: PathBuf, lenient: bool) -> Result<Self, OpenError>; }
impl<T: ConfigFile + 'static, F: Fs> Store for FileStore<T, F> { .. }
```

`SaveError` in words: `Busy` "the file keeps changing; try again", `ReadOnly`, `Unmergeable` "the file was changed by hand in a way that
can't be merged", `Patch(Mismatch)` in lenient mode "fix this in the file by hand", `Patch(Unreadable)` with the line. Never the file's text.

Tests in a temp folder, with a real struct:

- **a value set through `Form` is written and the file's comments, order and unknown spacing stay** (compare the whole text)
- a hand edit between open and save is merged; the form then shows it
- a hand edit, `reload`, then the old value set again: the old value is written (the base is `saved` as a `T`)
- a rule of a custom type (`string_type!`) is a problem on its field before saving
- a missing file, in a folder that is missing too: defaults, and the first save makes both (`Fs::create_dir` on the parent, with `private`); a broken one: `Bad` with its line
- lenient: a bad field is a problem that doesn't block; changing it gives the message; a file with an `Entry::Raw` (`T::check` of the read value fails) is read-only
- a `secret` field with a non-default value in the struct never gets into the file
- a `.pkl` path is read-only (needs no pkl feature: only the name counts for `save`)

## Order and commits

1, then 2, 3 together, then 4, then 5. Commits: `feat(beals-gui): a settings tree from a config shape`, `feat(beals-gui): a settings form that
checks, resets and saves`, `feat(beals-gui): save settings to a config file`.
