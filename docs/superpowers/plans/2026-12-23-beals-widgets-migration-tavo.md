# Migrating tavo's widgets to `beals-widgets`

2026-12-23. Target app: `../tavo/crates/tavo-gui`. Library: `crates/beals-widgets`. Spec: `docs/superpowers/specs/2026-12-23-beals-widgets-design.md`. Look: `crates/beals-widgets/examples/looks/tavo.rs`.

Counts come from `git grep` in `../tavo/crates/tavo-gui/src`, without each widget's own file and comment lines. Paths starting with `src/` are under `../tavo/crates/tavo-gui/`. [suspected] marks what nobody checked against the code.

## Setup

- No release tag tavo pins has the crate yet (`../tavo/Cargo.toml:17-23` pins `v0.3.11`). After a release that has it, add `beals-widgets` there, move all `beals-*` to that tag, and use `.workspace = true` in `tavo-gui`.
- Copy `style()` and what it needs from `examples/looks/tavo.rs` into `src/theme/`, custom `Kind` constants included. Take the app's `Palette` instead of `Palette::dark()`, and use `Style::plain(cx.theme())`.
- Call `beals_widgets::set_style` at the end of `apply` in `src/theme/controller.rs`. `init` calls `apply`, so one call is enough.
- Keep `bare` (`src/widgets/button.rs:21`) for good: widgets that stay in the app use it (`device.rs`, `radio.rs`, `rail.rs` and more).
- `src/widgets/dimmed.rs` goes last, after `Slider`: `button`, `switch`, `segmented`, `menu`, `select`, `checkbox`, `slider` and `radio` in `src/widgets/` import its `self_dim`/`undim`. `radio.rs`, which stays, then asks `beals_widgets::is_dimmed()`. Until then a part with both moved and unmoved widgets is wrapped in both `Dimmed` types (`src/pages/header.rs:117`), or the unmoved ones are faded twice.
- "Save to mouse" stays in the app as a function: `Button::new(id).label("Save to mouse").icon(IconName::Cpu).icon_color(p.yellow)` (`src/pages/header.rs:203`, `src/fake/gallery.rs:144`, `src/widgets/tests.rs:127,238`).
- `SwitchFace::knob` is a `Background` (`.into()` on a colour). A look written out in full needs the new fields: `FocusRing::inside`, `SwitchLook::radius` (0 for a square theme) and `label_disabled`, `Look::open_selects`, `MenuLook::max_height`, `scrollbar`, `long` and `chevron_gap`, `CardLook::title_color`.

## Order
Setup, `tooltip`, `Spinner`, `beals_widgets::Dimmed` (beside the app's), `Button`, `Switch`, `Segmented`, `Popover`, `Menu` and `context_menu`, `Select`, `ColourPicker`. Then `Card`, `SettingRow`, `Banner`, `Checkbox`, `Tag`, `Slider` (then `dimmed.rs` goes), `TextInput` and `NumberField`, `notice`, `Dialog`. One step per commit.

## tooltip

- 12 `mono_tooltip(` calls and 1 `open_tooltip(` (`src/widgets/device.rs:299`).
- Swap: `mono_tooltip(text)` -> `beals_widgets::tooltip(text)`.
- Differs: keep `open_tooltip` (dev screens) in the app, calling `beals_widgets::tooltip`; in it, set `whitespace_nowrap`, which ours does not. The margin is 0.75 rem, as now.
- Tests: they find ours as `"tooltip"` as now, so `disabled_button_still_shows_its_tooltip` and the `tooltip()` helper in `src/pages/macros.rs` stay.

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
- The helper `segmented` (`src/pages/settings.rs:767`) can give the values themselves: `Segment::new(value, label)` and `Some(current)`, returning `Segmented<T>`; `on_change` then gets the value, not an index.
- The value is now `Option<V>`: drop `unwrap_or(usize::MAX)` in `src/pages/dpi.rs:795`, `macros.rs:859` and `lighting.rs:770`. Other defaults stay, inside `Some`.
- `.refuse(ix, why)` (3 calls, `settings.rs:965,979`) -> `segment.refused = Some(why.into())`. They are called on what the helper `segmented` returned, and ours takes its segments only in `new`: give the helper the reasons as an argument. `muted`, `fill`, `disabled` stay.
- Tests: segment ids are unchanged (`src/widgets/tests.rs:245,300`).

## Popover

- 3 `Popover::new` (`src/pages/buttons.rs:516`, `src/widgets/colour_picker.rs:262`, `src/widgets/device.rs:638`), 1 `popover_surface(` (`src/shell/problems.rs:123`).
- Swap (`src/widgets/device.rs:641-643`): `gap(px(-4.))` only when not in a bar and not upward (`!in_a_bar(at) && !upward`); upward -> `.side(Side::Above)`; not stacked -> `.min_w_0()` (these are its conditions for `offset`, `upward`, `shrinks`). `on_open_change` gets a `bool`, not `&bool`, and comes after the current update; `content` is `FnOnce`.
- `DeviceDropdown` can stay uncontrolled where no `open` is given, as in its test: on a pick, call `beals_widgets::close_popover(window, cx)` after `on_select`, in place of `state.dismiss`.
- Keep the app's `popover_surface` for `problems.rs`.
- Tests: `src/widgets/tests.rs:335,351` stay as they are, also the uncontrolled one: `open false` still comes after `device 1`.

## Menu

- 4 `Menu::button`: `src/fake/gallery.rs:338`, `src/pages/macros.rs:698,767`, `src/widgets/tests.rs:451`.
- Swap: `Menu::button(id, label, items)` -> `Menu::new(menu_id, Button::new(id).label(label).kind(Kind::GHOST).end_icon(IconName::ChevronDown), move |_| entries.clone())`. The closure is an `Fn` that runs at each opening, so it can't give away a `Vec` it captured: clone it (`MenuEntry` is `Clone`), or build it in the closure. A `MenuAction` goes in as `MenuItem::new(label, move |window, cx| action(window, cx)).into()`. `add_menu` (`macros.rs:754`) returns a `Menu<Button>`. For `.chip()` (`macros.rs:699`): `.kind(CHIP)`, no `end_icon`. `.disabled` goes on the button. Give the button the old id: tests click it.
- Differs: a pressed chip's fill is `selected`, not `panel_hover`.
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
- Differs: no `is_editing`. `typing()` in `lighting.rs` uses it so a sync does not move the card during a drag: keep a flag of your own from `on_open_change`: the card then stays as it is while the panel is open, also with half-typed text. `on_pick` comes only for a colour that changed, while today every drag ends in `ColourPicked`, whose handler (`set_colour`, `src/pages/lighting.rs:431-434`) calls `sync` when the colour is the same: so call `sync` from `on_open_change(false)` too, after clearing the flag, or the card keeps what it passed by while the panel was open (`lighting.rs:242-247`). Handlers run deferred; keep in mind `set_colour`'s rule that the colour goes out before the card moves to a newly active profile. There is now `.disabled(bool)`, so `lighting.rs` need not show a preview instead. An incoming value is ignored during an edit and until the last one given out has come back.
- Typed hex: `on_change` at the 6th digit, `on_pick` at Enter or on leaving the field; closing mid-drag gives `on_pick`. With `on_pick` alone nothing is sent per keystroke.
- Tests: in `src/pages/lighting.rs`, `colour-square` -> `NamedChild(id, "square")`, `colour-hex` -> `"hex"`, `("colour-preset", 1)` -> `"preset-7AA2F7"`. In `src/widgets/colour_picker.rs`, drop `colours_survive_hsv` and `hues_are_true` (the library has its own); keep `hex_field_parses`.

## Card, SettingRow, Slider, NumberField, Checkbox

- 3 `Card::new`, 38 `SettingRow::new` (34 in `pages/settings.rs`), 3 `Slider::new`, 10 `NumberField::new` (the one in `colour_picker.rs` goes with the colour picker), 5 `Checkbox::new`.
- Swap: the import only; every method the app uses has the same name and arguments.
- Tests: `slider-bar-container` (`pages/lighting.rs:1148`) and the number field tests (`src/widgets/tests.rs:540,547`) stay.

## Banner

- 4 calls (`pages/header.rs`, `lighting.rs`, the gallery).
- Swap: `.location(x)` -> `.detail(x)`; add `.icon(IconName::CircleAlert)`, as ours draws none unasked. `action` takes our `Button`.

## Tag

- 28 calls.
- Swap: `Tag::new(TagKind::X, text)` -> `beals_widgets::Tag::new(kind, text)`. `Neutral` -> `Kind::DEFAULT`; `Success`, `Warning`, `Danger` -> the same in `Kind`; `Accent`, `SetHere`, `SetIn`, `InheritedFrom`, `ActiveNow`, `ListKind`, `ListKindSelected`, `OnMouse`, `InSoftware`, `UsedBy` -> the look's constant of that name (`tavo::SET_HERE`).
- `SetIn` also needs `.dot(p.accent)`.
- `.mono()` is a kind: `Neutral` -> `tavo::TAG_MONO`, `Warning` -> `tavo::WARNING_MONO` (`pages/buttons.rs:564` picks between the two). `icon` stays.

## TextInput

- 16 calls.
- Swap: `TextInput::new(&s)` -> `beals_widgets::Input::new(&s)`; `.sunken()` -> `.kind(tavo::SUNKEN)`; `prefix_icon` and `disabled` stay.
- `input.rs`'s `pass_on_if_disabled` and `focus_on_press` go with `number.rs`: ours do both.

## notice

- 6 calls.
- Swap: the app keeps `notice()` and `NoticeKind`, and its body becomes `beals_widgets::notice(Notice { icon: Some(Icon::new(icon)), detail, ..Notice::new(kind, title) }, window, cx)`. `Info`, `Warning`, `Error` -> `Kind::DEFAULT`, `WARNING`, `DANGER`. `Icon::new` there is the kit's `gpui_kit::component::Icon`; `src/widgets/notice.rs:9` imports the app's own `Icon`.
- Tests: ours has no `notice-close` id: cut that end of `src/widgets/tests.rs:962`. `notice` stays.

## Dialog

- 30 calls: `open_dialog` (4 dialogs and the gallery), `confirm` (`dialogs/confirm.rs`, `delete_profile.rs`, `pages/settings.rs`, `macros.rs`), `without_enter`, `close_dialogs` (`shell/mod.rs:366`), `dialog_is_open`.
- Swap: `open_dialog(window, cx, DialogSpec { .. })` -> `beals_widgets::open_dialog(dialog, window, cx)` (the order changed). Start from `Dialog::new(title, body)` and set fields: `confirm: Some((label, kind))` -> `Some(Confirm { label, kind: Some(kind), on_press })`, where `on_press` is the old `on_confirm`; `width` -> `Some(width)` (default 460). `left`, `live`, `handle`, `enter_needs_focus` and `DialogNow` stay; `DialogBody`, `DialogLive` -> `Body`, `Live`. `close_dialogs`, `dialog_is_open`, `without_enter`, `DialogHandle` are the same.
- Delete the app's `dialog::bind_keys` and its call (`src/widgets/mod.rs:141`).
- The app keeps `ConfirmSpec` and `confirm()`: they build a `Dialog` with the text and item rows as body, `Kind::DANGER` when destructive, `enter_needs_focus: destructive || enter_needs_focus`, and `look: Some(Rc::new(move |l| { l.header.body.top = px(2.); l.header.body.bottom = below; }))`.
- Differs: a dialog that a confirm opens now stays open when that confirm closes its own.
- Tests: `dialog-confirm` and `dialog-cancel` stay. In `src/widgets/tests.rs:662-958`, those that build a `DialogSpec` (`:681,775,828`) need the new shape; most of what they check the library now tests itself.

## Settings pages

Pages built with `beals-gui` (the app has none): `Controls::new().with_widgets()`, feature `widgets`.

## Left in `../tavo`

`battery_graph`, `device`, `device_tabs`, `dpi_scale`, `layer_card`, `onboard_diff`, `swatch`, `grid`, `split`, `list`, `tree`, `rail`, `page_rail`, `sidebar`, `title_bar`, `radio`, `empty`, `icon`, and "Save to mouse".

After each step, run all of `tavo-gui`'s tests: many modules outside `widgets/` render these widgets.
