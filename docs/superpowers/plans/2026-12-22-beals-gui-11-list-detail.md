# beals-gui slice 11: lists with a detail pane, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-11-list-detail.md`. Spec:
[slice 11](../specs/2026-12-22-beals-gui-11-list-detail-design.md). Limits as in slice 1's plan. Not compiled. Relies on slice 5's `Form`, `Tree::with`, `values::{shape_at, default_at}`, slice 6's `Controls`,
`SettingField`, `Kind`, `row`, slice 8's `Query`.

## Task 1: the hint **[self]**, a commit of its own

`Hints::item_title: Option<&'static str>`, derive attribute `item_title = ".."`, schema `x-item-title`, its README line and tests, exactly as slice 1 did for `placeholder`. If the derive can see the item type's fields it doesn't check the name; the GUI falls back when the field isn't there.
Commit: `feat(beals-config): a hint for what a list's items are called`.

## Task 2: `src/settings/items.rs` **[sonnet]**, no GPUI: all changes as plain functions

```rust
/// Everything a list or map allows, from its shape.
pub(super) struct ListRules { pub add: bool, pub remove: bool, pub reorder: bool, pub kinds: Vec<(&'static str, String)>, pub keys: Option<Vec<String>>, pub id_key: Option<&'static str>, pub shipped: Vec<Value> }
pub(super) fn rules(shape: &Shape, value: &Value) -> ListRules;
pub(super) struct Entry { pub at: Seg, pub key: EntryKey, pub title: String, pub shape: Shape, pub shipped: bool }
pub(super) enum EntryKey { Id(String), Key(String), Index(usize) }   // what the selection is kept by
pub(super) fn entries(item: &Item, value: &Value) -> Vec<Entry>;
/// A new item: defaults, and required fields filled as the spec says.
pub(super) fn new_item(shape: &Shape, kind: Option<&str>, taken: &[String]) -> Value;
pub(super) fn free_id(wanted: &str, taken: &[String]) -> String;     // "main" -> "main-2" -> "main-3"
// Each gives the whole new list or map.
pub(super) fn add(value: &Value, new: Value, key: Option<&str>) -> Value;
pub(super) fn duplicate(value: &Value, at: &Seg, rules: &ListRules) -> Value;
pub(super) fn remove(value: &Value, at: &Seg) -> Value;
pub(super) fn shift(value: &Value, at: usize, down: bool) -> Value;
pub(super) fn rename(value: &Value, from: &str, to: &str, keys: &KeyRule) -> Result<Value, String>;
pub(super) fn change_kind(value: &Value, shape: &Shape, to: &str) -> Value;
```

Tests: every function on a list with ids, one with kinds, one with neither, a map; `rules` for `fixed`, `exactly_one`, `all_keys`, `shipped`; the title's order; a new item with each kind of required field; what `check_field` says of a new item is only what the user must fill in;
a rename to a taken or refused key; a kind change keeps only same-shaped fields.

## Task 3: the control **[self]**: `src/settings/controls/items.rs`

- `Kind::Items`, `Kind::Pairs`, `Kind::Tagged` in slice 6's `kind`; `Controls::list(path, ListOptions)`.
- State by `use_keyed_state`: selection (`EntryKey`), the opened inner lists, the removed item for Undo.
- After a change of the list, problems and refused texts under its path belong to other indexes: `Form::set` on the list clears those and checks again (slice 5), so no control may keep its own.
- An input's state is keyed by path, and an index now means another item: key the detail by `EntryKey` too. **Test it: type in item 1, remove item 0, the text must be in the right item.**

## Task 4: pairs and tagged **[gemini]**: `src/settings/controls/pairs.rs`

Rows of key and control for a map of plain values, and the kind dropdown with its fields for a single `Tagged`, on task 2's functions and slice 6's `row`.

## Task 5: search and filters **[self]**

Slice 8's `results` and `visible` look into items; `is_default` for `missing_is_default` and `shipped` as the spec says (in slice 5's `Form::is_default`).

## Tests, headless

Select, edit a field of an item, save through `FileStore`: **only that item's line changes and the comments of the others stay**; add with a kind, fill in, save; duplicate, move, remove, Undo; a `fixed` list has no buttons; a shipped item's Reset; a map's rename; a reload that puts an item before the selected one keeps the selection;
narrow and wide; an inner list and its way back; a control set for `profiles.*.name` is used.

Commits after task 1: `feat(beals-gui): lists and maps with a detail pane`, `feat(beals-gui): search inside lists`.
