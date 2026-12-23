# PCPanel-rs widget migration to beals-widgets

2026-12-23. Move `../PCPanel-rs/crates/pcpanel-gui/src/widgets/` to `crates/beals-widgets` one widget at a time. The look must stay unchanged (`docs/superpowers/specs/2026-12-23-beals-widgets-design.md:7`).

Paths without a crate are under `../PCPanel-rs/crates/pcpanel-gui/src/`. Counts come from `git grep` there, without each widget's own file. [suspected] marks what nobody checked against the code.

## Setup

- Move from `gpui-kit` 0.11.0 to 1.1 first (`2026-12-23-gpui-kit-1.1-upgrade-pcpanel-rs.md`).
- No release tag has the crate yet. All `beals-*` are on `v0.3.2` (`../PCPanel-rs/Cargo.toml:59-66`): after a release that has it, add `beals-widgets` and move them all to that tag.
- Copy `style()` and what it needs from `examples/looks/pcpanel.rs`. Take `theme/palette.rs`'s `Palette` instead of `Palette::dark()`, and `Style::plain(cx.theme())`.
- Call `beals_widgets::set_style` at the end of `set_palette` (`theme/palette.rs:287`). `theme::init` calls it, so one call is enough.
- Add `icon(PcIcon) -> Icon`: `Icon::empty().path(icon.path())`.
- The look names the kit's `icons/chevron-down.svg` and `chevron-right.svg`. Put the `PcIcon` paths there, or the kit's chevrons show instead of the app's [suspected: they differ to the eye].

## Order

`tooltip`, `Spinner`; `Button`, `IconButton`; `Switch`, `Segmented`; `Popover`, `Select`, `Menu`, `ColourPicker`; then those that are not final.

Left in `../PCPanel-rs`: `app_picker.rs`, `bottom_bar.rs`, `connection_badge.rs`, `history_buttons.rs`, `status_dot.rs`, `micro_label.rs`.

## tooltip

- 16 free `tooltip(` calls, besides `IconButton::tooltip`.
- Swap: `crate::widgets::tooltip(t)` -> `beals_widgets::tooltip(t)`.
- Differs: drawn from `Style::tooltip`, not the kit's tooltip. No test depends on it.

## Spinner

- 10 calls; most have their own size and width.
- Swap: `Spinner::new(size, width).id(id)` -> an app helper making `beals_widgets::Spinner::new(id).look(SpinnerLook { size, draw: SpinnerDraw::Ring { width, track: p.line, arc: p.accent } })`. The look's default is 22 / 2.5.
- Differs: the id is required (the app's default is `"spinner"`).

## Button and IconButton

- 59 `PcButton::new`, 11 `IconButton::new`, 60 `ButtonVariant::` outside `button.rs`.
- Swap: `PcButton::new(id).variant(ButtonVariant::Primary).icon(PcIcon::Check).label("Save")` -> `Button::new(id).kind(Kind::PRIMARY).icon(icon(PcIcon::Check)).label("Save")`.
- `IconButton::new(id, i).size(IconButtonSize::Sm)` -> `Button::icon_only(id, icon(i)).size(pcpanel::SMALL)`.
- `Default`, `Primary`, `Ghost`, `Danger`, `GhostDanger` -> `Kind::DEFAULT`, `PRIMARY`, `GHOST`, `DANGER`, `DANGER_GHOST`; `ConfirmSpec::confirm_variant` (`dialog.rs`) becomes a `Kind`.
- `PcButton::icon_only(true)` (`gallery.rs:378`, `home/top_bar.rs:105`) -> `.size(pcpanel::SQUARE)` without a label (ours would draw it) and with `.name(..)`.
- `icon_color`, `icon_size`, `disabled`, `loading`, `on_click` stay. `loading` still leaves the click on.
- `style()` sets `press_moves_focus`: a press on a button takes the focus from a text field, which saves its text at that. Without it, Save would leave out the last typed value.
- Differs: keyboard focus with a ring (the spec's one visible change). A disabled icon button now shows its tooltip (undo, redo). A button without label, tooltip or name warns in debug builds.
- Tests: ids still work (`control/tests.rs:1212`, the `bar` module of `widgets/tests.rs`).

## Switch (`Toggle`)

- 19 calls.
- Swap: `Toggle::new(id, on).size(ToggleSize::Sm)` -> `Switch::new(id, on).kind(pcpanel::SMALL)`; `Lg` -> `pcpanel::LARGE`, `Md` -> nothing.
- Differs: `on_change` gets `&bool`; a focus ring.
- Tests: `widgets/tests.rs:113`, `advanced/tests.rs:695`, `assignments/tests/recorder.rs:87`.

## Segmented

- 23 calls.
- Swap: keep the `segments(..)` helper in the app, returning `Vec<beals_widgets::Segment<T>>` (`Segment::new(value, label)`). `new`, `disabled`, `on_change` (also for the active one) and item ids stay.
- Differs: keyboard focus ring.
- Tests: `widgets/tests.rs:122`, `curves/tests.rs:93`, `assignments/tests/forms.rs:308`.

## Popover

- 14 `Popover::new`, 11 `Popovers::new`.
- The big change: `Popovers` (one open per page, `Opened`/`Closed`, one search field) goes. Each of ours keeps its own state by its id; Escape or a press outside closes it and gives the focus back.
- Swap: `Popover::new(id, &popovers).placement(Placement::BelowEnd).trigger(t).content(c)` -> `beals_widgets::Popover::new(pop_id).at_end().trigger(button).content(move |window, cx| ..)`. `BelowStart` is the default; `AboveStart` -> `.side(Side::Above)`.
- The trigger must be `Selectable + IntoElement`: a `Button`. A plain `Div` or `Chip::add` needs one. Give the button the old id (tests click it) and the popover another.
- Content is made only while open: drop the `is_open` check around it. It is `FnOnce + 'static`.
- Ours draws a surface, and the app's panels draw their own: `.look(|look| look.surface = Surface::default())`.
- `width`: set it in the content (there is no "as wide as the trigger"). `on_open(f)` -> `on_open_change`, when `open`. `disabled`: disable the button. `block`: `w_full` on both.
- Missing: `row(..)` (`assignments/fields/apps.rs:115`, `device.rs:239`): put the button in the row; the panel then hangs at the button.
- Missing: content cannot close it. Where it does (`activation.rs`, `overlay_icon.rs`, `fields/apps.rs`, `assignments/picker.rs`), keep a flag, pass `.open(flag)` with `.on_open_change`, and clear it.
- Pages also close popovers from outside, on navigation and profile change (`close_popovers`, `close_all`). Only `Popover` can be closed so; `Select`, `Menu` and `ColourPicker` cannot. Put the profile id into their ids, which drops the kept state [suspected]. Leaving a page drops it with the elements; covering the page does not [suspected].
- `PopoversEvent::Closed` makes an undo checkpoint (`lighting/mod.rs`, `lighting/control_lighting.rs`) or emits `EditEnded` (`assignments/editor.rs`). Do that in a select's `on_change`, a menu item's action, a colour picker's `on_pick`, or `on_open_change(false)` (not called when the app clears the flag itself). That is one undo step per pick, not per visit.
- A press outside only closes it, as now: the look has `PopoverLook::blocks`.
- `app_picker.rs` stays in the app and takes its query from `Popovers`, as does `assignments/picker.rs`. Give them an `InputState` of their own (pass it to `Popover::focus`), or keep the app popover for them. Until then `Popovers` and `search_field` stay.
- In a kit dialog, Escape and Enter behave as now: Escape closes only the popover, and Enter does not confirm the dialog.
- Tests: all that ask `Popovers` (`is_open`, `any_open`, `open`, `toggle`), in `widgets`, `advanced`, `assignments`, `control`, `home`, `lighting`, `settings` and `shell`. Also `widgets/tests.rs:858` (the dialog case). The id `popover-panel` goes.

## Select (`PcSelect`)

- 40 calls.
- Swap: `PcSelect::new(id, &popovers, options, value).micro_label("PROFILE").block(true).placement(Placement::AboveStart)` -> `Select::new(id, entries, value).prefix("PROFILE").fill().side(Side::Above)`.
- `placeholder`, `searchable`, `disabled`, `on_open`, `on_change` stay. `panel_width` -> `list_width`. `allow_custom(true)` -> `custom(|s| s.to_string())`. `footer(label, f)` with `footer_icon(i)` -> `footer(label, Some(icon(i)), f)` (the default icon is `PcIcon::Plus`).
- Keep `SelectOption`, `from_choice` and `not_available_option` in the app, with one function from them to `Vec<Entry>`: `hint` -> `Row::detail`, `badge` stays, `font` -> `family`, `disabled` -> `off`, `status(kind)` -> `dot: Some(kind.color(p))`. `group`: add `Entry::Heading` where it changes (uppercase it yourself) and `Entry::Line` where an ungrouped option follows a group.
- A `String` value no option has: the app shows it as itself, ours shows the placeholder. Pass a non-empty one as `.placeholder(value)`; this look draws it like a value.
- Differs: search also looks at `detail`; arrows, Home, End and typed letters work.
- Ids: trigger, rows, `+custom`, `+footer` as before; the list is `NamedChild(id, "list")`.
- Tests: `widgets/tests.rs:521,531,565,795,814,899,1141`, `assignments/tests/forms.rs:662`, `control/tests.rs:796`; `home/tests.rs:341` opens one through `Popovers` (click it).

## Menu (`MoreMenu`)

- 3 `MoreMenu::new`, 6 `MenuItem::new`. `MenuPanel` has no outside use.
- Swap: `MoreMenu::new(id, &popovers, items).on_select(f)` -> `Menu::new(menu_id, Button::new(id).kind(pcpanel::MORE).icon(icon(PcIcon::MoreVertical)).name("More"), move |_| entries).at_end()`.
- Each item carries its action: `MenuItem::new(label, move |w, cx| f(value.clone(), w, cx))`, with `f` in an `Rc`. `danger()` -> `.kind(Kind::DANGER)`; `separator_before` -> a `MenuEntry::Line` before it.
- Ids: items are `NamedChild(menu_id, label)`, not `NamedChild("menu-item", label)`.
- Tests: `widgets/tests.rs:510`, `advanced/tests.rs:250,274,289`.

## ColourPicker (`ColorPicker`)

- 20 calls.
- Swap: `ColorPicker::new(id, &popovers, c).label(l).alpha(true).on_change(f)` -> `ColourPicker::new(id, Rgba8 { r, g, b, a }).label(l).alpha(true).presets(LED_PALETTE.map(|c| Rgba8::rgb(c.r, c.g, c.b))).on_change(f)`.
- `LED_PALETTE` moves to the app; without `presets` none show. Convert between `ColorA` and `Rgba8`. `to_hex`, `parse_hex` -> `Rgba8::hex`, `Rgba8::parse_hex`.
- `swatch_size(px(n))` (`gallery.rs:971`, `settings/looks/inspector.rs:378`) -> `.look(move |l| { l.swatch.shape.width = Some(px(n)); l.swatch.shape.height = Some(px(n)); })`.
- `on_change` means the same: every new colour, also while dragging; pass it back as the value. `on_pick` is new: the end of a drag or key press, Enter or leaving the hex field, a preset, closing mid-edit. Never set the value with it: after an undo during a typed edit it carries the typed colour. For one checkpoint per visit, as now, use `on_open_change(false)`, which comes after the last `on_pick`.
- Differs: the state is inside the widget; a value that comes in during a typed edit waits until Enter or leaving the field. Arrows move the square and the strips.
- Tests: part `sv` is now `square` (`widgets/tests.rs:663`); `hue`, `alpha`, `preset-RRGGBB` stay. `:707` and `:755` read the hex field through `Popovers`: click `hex` and check `on_change`, or drop them for the library's own. `color_picker.rs`'s unit tests go.

## Not final: `Dialog`, `Slider`, `Card`, `SettingRow`, `Tag`, `Input`, `Notice`, `Banner`, `Checkbox`

| Ours | PCPanel-rs | Calls |
|---|---|---|
| `Dialog` | `dialog::open/close/confirm/prompt_text` | 27 in 14 files |
| `Slider` | `PcSlider::new` | 9 in 7 |
| `Card` | `Card::new` | 8 in 5 |
| `SettingRow` | `SettingRow::new` | 8 in 3 |
| `Tag` | `Chip::new/add` | 18 in 9 |
| `Input` | `PcField::new`, `PcInput::new` | 19 in 8, 18 in 8 |
| `Notice` | `toast::show`, `Toast::new` | 45 in 18 |
| `Banner` | `hint`, `hint_box` | 7 in 5 |
| `Checkbox` | none | 0 |

`Dialog`: the app's dialogs without an `on_enter` ("Unsaved changes", the introduction) close on Enter: set `enter_closes`.
