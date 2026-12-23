# Migrating tavo's widgets to `beals-widgets`

2026-12-23. Target app: `../tavo/crates/tavo-gui`. Library: `crates/beals-widgets`. Spec: `docs/superpowers/specs/2026-12-23-beals-widgets-design.md`. Look: `crates/beals-widgets/examples/looks/tavo.rs`.

Counts come from `git grep` in `../tavo/crates/tavo-gui/src`, without each widget's own file and comment lines. Paths starting with `src/` are under `../tavo/crates/tavo-gui/`. [suspected] marks what nobody checked against the code.

## Setup

- No release tag tavo pins has the crate yet (`../tavo/Cargo.toml:17-23` pins `v0.3.11`). After a release that has it, add `beals-widgets` there, move all `beals-*` to that tag, and use `.workspace = true` in `tavo-gui`.
- Copy `style()` and what it needs from `examples/looks/tavo.rs` into `src/theme/`, custom `Kind` constants included. Take the app's `Palette` instead of `Palette::dark()`, use `Style::plain(cx.theme())`, and replace the literal `rgba(0xfafafaff)` with the theme's `accent_foreground`.
- Call `beals_widgets::set_style` at the end of `apply` in `src/theme/controller.rs`. `init` calls `apply`, so one call is enough.
- Keep `bare` (`src/widgets/button.rs:21`) for good: widgets that stay in the app use it (`device.rs`, `radio.rs`, `rail.rs` and more).
- Keep `src/widgets/dimmed.rs` for good too: `radio.rs` stays, reads `self_dim` and cannot read the library's flag. `src/pages/header.rs:117` becomes `beals_widgets::Dimmed::new(widgets::Dimmed::new(body))`. `undim` can go with `select.rs` and `checkbox.rs`.
- "Save to mouse" stays in the app as a function: `Button::new(id).label("Save to mouse").icon(IconName::Cpu).icon_color(p.yellow)` (`src/pages/header.rs:203`, `src/fake/gallery.rs:144`, `src/widgets/tests.rs:127,238`).

## Order
Setup, `tooltip`, `Spinner`, `Dimmed`, `Button`, `Switch`, `Segmented`, `Popover`, `Menu` and `context_menu`, `Select`, `ColourPicker`. Then those that are not final. One step per commit.

## tooltip

- 12 `mono_tooltip(` calls and 1 `open_tooltip(` (`src/widgets/device.rs:299`).
- Swap: `mono_tooltip(text)` -> `beals_widgets::tooltip(text)`.
- Differs: keep `open_tooltip` (dev screens) in the app, calling `beals_widgets::tooltip`; in it, subtract `px(12.)` instead of `rem_size() * 0.75` and set `whitespace_nowrap`, which ours does not. The margin goes from 10.5 to 12 px at a 14 px rem [suspected].
- Tests: ours is not in the test registry, so `window.find("tooltip")` fails. Rewrite `disabled_button_still_shows_its_tooltip` (`src/widgets/tests.rs:325`) and the `tooltip()` helper in `src/pages/macros.rs:1146`.

## Spinner

- 3 calls: `src/dialogs/scan_games.rs:313`, `src/fake/gallery.rs:339`, `src/widgets/empty.rs:78`.
- Swap: `Spinner::new()` -> `Spinner::new("spinner")` (an id is required). Size and colour come from the style.

## Button

- 84 `Button::new|icon_only|save_to_mouse`, 9 `ButtonKind::`.
- Swap: `Button::new(id, label).primary()` -> `Button::new(id).label(label).kind(Kind::PRIMARY)`; `Button::icon_only(id, icon).compact()` -> `Button::icon_only(id, icon).kind(COMPACT)`. `IconName` goes in as it is.
- `ButtonKind` -> `Kind`, also in `DialogSpec.confirm`.
- `primary`, `ghost`, `danger_ghost`, `destructive`, `link` -> `Kind::PRIMARY`, `GHOST`, `DANGER_GHOST`, `DANGER`, `LINK`; `secondary` -> the default.
- `quiet`, `accent_ghost`, `chip`, `plain_chip`, `compact`, `lights_on_hover` -> `.kind(QUIET | ACCENT_GHOST | CHIP | PLAIN_CHIP | COMPACT | LIGHTS)`.
- The gear (`src/shell/sidebar.rs:284`, `marked` and `lights_on_hover`): `.kind(if marked { MARKED } else { LIGHTS })`.
- `wide`, `mono` -> `.size(WIDE)`, `.size(MONO)`; a button has one size. `toggled`, `dot`, `icon_color` stay.
- Missing: `is_primary` (`src/widgets/empty.rs:84` uses it to widen): set `.size(WIDE)` where the primary action is built. `icon_tint` (used by `src/widgets/tests.rs:238`).
- Tests: `src/widgets/tests.rs:234,245,257,300,325`.

## Switch

- 14 calls. Swap: the same builder (`Switch::new(id, on).label(..).name(..).disabled(..).on_change(..)`).
- Differs: the focus ring is drawn outside instead of as a tinted border.
- Tests: `src/widgets/tests.rs:300,605`.

## Segmented

- 10 calls. Swap: `Segmented::new(id, &labels, sel).mono()` -> `Segmented::new(id, labels.into_iter().enumerate().map(|(i, l)| Segment::new(i, l)), Some(sel)).kind(VALUES)`; `small()` -> `.kind(SMALL)`.
- The value is now `Option<V>`: drop `unwrap_or(usize::MAX)` in `src/pages/dpi.rs:795`, `macros.rs:859` and `lighting.rs:770`. Other defaults stay, inside `Some`.
- `.refuse(ix, why)` (3 calls in `settings.rs`) -> `segment.refused = Some(why.into())`. `muted`, `fill`, `disabled` stay.
- Tests: segment ids are unchanged (`src/widgets/tests.rs:245,300`).

## Popover

- 3 `Popover::new` (`src/pages/buttons.rs:516`, `src/widgets/colour_picker.rs:262`, `src/widgets/device.rs:638`), 1 `popover_surface(` (`src/shell/problems.rs:123`).
- Swap (`src/widgets/device.rs:641-643`): `gap(px(-4.))` only when in a bar and not upward; upward -> `.side(Side::Above)`; not stacked -> `.min_w_0()` (these are its conditions for `offset`, `upward`, `shrinks`). `on_open_change` gets a `bool`, not `&bool`; `content` is `FnOnce`.
- Missing: app content cannot close the popover (`device.rs` calls `state.dismiss` on a pick). Make `DeviceDropdown` always controlled: `.open(..)` with `.on_open_change(..)`, and call that with `false` on a pick. Uncontrolled use ("a pick closes it", `src/widgets/tests.rs:335`) goes.
- Keep the app's `popover_surface` for `problems.rs`.
- Tests: `src/widgets/tests.rs:335,351`.

## Menu

- 4 `Menu::button`: `src/fake/gallery.rs:338`, `src/pages/macros.rs:698,767`, `src/widgets/tests.rs:451`.
- Swap: `Menu::button(id, label, items)` -> `Menu::new(menu_id, Button::new(id).label(label).kind(Kind::GHOST).end_icon(IconName::ChevronDown), move |_| entries)`. For `.chip()` (`macros.rs:699`): `.kind(CHIP)`, no `end_icon`. `.disabled` goes on the button. Give the button the old id: tests click it.
- Differs: items are `MenuEntry`, made each time it opens; `MenuItem::new` takes `Fn(&mut Window, &mut App)`. A pressed chip's fill is `selected`, not `panel_hover`.
- Tests: an item's id is `NamedChild(menu_id, label)`, not `menu-item-<label>`: `src/widgets/tests.rs:657`, `src/pages/macros.rs:1239`.

## context_menu

- 4 `with_context_menu(` (`src/diagram/mod.rs:308,431`, `src/pages/dpi.rs:719`, `src/widgets/dpi_scale.rs:244`), 7 `MenuEntry::item|sub` (`src/pages/buttons.rs`, `dpi.rs`).
- Swap: `MenuEntry::item(label, off, act)` -> `MenuItem::new(label, move |w, cx| act(w, cx)).off(off).into()`; `Separator` -> `Line` (no callers); `sub` is the same.
- Differs: its look is `Style::context_menu`.
- Tests: the page tests, such as the right-click pick in `src/pages/dpi.rs:1217`.

## Select

- 13 `Select::new`, 5 `Choice::new`, 2 `Divided::new` (`src/shell/mod.rs:218,517`), 10 `SelectState::new`/`PickerState::new`.
- Swap: `Select::new(&state).mini().placeholder("None")` -> `Select::new(id, entries, value).fill().kind(MINI).placeholder("None").on_change(|v, w, cx| ..)`.
- State, `SelectEvent`, `IndexPath`, `set_selected_index` and `set_selected_value` go: the page keeps the value, passes it in, and takes changes in `on_change`.
- `Choice` -> `Entry::Row` (`Row::off` for one that cannot be picked). `Divided::new(top, rest)` -> the top rows, `Entry::Line`, the rest. A divided list with only one part must start with `Entry::Line`, or it loses its 7 px blank at the top (`SelectLook::divided_top`; tavo's `Divided` gives even a single part a header).
- Add `.fill()` (tavo's always fills), and `.searchable(true)` on the sidebar picker (`src/shell/mod.rs:219`). `dot`, `list_width` stay. `sunken`, `flat`, `mini` -> `.kind(SUNKEN | FLAT | MINI)`.
- Tests: `src/shell/tests.rs:313,875` use the id `select-divider`; our line has none (for the list width use `NamedChild(select_id, "list")`). `shell/tests.rs:295` reads `SelectState::selected_value`. Also `src/widgets/tests.rs:245`.

## ColourPicker

- 2 calls: `src/fake/gallery.rs:245`, `src/pages/lighting.rs:855`.
- Swap: `ColourPicker::new(&state, &PRESETS)` -> `beals_widgets::ColourPicker::new(id, Rgba8::rgb(r, g, b)).presets(PRESETS.map(|[r, g, b]| Rgba8::rgb(r, g, b))).on_pick(..)`. The `ColourPicked` subscription becomes `on_pick`; `set_value` goes (pass the value each render). Delete `ColourPickerState`, `ColourPicked` and the app's `Hsv`.
- Keep `parse_rgb` and `hex_text` (the card's hex field, `src/pages/profiles_vm.rs:313`). Do not swap `parse_rgb` for `Rgba8::parse_hex`: that also takes 3, 4 and 8 digits.
- Differs: no `is_editing`. `typing()` in `lighting.rs` uses it so a sync does not move the card during a drag: set a flag of your own in `on_change`, clear it in `on_pick` (half-typed text is not covered). Handlers run deferred; keep in mind `set_colour`'s rule that the colour goes out before the card moves to a newly active profile. There is now `.disabled(bool)`, so `lighting.rs` need not show a preview instead. An incoming value is ignored during an edit and until the last one given out has come back.
- Typed hex: `on_change` at the 6th digit, `on_pick` at Enter or on leaving the field; closing mid-drag gives `on_pick`. With `on_pick` alone nothing is sent per keystroke.
- Tests: in `src/pages/lighting.rs`, `colour-square` -> `NamedChild(id, "square")`, `colour-hex` -> `"hex"`, `("colour-preset", 1)` -> `"preset-7AA2F7"`. In `src/widgets/colour_picker.rs`, drop `colours_survive_hsv` and `hues_are_true` (the library has its own); keep `hex_field_parses`.

## Not final: `Dialog`, `Slider`, `Card`, `SettingRow`, `Tag`, `TextInput`, `NumberField`, `notice`, `Banner`, `Checkbox`

| Widget | Calls in tavo |
|---|---|
| `Dialog` (`open_dialog`, `confirm`, `close_dialogs`, `dialog_is_open`, `without_enter`) | 30, in `dialogs/`, `fake/`, `pages/`, `shell/`, `widgets/tests.rs` |
| `Slider::new` | 3 |
| `Card::new` | 3 |
| `SettingRow::new` | 38, 34 of them in `pages/settings.rs` |
| `Tag::new` | 28 |
| `TextInput::new` | 16 |
| `NumberField::new` | 10, one inside `colour_picker.rs` |
| `notice(` | 6 |
| `Banner::new` | 4 |
| `Checkbox::new` | 5 |

## Left in `../tavo`

`battery_graph`, `device`, `device_tabs`, `dpi_scale`, `layer_card`, `onboard_diff`, `swatch`, `grid`, `split`, `list`, `tree`, `rail`, `page_rail`, `sidebar`, `title_bar`, `radio`, `empty`, `icon`, and "Save to mouse".

After each step, run all of `tavo-gui`'s tests: many modules outside `widgets/` render these widgets.
