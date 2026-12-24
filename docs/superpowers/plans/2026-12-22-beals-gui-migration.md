# Moving the apps to beals-gui and beals-window-state

For whoever changes the apps; nothing there has been changed or tried. Read at alt-tab `f379aab`, tavo `ae0ef50`, PCPanel-rs `9b7cd6c`.

Their widgets: see the notes on [tavo](2026-12-23-beals-widgets-migration-tavo.md) and [PCPanel-rs](2026-12-23-beals-widgets-migration-pcpanel-rs.md). What gpui-kit 1.1 changes for
[PCPanel-rs](2026-12-23-gpui-kit-1.1-upgrade-pcpanel-rs.md) and [alt-tab](2026-12-23-gpui-kit-1.1-upgrade-alt-tab.md).

## First

| App | Needs |
|---|---|
| tavo | no gpui-kit change: it is on 1.1 |
| PCPanel-rs | gpui-kit 0.11 to 1.1, then a look at its volume overlay and its windows |
| alt-tab | gpui-kit 0.12 to 1.1 (its `Cargo.toml` asks for a look at the overlay before any bump). For the settings part also its config on `beals-config`: it has its own JSON Schema with `x-` keys now |

An app keeps its own `gpui-kit` entry at 1.1, so that cargo gives both one version. Start with tavo: smallest step, longest hand-written page.

Every app first moves all its `beals-*` pins to one tag that has `beals-gui`, `beals-widgets` and
`beals-window-state`: `v0.3.14` or later. `Form::save_and_wait`, `Picker`, `RuleEditor`, `Diagram`, `with_middle_scroll` and
the settings pages' list, tabs and headings in the app's look came after `v0.3.14`, so they need the next one.

- Pinned now: tavo `v0.3.11` (`../tavo/Cargo.toml:17-23`), PCPanel-rs `v0.3.2` (`../PCPanel-rs/Cargo.toml:59-66`), alt-tab
  `v0.3.5` (`../alt-tab/Cargo.toml:13-18`).
- `beals-gui`'s features: `settings` (and `widgets`) for pages, `icons` for `icon_image`.
- The newer tag changes `beals_platform::make_thread_urgent`, which now takes an `Urgency`
  (`../alt-tab/crates/alt-tab-windows/src/lib.rs:75`, `../tavo/crates/tavo-daemon/src/priority.rs:38`); `Urgency::Throttled` is
  what it did before.

To settle first, for tavo and PCPanel-rs: **the shape**. The form needs the settings' shape and values, and neither window links
the crate that has them (`tavo-config`; `pcpanel-config`, see the "Config" bullet of `../PCPanel-rs/CLAUDE.md`): their settings
come from the daemon. A shape has functions in it, so the daemon can't send it. Move the description to a crate that the window
may link, or change the rule. Every "generated" row of both waits for this.

Tests that look for a row of `Controls::row` need its section: the ids are `row:<section>:<id>` and, in a list of search results,
`place:row:<section>:<id>`. In v0.3.12 and v0.3.13 they are
still `row:<id>` and `place:row:<id>`.

## tavo

| Now | Then |
|---|---|
| `tavo-gui/src/pages/settings.rs` (2,080 lines), `settings_vm.rs` | `Preset::Live` (each change at once, as now) over a `Store` that sends to the daemon. The controls come from the struct (exceptions below), but not today's sections: `SettingsFile` as it is gives "General" (all root and daemon settings) and "Gui". The backup list and buttons such as "open folder" are `Controls::row`s in one of those |
| `assets.rs`, `theme/files.rs`, `theme/resolve.rs` | `Embedded`, `load_fonts`, `theme::{scan, keep_broken, Keys}` |
| window always centred at 1280x760 (`main.rs:116`) | `beals-window-state`: `saved.options(APP.name, ..)`, which also gives the window its app id on Wayland |

Besides [the shape](#first):

- **Sections.** General, Profiles, Devices, Files and Advanced need `group` labels on the root's fields. A "Layout" group can't be
  made: all its rows are fields of `gui`, as are theme, icons and the switch notice
  (`../tavo/crates/tavo-config/src/files/settings.rs:89`): they stay in "Gui". Sections come in the order of the fields, so with
  `auto_switch` first (`settings.rs:114`) "Profiles" comes before "General". `pinned` (`:119`) isn't on today's page and shows
  unless hidden: `Controls::hint("pinned", |h| h.hidden = true)`.
- **Controls of its own**, more than the placement picker: a choice with one option greyed out (device position, profile position,
  pages, band order: `../tavo/crates/tavo-gui/src/pages/settings.rs:965,979,995-1009`) needs `Controls::at`, as the crate's
  dropdown and segmented control can't refuse one choice. Theme and lighting lock are plain strings, so they are text fields
  without a control of the app's. "Never switch" apps is added through a dialog (`settings.rs:603`).
- **Rows.** A `Controls::row` goes at the end of its section, has no description, and a search finds it only by its title and its
  section's. "Start with Windows" (`settings.rs:887`) isn't in `SettingsFile`, so it is a row and moves from first to last in
  General.
- **A refusal by the daemon.** With `Preset::Live` the form keeps a value that the store refused, and sends it again with the next
  change, unless the `Failure` names the setting in `problems` (then that one is sent as it was saved until it changes). Today's
  page goes back to the daemon's value (`settings.rs:556-575`): for that, the store answers `Ok` with the daemon's value and shows
  the message itself.
- **Window.** `beals_window_state::load(&path)` gives `saved`; `saved.options(..)` only reopens;
  `beals_window_state::keep(path, window, cx, |_| ())` in the `open_window` closures
  (`../tavo/crates/tavo-gui/src/shell/mod.rs:78,83`) is what saves. tavo has no file for it yet. Fake builds must skip both, as
  they touch no real folder (`main.rs:60-66`): a saved size would override their screen sizes (`main.rs:108-110`).

Stay: the pages Profiles, Buttons, Macros, Lighting, DPI, Device. They are editors with diagrams, not settings lists.

## PCPanel-rs

| Now, in `pcpanel-gui/src/settings/` | Then |
|---|---|
| `mqtt`, `osc`, `obs`, `discord`, `voicemeeter`, `wave_link`, `sonar`, `home_assistant` | generated. Their connection dot is a `Controls::badge`, a password a `Controls::row` with its Saved / Replace / Clear |
| `general` | generated; backups and other actions are rows |
| `focus_override`, `notification_lights` | lists with a detail pane (slice 11) |
| `overlay` | generated, its two previews in `Controls::beside`. The look editor (`looks/`) stays, as a control for that field |
| `curves` | generated, with the curve editor as the control |
| `fields.rs`, `lists.rs` in part, most of `ui.rs`, the rail in `mod.rs` | go |
| `leave.rs`, `debug.rs` | stay: asking before leaving is the app's, over `form.is_dirty()` |

`Preset::Pages` is nearest to today's tab rail. Its types come from `file_struct!`, which takes labels, so the sections' titles
come from `labels = { title: ".." }` there; without them they read "Mqtt", "Osc", "Obs" (the key in words; today's are in
`../PCPanel-rs/crates/pcpanel-gui/src/shell/nav.rs:31-65`). `Controls::hint` sets hints only, not titles.

- **Debug.** `debug.rs` stays, but `debug` is also a table of the root
  (`../PCPanel-rs/crates/pcpanel-config/src/types/settings.rs:36`), so it would show as a second, generated section:
  `Controls::hint("debug", |h| h.hidden = true)`.
- **Passwords** (`mqtt`, `obs`, `discord`, `home_assistant`). The row is at the end of its section, not beside Username
  (`settings/mqtt.rs:90`). The form doesn't know a secret: `Form::is_dirty`, the save bar and `Store::save` leave it out, while
  today a changed secret makes the page dirty (`settings/mod.rs:88-90`). So the row saves its secret itself, at once (Replace,
  Clear), or the app keeps a dirty state and a leave check of its own for them.
- **"Save & proceed"** (`settings/leave.rs:75-91`). Wait for `Form::save_and_wait`: `Ok` means all is saved,
  also what was still being typed, and an `Err` has the reason to show.
- **The curve and look editors** as controls: `SettingField::read` and `write` are for types that are `FileType` without a
  context; the app's are `FileType<PcPanel>`, so they go through `field.value(cx)` and `field.set(..)`.

**What changes for the user:** today a draft with unsaved changes ignores a new value from outside; the form takes it in and keeps the user's changes on top.

| Now | Then |
|---|---|
| `window_state.rs` | `beals-window-state`: `load::<Extra>(&path)`, `saved.options(APP.name, ..)` to reopen and `keep(path, window, cx, \|cx\| Extra { add_width: .. })` to save, in place of `WindowState::load` and `save_on_close` (`main.rs:80-89,118-121`, `window_state.rs:106`). That leaves `on_window_should_close` free for the app; the existing `window.json` still reads |
| `theme/files.rs`, `theme/resolve.rs`, `theme/fonts.rs`, `assets.rs` | as for tavo. A colour such as `blue-ish` is reported now, not shown as blue |
| `pcpanel-overlay/src/win32.rs`: frame, click-through, `exe_icon` | `overlay` functions; `beals_platform::exe_icon` with `icon_image` |

## alt-tab

| Now, in `alt-tab-ui/src/settings/` | Then |
|---|---|
| `options.rs`, `field.rs`, the pages part of `shell.rs` | generated; its `x-custom` renderers become `Controls::named` |
| `appearance.rs` | the theme picker as the control for `appearance.theme`, its sample in `beside` |
| `cards.rs` (948 lines) | `[[overlay.element]]` as a list with kinds and a detail pane |
| `switcher_preview.rs`, `scene.rs` | stay, shown in `beside` on Layout and Overlay |
| `simple_view.rs`, `diagram_view.rs` | drawn by `beals-widgets`' `RuleEditor` and `Diagram`. What makes their parts from a CEL rule and applies the edits stays, as do the diagram's side panel and keys |
| `view.rs`, `preview.rs` (shortcuts and rules) | stay, as a control for the shortcuts field |

**One file, one writer.** `[[shortcut]]` is in the same file as the other settings
(`../alt-tab/crates/alt-tab-core/src/config.rs:77`), so the editors must write through the form (a control for that field,
`Controls::at`, with `field.set`), or the file has two writers with two unsaved states and two Saves; `SettingsView` has no way to
add a page of the app's own besides `Layout::Custom`. Only the rule editors have undo
(`../alt-tab/crates/alt-tab-ui/src/settings/simple_view.rs:37`, `diagram_view.rs:46`; the history is each rule's,
`../alt-tab/crates/alt-tab-core/src/settings/model.rs:456-470`), and it stays: `RuleEditor::on_history` gives
the keys.

**The rule editors.** From reading, not tried. Tests that look for `simple-..` and `box-<n>` ids need the new ones:
`NamedChild(<editor's id>, "field 1.0")` and `NamedChild(<diagram's id>, <box's key>)`.

- `simple_view.rs`: `simple::read` gives a `Group`; make a `RuleGroup` of it. `Item::Row` -> `RuleRow` with `ops(&field)` and
  `op_word` as its `ops`, `Item::Text` -> `RuleItem::Text` (`None` for an empty text). A yes/no or `Current` is a
  `RuleValue::Choice`; a typed value is a `RuleValue::Text`, with "same as current window" as its choice only for `Is` and `IsNot`.
  With `Current`, "type a value" must be one of the choices, or the user can't go back.
- A `RuleEdit` comes with indices (`[1, 0]`), not with the tree's `Path`. Find the item in the `Group` that was drawn, and check that
  the tree still has it there, as `find` and `row_at` do now. This matters: a typed text is given just before the edit that
  another button makes, and one such as `a && b` can move the items that the second edit's indices were made for.
- `set_join`, `add_condition`, `add_group`, `set_field`, `set_op`, `set_value` and `set_text` stay and are called from the one handler.
- Differs: a row's value comes at every letter, not at Enter or on leaving the field. Join those edits to one undo step, or keep them
  until then. A number that can't be read goes in `RuleRow::problem`, with the typed text left as `RuleValue::Text`.
- Stay around the editor: "Matches every window." for an empty rule (ours shows nothing), the notice at the first edit of a
  rule with line breaks, and why an edit was refused.
- `diagram_view.rs`: `diagram::layout`, `draw_box`, `edges`, `start_pan`, `pan_to` and `scroll` go. Make a `DiagramBox` for each box:
  `key` from the path (it comes back in `on_select` and `menu`, so it must be readable again), `title`, `mark` and `color` from
  `kind_color`, `mono` for what is opaque. `inputs` takes the role alone ("if", "of"): `Diagram` adds the input's title. Replace control
  characters in titles, as `draw_box` does now.
- The keys (`ctrl-k`, copy, paste, delete, undo) need the focus: an element with the "Diagram" key context that tracks a
  `FocusHandle`, and that handle in `Diagram::focus`. The insert menu and the side panel stay beside it.
- Differs: a box's title is on a light tint of its colour, not on the full colour. The zoom and place can't be read or set.

- **Preview.** `switcher_preview.rs` stays but reads the app's `Model` (`:136`, `:361`): in `beside` it gets the `Form` and must
  read that. `SettingsView::current()` gives a section's id only, and the chosen item of a list can't be read, so the preview's
  box around the chosen group or card (`shell.rs:229-246`) can't follow.
- **Narrow.** `beside` puts its pane above the settings in a content area under 900 wide
  (`crates/beals-gui/src/settings/layouts.rs:229`): at alt-tab's default width of 1100
  (`../alt-tab/crates/alt-tab-core/src/config/options.rs:345`) less the 220 sidebar (`layouts.rs:251`), the preview and the theme
  sample are on top.
- **A number or a table** (layout `padding`, `gap`, `inset`, overlay `card-padding`, each element's `margin` and `padding`) has no
  control in the crate and shows "Edited in the file": the app keeps its control for them (`options.rs:155-256`) through
  `Controls::named` or `at`.
- **Numbers.** Without a `step` hint the crate steps a whole number by 1 and a decimal by a hundredth of its range; alt-tab steps
  by 1, or by 0.05 up to 1 (`options.rs:91`). Add `step`, and `unit = "ms"` in place of "(ms)" in titles.
- **The "Overlay" heading** in the sidebar: `group` on a field of the root that is a table does nothing, and a list in a table
  can't be a page: the cards are a part of the overlay section.
- **Cards.** An input shows the `[overlay]` value that it inherits as its placeholder (`cards.rs:206-222`); the crate's optional
  input says "Not set", so that needs the app's control. A new text element starts empty, not as `{window.title}`
  (`../alt-tab/crates/alt-tab-core/src/settings/model.rs:325-336`), unless the type gives `text` that default.
- **A bad `[[overlay.element]]`** is listed today with its reason and can be fixed or removed (`cards.rs:144-149`): with
  `FileStore::lenient` a `Vec<T>` leaves it out of the form and the list says so with its line in the file, and a `Vec<Entry<T>>`
  makes the whole file read-only.

- `theme.rs`: `readable` and `contrast` are `beals_gui::readable` and `beals_gui::contrast`. `status_text(status, cx)`
  (`theme.rs:155`, 11 callers) has nothing in the crate: it stays as the app's wrapper over `beals_gui::readable`.
- `overlay.rs:45-62`: `overlay_options`. On its result alt-tab sets `show: false` and `low_power_frame_interval: None`
  (`../alt-tab/crates/alt-tab/src/overlay.rs:49,57`); the background is transparent, not blurred (`:54`), which `configure()` sets
  again anyway.
- `icons.rs` `to_image`: `icon_image`.

Window size: `window_width` and `window_height` in its config are the size at the first start; after that the remembered one wins.
Nothing in `beals-window-state` applies a new size: applying a change of the two at once is the app's own code (`window.resize`),
a hand edit of them while the window is closed is not seen, and `--screenshot` (`../alt-tab/crates/alt-tab/src/settings.rs:121`)
must skip the saved state.
