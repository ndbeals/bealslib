# beals-gui slice 6: controls, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-06-controls.md`. Spec:
[slice 6](../specs/2026-12-22-beals-gui-06-controls-design.md). Limits as in slice 1's plan. Not compiled. Relies on slice 5's `Form`,
`FormEvent`, `Item`, `Problem`, `TreeOptions`.

## Task 1: the binding and the choice **[self]**, first: `src/settings/controls.rs`

```rust
/// Cheap to clone.
#[derive(Clone, Default)]
pub struct Controls(Rc<Inner>);   // builder methods take `self`, use Rc::make_mut or build before the Rc
impl Controls {
    pub fn new() -> Self;
    pub fn at<E: IntoElement>(self, path: &str, draw: impl Fn(&SettingField, &mut Window, &mut App) -> E + 'static) -> Self;
    pub fn named<E: IntoElement>(self, name: &'static str, draw: ..) -> Self;
    pub fn for_type<E: IntoElement>(self, type_name: &'static str, draw: ..) -> Self;
    pub fn hint(self, path: &str, change: impl Fn(&mut Hints) + 'static) -> Self;
    pub fn wide(self, path: &str) -> Self;
    pub fn row<E: IntoElement>(self, section: &str, id: &'static str, title: impl Into<SharedString>,
        draw: impl Fn(&mut Window, &mut App) -> E + 'static) -> Self;   // section: `Section::id`
    pub fn on_open_file(self, open: impl Fn(&KeyPath, &mut Window, &mut App) + 'static) -> Self;
    /// The tree with these hints; a table that has a control of its own is one item.
    pub fn tree(&self, shape: &Shape) -> Tree;
    /// Slice 11: the same under a list item.
    pub fn tree_at(&self, shape: &Shape, prefix: &KeyPath) -> Tree;
}

#[derive(Clone)]
pub struct SettingField { form: Entity<Form>, item: Rc<Item>, controls: Controls, level: Level }
enum Level { Path, Name, Type, Shape }     // where the search starts
impl SettingField {
    pub fn new(form: &Entity<Form>, item: &Rc<Item>, controls: &Controls) -> Self;
    pub fn item(&self) -> &Rc<Item>;
    pub fn form(&self) -> &Entity<Form>;
    pub fn value(&self, cx: &App) -> Option<Value>;
    pub fn set(&self, value: Value, cx: &mut App);
    pub fn clear(&self, cx: &mut App);   // `Form::clear`
    pub fn read<V: FileType>(&self, cx: &App) -> Option<V>;
    pub fn write<V: FileType>(&self, value: &V, cx: &mut App);
    pub fn writer<V: FileType>(&self) -> impl Fn(&V, &mut App) + 'static;
    pub fn refuse(&self, text: String, message: String, cx: &mut App);
    pub fn problem(&self, cx: &App) -> Option<Problem>;
    pub fn can_reset(&self, cx: &App) -> bool;
    pub fn reset(&self, cx: &mut App);
    pub fn read_only(&self, cx: &App) -> bool;
    /// Whether to write while typing or dragging (`SaveMode::Draft`).
    pub fn writes_at_once(&self, cx: &App) -> bool;
    /// An element id of its own: the path and `part`.
    pub fn id(&self, part: &'static str) -> ElementId;
    /// The control that applies.
    pub fn control(&self, window: &mut Window, cx: &mut App) -> AnyElement;
    /// The next one down from the control that is being drawn.
    pub fn default_control(&self, window: &mut Window, cx: &mut App) -> AnyElement;
}
```

The choice itself is a plain function, so that tests don't need a window:
`fn kind(item: &Item) -> Kind` with `enum Kind { Switch, Number, Text, Select, Checks, Tags, OptionalSwitch, Slider, Password, Multiline, Segmented, Colour, InFile }`.

Tests: every shape's `Kind`, each named one, and its fallback; path beats name beats type beats shape; `*` matches one segment, not two;
`default_control` in `at` on a field with `custom` draws the named one, and doesn't recurse; a table with a control of its own is one item in `tree`.

## Task 2: text and numbers **[sonnet]**: `src/settings/controls/text.rs`

`text`, `password` (masked, with the kit's toggle), `multiline` (`Textarea`), `number`: each `fn(&SettingField, &mut Window, &mut App) -> AnyElement`.
The input's state lives in `window.use_keyed_state(field.id("input"), ..)` with its subscriptions (check when building: its exact form in gpui-fast
0.1.24); it is made from the problem's refused text if there is one, else from the value.

- `InputEvent::Change`: write if `writes_at_once`, else mark the text as typed. `PressEnter`, `Blur`: write if typed or clamped by the kit's blur; otherwise
  `Blur` shows the form's value. A write or a `Restored` ends the mark.
- An input that is dropped takes its `Blur` subscription with it, so don't count on `Blur` there: the keyed state keeps the typed text and writes it in `cx.on_release`.
- Form events: `Restored` at or above the path sets the text; `Reloaded` only if not focused; `Edited` by somebody else likewise.
- `number`: `NumberInput`, its step from `fn step(item) -> f64`; `fn parse(item, text) -> Result<Value, String>`. Empty text on an optional
  field is `clear`. Floats are shown as Rust's shortest form; no exponent.

Tests: `parse` and `step` as plain functions (range, fraction on `Int`, no range, `,` as text that is refused); headless: typing changes the form in
`Draft`, only blur or Enter does in `Each`, or taking the control off the page with text typed; a blur after a reload with nothing
typed writes nothing; a reload leaves a focused input alone and a reset doesn't; refused text comes back after the
control was off the page for a frame.

## Task 3: choices **[sonnet]**: `src/settings/controls/choice.rs`

`switch`, `select` (also the optional `Bool`), `segmented`, `checks`, `slider`, `colour`, with the same signature.

- `select`: the choice's value as label, its doc as a second line; "Not set" first if optional (`clear`). A value the shape doesn't list (from `Any` data) shows as it is.
- `checks` shows the choices in their order; a click only removes that value or adds it at the end, so an order set by hand stays. A list with a choice twice falls back to tags.
- `slider`: `f32`; an `Int` is rounded, a `Float` to its step's decimals (or the file gets `0.30000001192092896`); `Change` or `Release` by `writes_at_once`; shows the value and unit beside it.
- `colour`: `#rrggbb` text both ways; with an input beside the picker.

Tests, headless: a click or a set state changes the form's value in each; the slider in `Each` mode writes once per drag.

## Task 4: tags and the rest **[gemini]**: `src/settings/controls/tags.rs`

`tags` (each entry a `Tag` with a remove button, then an input that adds on Enter; numbers go through task 2's `parse` on the item's shape; empty
entries aren't added, repeated ones are: command arguments may repeat) and `in_file` ("Edited in the file" and the button). Tests: adding, removing, a refused number.

## Task 5: the row **[self]**: `src/settings/row.rs`

```rust
pub enum Descriptions { Below, Tooltip, Hidden }
/// Title, description, control, problem, Reset.
pub fn row(field: &SettingField, descriptions: Descriptions, window: &mut Window, cx: &mut App) -> AnyElement;
```

- Give the parts debug selectors or ids by path (`setting:<path>`, `reset:<path>`, `problem:<path>`), which the tests of slices 7 to 11 use.
- Long names wrap; the control doesn't shrink under its content.

Tests, headless: a replaced control still has the problem and Reset; Reset's click puts the default back and hides it; **set in the control, saved
through `FileStore`, the file has it and its comments stay** (the whole chain once).

## Order and commits

1 first; 2, 3 and 4 can run side by side, each in its own file; 5 last. README: extend, replace, the table of defaults. Commits:
`feat(beals-gui): a control for each setting, to extend or replace`, `feat(beals-gui): the settings row`.
