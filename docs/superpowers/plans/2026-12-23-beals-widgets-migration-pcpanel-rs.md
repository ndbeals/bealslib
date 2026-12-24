# PCPanel-rs widget migration to beals-widgets

2026-12-23. Move `../PCPanel-rs/crates/pcpanel-gui/src/widgets/` to `crates/beals-widgets` one widget at a time. The look must stay unchanged (`docs/superpowers/specs/2026-12-23-beals-widgets-design.md:7`).

Paths without a crate are under `../PCPanel-rs/crates/pcpanel-gui/src/`. Counts come from `git grep` there, without each widget's own file. [suspected] marks what nobody checked against the code.

## Setup

- Move from `gpui-kit` 0.11.0 to 1.1 first (`2026-12-23-gpui-kit-1.1-upgrade-pcpanel-rs.md`).
- `v0.3.14` is the first release tag with the crate; `Picker` came after it. All `beals-*` are on `v0.3.2` (`../PCPanel-rs/Cargo.toml:59-66`): add `beals-widgets` and move them all to one tag.
- Copy `style()` and what it needs from `examples/looks/pcpanel.rs`. Take `theme/palette.rs`'s `Palette` instead of `Palette::dark()`, and `Style::plain(cx.theme())`.
- Call `beals_widgets::set_style` at the end of `set_palette` (`theme/palette.rs:287`). `theme::init` calls it, so one call is enough.
- Add `icon(PcIcon) -> Icon`: `Icon::empty().path(icon.path())`.
- The line height of 1.3 stays the app's to set, for its whole window as now (the `RootPlugin` in `theme/mod.rs`). The look sets none, and its sizes are right only with it.
- `SwitchFace::knob` is a `Background` (`.into()` on a colour). A look written out in full needs the new fields: `FocusRing::inside`, `SwitchLook::radius` and `label_disabled`, `Look::open_selects`, `MenuLook::max_height`, `scrollbar`, `long` and `chevron_gap`, `CardLook::title_color`.
- The look names the kit's `icons/chevron-down.svg` and `chevron-right.svg`. Put the `PcIcon` paths there, or the kit's chevrons show instead of the app's [suspected: they differ to the eye].

## Order

`tooltip`, `Spinner`; `Button`, `IconButton`; `Switch`, `Segmented`; `Card`, `SettingRow`, `Banner`, `Tag`; `Popover`, `Select`, `Menu`, `ColourPicker`; `Slider`, `Input`, `Notice`, `Dialog`. One step per commit.

`app_picker.rs` becomes `Picker`. Left in `../PCPanel-rs`: `bottom_bar.rs`, `connection_badge.rs`, `history_buttons.rs`, `status_dot.rs`, `micro_label.rs`.

## tooltip

- 16 free `tooltip(` calls, besides `IconButton::tooltip`.
- Swap: `crate::widgets::tooltip(t)` -> `beals_widgets::tooltip(t)`.
- Differs: drawn from `Style::tooltip`, not the kit's tooltip. Tests find it as `"tooltip"`.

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
- Differs: `on_change` gets `&bool`, so `*on` in the closures. Four pass `callback(cx, ..)`, which takes the value itself (`settings/focus_override.rs:488`, `looks/inspector.rs:225`, `looks/mod.rs:413`, `notification_lights.rs:407`): `let set = callback(cx, ..);`, then `.on_change(move |on, window, cx| set(*on, window, cx))`. `assignments/fields/basic.rs:79` passes on a handler of its caller: the same. A focus ring.
- Tests: `widgets/tests.rs:113`, `advanced/tests.rs:695`, `assignments/tests/recorder.rs:87`.

## Segmented

- 23 calls.
- Swap: keep the `segments(..)` helper in the app, returning `Vec<beals_widgets::Segment<T>>` (`Segment::new(value, label)`). `new`, `disabled`, `on_change` (also for the active one) and item ids stay.
- Differs: keyboard focus ring.
- Tests: `widgets/tests.rs:122`, `curves/tests.rs:93`, `assignments/tests/forms.rs:308`.

## Card

- 8 `Card::new` in 5 files.
- Swap: `crate::widgets::Card::new().pad()` -> `beals_widgets::Card::new()`; without `pad()` (`gallery.rs:443`) add `.p_0()`. Layout calls on it stay.

## SettingRow

- 8 calls in 3 files. One is the helper `row(label)` (`settings/ui.rs:145`), which most settings tabs use.
- Swap: `.sub(t)` -> `.hint(t)`, also on every `row(..)` in `settings/` (about 70); `new`, `disabled` and `control` stay. The app keeps `stack()`. `Toast::sub` is another one and stays.

## Banner (`hint`, `hint_box`)

- 7 calls in 5 files.
- Swap: `hint(p, text)` -> `Banner::new(text)`; `hint_box(p).text_color(c).child(t)` -> `Banner::new(t).text_color(c)`. Children go under the text, not after it on the line (only `gallery.rs:631`).
- A banner has no id: wrap the one in `settings/discord.rs:188` in `div().id("discord-error").test_support()`.
- `not_available_tag(p, id)`: the app keeps it, or adds a tag kind with its sizes to its `style()` and returns a `Tag` with `.id(id)`. `NOT_AVAILABLE` and `START_WITH_WINDOWS_UNAVAILABLE` stay.

## Tag (`Chip`)

- 18 `Chip::new/add` in 9 files, and `Chip::toggle`.
- Swap: `Chip::new(id, l)` -> `Tag::new(Kind::DEFAULT, l).id(id)`; `.mono(true)` -> kind `pcpanel::MONO`; `.drag(true)` -> kind `pcpanel::DRAG` and `.icon(icon(PcIcon::Grip))`; `Chip::add` -> `pcpanel::ADD` and `.icon(icon(PcIcon::Plus))`; `Chip::toggle(id, l, on)` -> `pcpanel::TOGGLE` and `.toggled(on)`. `suffix`, `disabled`, `on_click`, `on_remove` stay.
- The look names the app's `icons/pc/x.svg` for the remove button: the asset stays.
- Differs: clickable chips and each remove button are Tab stops with a ring.
- Tests: ids stay, also `NamedChild(id, "remove")`.

## Popover

- 14 `Popover::new`, 11 `Popovers::new`.
- The big change: `Popovers` (one open per page, `Opened`/`Closed`, one search field) goes. Each of ours keeps its own state by its id; Escape or a press outside closes it and gives the focus back.
- Swap: `Popover::new(id, &popovers).placement(Placement::BelowEnd).trigger(t).content(c)` -> `beals_widgets::Popover::new(pop_id).at_end().trigger(button).content(move |window, cx| ..)`. `BelowStart` is the default; `AboveStart` -> `.side(Side::Above)`.
- The trigger must be `Selectable + IntoElement`: a `Button`, or the `Tag` that a `Chip::add` is by then. Two are a plain `Div`: `add_button` (`assignments/picker.rs:294`) and the tile with the pencil (`control/overlay_icon.rs:64`). Each becomes a small element of the app's own that implements `Selectable`, or a `Button` with a kind of its own. Give the button the old id (tests click it) and the popover another.
- Content is made only while open: drop the `is_open` check around it. It is `FnOnce + 'static`.
- Ours draws a surface, and the app's panels draw their own: `.look(|look| look.surface = Surface::default())`.
- `width`: set it in the content, as wide as now (280 or 300): a popover without `row` doesn't take its trigger's width. Every one of the app's without `row` sets a width, so nothing is lost. `on_open(f)` (5 popovers: `advanced/activation.rs:296`, `assignments/fields/apps.rs:120`, `device.rs:241`, `control/overlay_icon.rs:166`, `settings/ui.rs:275`) -> `on_open_change(move |open, window, cx| if open { f(window, cx) })`. `disabled` and `block` are used by selects and colour pickers only.
- `row(row)` (`assignments/fields/apps.rs:115`, `device.rs:239`) means what the app's does: the trigger goes at the end of `row`, and the panel opens under the whole row and is as wide as it. The trigger can be a `Tag` (`Chip::add`).
- Content closes its popover (`activation.rs`, `overlay_icon.rs`, `fields/apps.rs`, `assignments/picker.rs`) with `beals_widgets::close_popover(window, cx)`; no flag is needed.
- `close_popovers(window, cx)` closes every open popover, select, menu, right-click menu and colour picker of the window. It replaces each `popovers.update(cx, |p, cx| p.close(window, cx))` from outside a popover: on navigation, on a profile change, when a page is covered, and when the completion panel opens (`assignments/editor.rs:67`). `ActionEditor::close_all` and the pages' `close_popovers` stay for what else they do: `close_all` also closes the completion panel and ends a key recording (`close_transient`). No ids with the profile in them. One that is not drawn any more also closes by itself.
- `PopoversEvent::Closed` makes an undo checkpoint (`lighting/mod.rs`, `lighting/control_lighting.rs`) or emits `EditEnded` (`assignments/editor.rs`). That becomes `on_open_change(false)`, on `Popover`, `Select`, `Menu` and `ColourPicker`. It comes once for every closing: Escape, a press outside, the trigger, a choice, `close_popover(s)`, the app's own `.open(false)`, or the widget going away. On all four it comes after the current update, as `Closed` does now: after `on_change`, the item's action, `on_pick`, and what a popover's content does in the same press. A checkpoint there so comes after the edit, and one undo step per visit works as now.
- Not when the window itself closes: there is no window left for the handler. With a popover open at that moment, the undo step stays open in the daemon, and the next edit can join it. Send a checkpoint when the window closes too, from an `on_window_should_close` of the app's own, which `beals-window-state` leaves free (the one at `window_state.rs:107` goes with the move to it): in `on_window_closed` (`main.rs:128`) the app already quits [read in the code, not tried; nor whether the app has the same gap today, or the daemon ends the step itself when the app goes].
- An app that closes a popover itself and also makes a checkpoint there gets two: `lighting/mod.rs:233`, `lighting/control_lighting.rs:142`, `control/mod.rs:145,387`. That is so now too, and a second one only ends a run of edits that has ended. Keep the app's own: it also counts when nothing was open. Don't add one beside an `.open(false)`.
- A press outside only closes it, as now: the look has `PopoverLook::blocks`.
- `app_picker.rs` becomes `Picker`, which has its own search field: `.bare().focused()` in a `Popover`. `assignments/picker.rs` stays and takes its query from `Popovers`. Give it an `InputState` of its own (pass it to `Popover::focus`), or keep the app popover for it. Until then `Popovers` and `search_field` stay.
- In a kit dialog, Escape and Enter behave as now: Escape closes only the popover, and Enter does not confirm the dialog.
- Tests: all that ask `Popovers` (`is_open`, `any_open`, `open`, `toggle`), in `widgets`, `advanced`, `assignments`, `control`, `home`, `lighting`, `settings` and `shell`. Also `widgets/tests.rs:858` (the dialog case). The id `popover-panel` goes.

## Select (`PcSelect`)

- 42 calls.
- Swap: `PcSelect::new(id, &popovers, options, value).micro_label("PROFILE").block(true).placement(Placement::AboveStart)` -> `Select::new(id, entries, value).prefix("PROFILE").fill().side(Side::Above)`.
- `placeholder`, `searchable`, `disabled`, `on_change` stay. A select has no `on_open`: `on_open(f)` -> `on_open_change(move |open, window, cx| if open { f(window, cx) })`, at nine selects (`assignments/fields/basic.rs:141,251`, `fields/device.rs:137,176`, `forms/open.rs:231`, `lighting/targets.rs:230`, `lighting/visualizer.rs:486`, `settings/notification_lights.rs:453,472`). `panel_width` -> `list_width`. `allow_custom(true)` -> `custom(|s| s.to_string())`. `footer(label, f)` with `footer_icon(i)` -> `footer(label, Some(icon(i)), f)` (the default icon is `PcIcon::Plus`).
- Keep `SelectOption`, `from_choice` and `not_available_option` in the app, with one function from them to `Vec<Entry>`: `hint` -> `Row::detail`, `badge` stays, `font` -> `family`, `disabled` -> `off`, `status(kind)` -> `dot: Some(kind.color(p))`. `group`: add `Entry::Heading` where it changes and `Entry::Line` where an ungrouped option follows a group.
- A `String` value no option has: the app shows it as itself, ours shows the placeholder. Pass a non-empty one as `.placeholder(value)`; this look draws it like a value.
- Differs: search also looks at `detail`; arrows, Home, End and typed letters work.
- Ids: trigger, rows, `+custom`, `+footer` as before; the list is `NamedChild(id, "list")`.
- Tests: `widgets/tests.rs:521,531,565,795,814,899,1141`, `assignments/tests/forms.rs:662`, `control/tests.rs:796`; `home/tests.rs:341` opens one through `Popovers` (click it).

## Menu (`MoreMenu`)

- 3 `MoreMenu::new`, 6 `MenuItem::new`. `MenuPanel` has no outside use.
- Swap: `MoreMenu::new(id, &popovers, items).on_select(f)` -> `Menu::new(menu_id, Button::new(id).kind(pcpanel::MORE).icon(icon(PcIcon::MoreVertical)).name("More"), move |_| entries.clone()).at_end()`. The closure is an `Fn` that runs at each opening, so it can't give away a `Vec` it captured: clone it (`MenuEntry` is `Clone`), or build it in the closure.
- Each item carries its action: `MenuItem::new(label, move |w, cx| f(value.clone(), w, cx))`, with `f` in an `Rc`. `danger()` -> `.kind(Kind::DANGER)`; `separator_before` -> a `MenuEntry::Line` before it.
- Ids: items are `NamedChild(menu_id, label)`, not `NamedChild("menu-item", label)`.
- Tests: `widgets/tests.rs:510`, `advanced/tests.rs:250,274,289`.

## ColourPicker (`ColorPicker`)

- 20 calls.
- Swap: `ColorPicker::new(id, &popovers, c).label(l).alpha(true).on_change(f)` -> `ColourPicker::new(id, Rgba8 { r, g, b, a }).label(l).alpha(true).presets(LED_PALETTE.map(|c| Rgba8::rgb(c.r, c.g, c.b))).on_change(f)`.
- `LED_PALETTE` moves to the app; without `presets` none show. Convert between `ColorA` and `Rgba8`. `to_hex`, `parse_hex` -> `Rgba8::hex`, `Rgba8::parse_hex`.
- `swatch_size(px(n))` (`gallery.rs:971`, `settings/looks/inspector.rs:378`) -> `.look(move |l| { l.swatch.shape.width = Some(px(n)); l.swatch.shape.height = Some(px(n)); })`.
- `on_change` means the same: every new colour, also while dragging; pass it back as the value. `on_pick` is new: the end of a drag or key press, Enter in the hex field or leaving it with a full colour (a short one such as "f80" counts only at Enter, as now), a preset, closing mid-edit. Never set the value with it: after an undo during a typed edit it carries the typed colour. For one checkpoint per visit, as now, use `on_open_change(false)`, which comes after the last `on_pick`.
- Differs: the state is inside the widget; a value that comes in during a typed edit waits until Enter or leaving the field. Arrows move the square and the strips.
- Tests: part `sv` is now `square` (`widgets/tests.rs:663`); `hue`, `alpha`, `preset-RRGGBB` stay. `:707` and `:755` read the hex field through `Popovers`: click `hex` and check `on_change`, or drop them for the library's own. `color_picker.rs`'s unit tests go.

## Slider (`PcSlider`)

- 9 calls in 7 files.
- Swap: `PcSlider::new(&state)` -> `beals_widgets::Slider::new(&state)`; `disabled` stays. `SliderState` and its events are untouched.
- Differs: a Tab stop with a ring; arrows, Home, End and Page keys move it, and each press sends `Change` then `Release`, so it is an undo step of its own.

## Input (`PcInput`, `PcField`)

- 19 `PcField::new` in 8 files, 18 `PcInput::new` in 8.
- Swap: `PcInput::new(&s).mono(m)` -> `Input::new(&s).kind(if m { pcpanel::MONO } else { Kind::DEFAULT })`; `PcField::new(label, &s)` -> `Input::new(&s).kind(pcpanel::FIELD).label(label)`. `disabled` stays. No `NumberField`: the app's number fields keep `parse_clamped` and their subscriptions.
- The kit inputs used bare in the top bar, the pickers and `settings/ui.rs`'s `field_box` (`num_box`, `text_box`) stay.
- Differs: a press on a field's padding or label now focuses it; focus that lands on a disabled field moves on.

## Notice (`toast`)

- 45 `toast::show` and `Toast::new` calls in 18 files.
- The app keeps `toast.rs`'s `Toast`, `ToastKind`, `show`, the "Report this" action on errors and `report_prefill`; only the body of `Toast::show` changes, so no caller does.
- Swap: `notice(Notice { detail: sub, action, stays: !autohide, ..Notice::new(kind, text) }, window, cx)`. `Info`, `Success`, `Error` -> `Kind::DEFAULT`, `SUCCESS`, `DANGER`; the action is a `NoticeAction { label, on_click }`.
- In the copied look, make the default kind's dot `p.idle` (it says `p.text_3`, which differs in the light palette).
- Differs: the shadow is the kit's, weaker than the app's (kit 1.1 allows no other).
- Tests: `toast-message`, `toast-sub`, `toast-action` -> `notice`, `notice-detail`, `notice-action` (`widgets`, `settings`, `shell`, `advanced` and `report` tests).

## Dialog

- 27 `dialog::open/close/confirm/prompt_text` calls in 14 files.
- The app keeps `dialog.rs` as helpers over ours: `DialogSpec`, `ConfirmSpec`, `PromptSpec`, `confirm`, `prompt_text`, `actions` and `close`. `close` takes the dialog's `handle` (clone it before `open_dialog`) and calls `handle.close(window, cx)`, at its seven calls outside `widgets/`. Not `window.close_dialog(cx)`: the dialog then answers `false` too, but a select or popover that is open in it can still be used until it has faded out.
- `open`: `Dialog::new(heading, body)` with `width`, `confirm: None`, `cancel: None` for a body with its own buttons, then `open_dialog(dialog, window, cx)`.
- `confirm`: `confirm: Some(Confirm { label, kind: Some(..), on_press: None })`, `cancel: Some(cancel_label)`; the `Task<bool>` is the answer, so `Reply` goes. `ButtonVariant` -> `Kind`.
- `prompt_text`: the same with `live` giving `DialogNow { title: heading.clone(), confirm: Some(label), enabled: !blank, alone: false }` (asked again at the confirm, so a blank one stays open). It has no default, so write all four fields (`crates/beals-widgets/src/dialog.rs:69-76`); `title` replaces the dialog's. Read the input after `true`. `PromptForm` goes; keep the deferred focus and select-all.
- Both add `look: Some(Rc::new(narrow_dialog))`, copied from the example's look: text and buttons stay 80 narrower than the dialog, as now. Not for `dialog::open`.
- `on_enter` and `on_dismiss` are gone: await the answer. Two dialogs have one button, inside the body: "Done" in `panel_test` and the one in `onboarding`. It can stay there:
  `confirm: None`, `cancel: None` and `enter_closes: true`, and the button closes with a clone of the dialog's `handle` (`handle.close(window, cx)`). The answer is then always `false`.
  Whether it moves to the footer, as `confirm: Some(Confirm::new(..))`, is the owner's choice and no step of the move.
  - `report/mod.rs`: call `form.dismissed()` after the await (it only clears `open`). Enter still does nothing.
  - `panel_test/mod.rs`: `test.close(cx)` after the await, whatever the answer. Enter still closes.
  - `onboarding`: `acknowledge_onboarding` after the await: closing it in any way still acknowledges.
  - `settings/leave.rs` ("Unsaved changes"): set `enter_closes`, so Enter closes it and stays on the page, as now.
- Differs: a held Enter is one press. Only the body scrolls, without a scrollbar (the whole dialog scrolled, with one). Enter on a focused Cancel cancels.
- Tests: `confirm-ok`, `prompt-ok` -> `dialog-confirm`; `panel-test-done` and `onboarding-ok` stay while their buttons are in the body; `confirm-cancel`, `prompt-cancel` -> `dialog-cancel` (`widgets/tests.rs`, `settings/tests/general.rs`, `looks.rs`, the `onboarding`, `panel_test` and `shell` tests). `widgets/tests.rs:1247` (`on_dismiss`) goes; `dialog.rs`'s unit tests change with the helpers.

## Picker (`AppPicker`)

- 5 places besides the gallery and the tests: `assignments/fields/apps.rs:92`, `assignments/fields/device.rs:215`, `settings/ui.rs:286`, `advanced/activation.rs:313`, `control/overlay_icon.rs:88`.
- Swap: `AppPicker::new(&popovers, items)` -> `Picker::new(id, items)`, with `.focused()` in a popover. `.multi(true)` goes: a picker with `on_change` is for several, one with `on_pick` for one. `.bare(true)` -> `.bare()`. `placeholder` and `empty_text` stay.
- Keys are `SharedString`, not `String`: in `selected`, `on_pick` and `on_change`. The app's own functions over them (`target_key`, `target_from_key`, `merge_picked`) stay.
- `PickerItem`: `sub` -> `detail`; `exe` -> `image`, which the app reads with its `exe_icon`, before it makes the picker and for all items, not only the found ones. `from_choice` becomes a function of the app.
- On a pick the popover stays open: call `beals_widgets::close_popover(window, cx)` where `popovers.close` is called now.
- Differs: Up, Down and Enter work, Enter takes the first one found. The app's icon for the search is `PickerLook::search_icon`.
- Tests: `widgets/tests.rs:574`. A row is `NamedChild(<picker's id>, <key>)`; the ids `picker` and `picker-list` go.

## Checkbox and settings pages

- `Checkbox`: the app has none; the look's is made up.
- Settings pages built with `beals-gui` (the app has none): `Controls::new().with_widgets()`, feature `widgets`.
