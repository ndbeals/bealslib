# beals-gui slice 5: the settings tree and form

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-05-tree-form-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slices 1 and 2. Feature `settings`, module `beals_gui::settings`.

## Intent

What every control and every layout shares: which settings there are (`Tree`), and one place that holds, checks, resets and saves
them (`Form`). Nothing here draws.

## Tree

Plain data from a `Shape`, without GPUI types.

- **A field that holds a table is a `Section`**, a table inside it a subsection. Everything else is an `Item`.
- **A table is one item instead** if its field has `custom` (one control draws all of it), if the caller asks for it by path, or if its
  named type is already open further up (a type that contains itself would never end).
- Fields right in the root go to a section "General", first. **A `group` in the root is a section of its own**, so that a flat struct still
  gets categories (fields of one group are in one section, also when they aren't next to each other); a `group` inside a table is a heading in that section (`Group`). Without a group, items come first, untitled.
- Labels: the field's own, then its type's (`TableShape.labels`), then the field's name in words (`theme_mode`: "Theme mode").
  The description likewise: the field's doc, then the type's.
- `hidden` fields are left out, with everything in them. `advanced` is passed down to everything inside.
- `unit` and `step` are dropped from items that aren't numbers.
- Lists, maps, tagged tables, `OneOf` and `Any` are items. Which control they get is slice 6's matter, and slice 11's.
- An optional table is a section like any other. Setting something in it makes the table.
- A `secret` field isn't in the shape, so it has no item. An app adds a row of its own (slice 6).

## Form

An entity with the saved value and the draft, both `beals_config::Value` in the whole form `to_value` gives, addressed by `KeyPath`.

| It does | How |
|---|---|
| get | the draft's value. If the key is missing: nothing for an optional field whose table is there (that is what a file means by it), else the default |
| set | puts it in the draft, making missing tables; then checks |
| clear | takes an optional field or a map's entry out of the draft: "Not set" |
| check | `check_field` of the whole draft (so a required field that is missing in a table just made is found too), and the store's own check (rules only the type knows) |
| refuse | text that is no value at all (`abc` for a number) is kept as text beside its message; the draft stays as it was |
| default | the outermost table default that covers the path, else the field's own: `overlay: Overlay = small()` beats `Overlay`'s defaults. Under a list item only the item's own type counts: the default list's item at that index may be another one |
| reset | to that default; an optional field without one is removed; a required one has none |
| changed from default | compares what get gives with the default |
| unsaved | `changed_paths(saved, draft)` |
| discard | the draft is the saved value again, and refused texts go. During a save: what that save stores |
| save | through the `Store`; what was edited meanwhile stays in the draft (`beals_config::merge`) |
| reload | the app says the file or the daemon has a new value: the user's own unsaved changes are kept on top (`merge`) |

**When it saves:** `SaveMode::Draft` (default) on `save()`, and only without problems. `SaveMode::Each` after every change that is
fine; a field with a problem is sent as it was saved, so one bad field doesn't hold up the others. So is one that the store refused, until it changes or `save()` is called. Inside a list that is the whole list (its
indexes may have moved), and in a table that wasn't saved yet, the whole table.

One save runs at a time; one more is remembered. Both finish even if the window closes.

## Store

```rust
pub trait Store: 'static {
    /// The value now, as `to_value` gives it.
    fn value(&self) -> Value;
    fn shape(&self) -> Shape;
    /// Problems that only the type finds. Called on every change.
    fn check(&self, draft: &Value) -> Vec<Problem> { Vec::new() }
    /// Why nothing can be changed, such as a `.pkl` file.
    fn read_only(&self) -> Option<String> { None }
    fn save(&mut self, saved: &Value, draft: &Value, cx: &mut App) -> Task<Result<Stored, Failure>>;
}
```

- `FileStore<T: ConfigFile>` holds a `beals_config::OpenFile`, which reads the file, merges by field (`MergeRules::by_field`), writes, tries
  again if the file changes meanwhile, and knows why it can't be edited. So comments stay and hand edits are merged. `FileStore` only
  turns its answers into `Problem`s and text. `OpenFile::save_value` turns the draft into `T`, and `OpenFile::check` says why it can't. The merge's base is the `saved` that
  the form gives, not the value read last: after a reload those differ, and a change back to the old value would be lost.
- An app with a daemon writes its own, some 20 lines: `value` from its last message, `save` sends.
- **Secrets:** `FileStore` never reads or writes them, as `Secret` isn't in the file. In a daemon's store the typed struct has the *default* there:
  the doc comment of `Store::save` says it must not be written over the real one.
- **Lenient files:** `FileStore::lenient()` opens a file with bad fields. Each is shown as a problem on its field that doesn't block a save;
  saving a change inside one fails with "fix this in the file by hand", because `beals-config` refuses it.
  A file with an item kept raw (`Entry::Raw`) is read-only, with that reason: a raw item can't be made from a `Value` again.

## Opening fails

`FileStore::open` gives the I/O error or the file's `Diagnostic`s; the app decides what to show. A missing file is the type's
defaults, as `load` does.

## Decisions the owner may want to reverse

- A group in the root is a section.
- A reload keeps the user's unsaved changes over the new value, without asking. What the merge notes is given in the event.
- Saving runs on the UI thread for files: they are small, and the apps do so today.

## Left out

Undo (`beals_files::History` fits on `Form` later), settings that depend on others ("only if X is on": an app does it in a control), and
translations of titles.
