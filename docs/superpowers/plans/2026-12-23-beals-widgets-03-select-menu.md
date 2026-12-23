# beals-widgets W03: popover, select, menu

Part of [beals-widgets](../specs/2026-12-23-beals-widgets-design.md). Needs W02 (`Surface`). Limits as in W01; Linux only.

**`Popover`** **[self]**, first, `src/popover.rs`, on `base::Popover` with a `Surface`: `new(id)`, `trigger(impl Selectable)`, `content(|window, cx| ..)`, `open`, `on_open_change`, `side(Above | Below)`, `gap(px)`. Escape and a click outside close it, and the focus goes back to the trigger. PCPanel-rs keeps one
`Popovers` entity that knows which is open: with `open` and `on_open_change` the app can go on doing so. Nothing here may need it.

**`Select<V>`** **[sonnet]**, `src/select.rs`, on `base`'s select if its list rows are ours to draw, else on `Popover` with a list (check when building).

```rust
pub struct SelectLook { pub trigger: Look, pub open: Face, pub chevron: Option<(SharedString, Pixels)>, pub list: Surface, pub row: Look, pub max_height: Pixels }
pub enum Entry<V> { Row { value: V, label: SharedString, icon: Option<Icon>, detail: Option<SharedString>, off: bool }, Line, Heading(SharedString) }
impl Select<V> { new(id, entries, selected: Option<V>), kind, placeholder, dot(Option<Hsla>), searchable, list_width, disabled, on_change(V, ..), look }
```

- Data in, value out: no state entity for the app. What is open, the search text and the row under the keys are kept by id.
- Arrow keys, Home, End, typing a first letter, Enter, Escape. The selected row is in view when it opens. A long list scrolls.
- tavo's `mini`, `flat`, `sunken` are kinds, its `Divided` is `Entry::Line`, its `Choice` is `off`. A search looks at label and detail, and drops headings with nothing under them.

**`Menu`** and the right-click menu **[sonnet]**, `src/menu.rs`: `MenuLook { list: Surface, row: Look }`; `MenuEntry::{Item { label, icon, kind, off, action }, Sub { label, entries }, Line}`; `Menu::new(id, trigger, entries)`; `fn with_context_menu(element, entries: impl Fn(&App) -> Vec<MenuEntry>)`, asked when it opens. An inner element's menu
wins over its parent's. Try the kit's `PopupMenu` first for submenus and keys; if its surface and rows can't take our look (tavo's comment says so of 0.11), build it on `Popover`.

Tests: looks of both; every key above; search with a line and a heading; an `off` row; a submenu by mouse and keys; the menu's entries are made at opening; focus afterwards. One commit each.

## As built

- **Popover** is `base::Popover` with `PopoverLook { surface, gap }`. `focus` names what gets the focus, `at_end` lines it up with the trigger's end (PCPanel-rs's menus).
- **Select** is on `Popover`: `base`'s select is only the field's keys and roles, and a list has to be ours for its rows. A row is `Row` (value, label, icon, dot, detail, badge, font family, off) in `Entry::Row`.
  Besides the spec, as PCPanel-rs has them: `prefix`, `custom` (typed text as a value), `footer`, `on_open`, `search_over` (longer lists always have the search field), `side`, `fill`.
- One row is lit, by the pointer or the keys. `SelectLook::keys` is over its hover face when it was the keys: PCPanel-rs's lists have no keys, so there it is new, and the only colour that isn't the app's own (`line`).
- With a search field, Home and End move in its text. Enter takes the lit row, else the first that can be chosen.
- **Menu**: the kit's `PopupMenu` was no use, as its surface and rows come from its theme. `MenuLook` has the rows by kind (danger) and its own line, chevron and gaps; right-click menus have `Style::context_menu`, whose text in tavo is smaller.
  Entries are made at opening for both. A menu that is taller than the window scrolls, also by the keys.
- `Button::end_icon` is new, for tavo's chevron after the label.
- tavo's blank of 7 above the first part of a divided list is `SelectLook::divided_top`. It is there if the entries have an `Entry::Line` anywhere, so a divided list with one part starts with one.
- Left out: submenus that open to the left in right-to-left layouts.
- PCPanel-rs shows a text value that no option has as itself: the app passes it as the `placeholder`.
- GPUI puts popovers on whole pixels, so tavo's gap of 3.5 is drawn as 4, as it is in the app.
