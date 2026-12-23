# Moving the apps to beals-gui and beals-window-state

For whoever changes the apps; nothing there has been changed or tried. Read at alt-tab `f379aab`, tavo `ae0ef50`, PCPanel-rs `9b7cd6c`.

Their widgets: see the notes on [tavo](2026-12-23-beals-widgets-migration-tavo.md) and [PCPanel-rs](2026-12-23-beals-widgets-migration-pcpanel-rs.md). What gpui-kit 1.1 changes for
[PCPanel-rs](2026-12-23-gpui-kit-1.1-upgrade-pcpanel-rs.md) and [alt-tab](2026-12-23-gpui-kit-1.1-upgrade-alt-tab.md).

## First

| App | Needs |
|---|---|
| tavo | nothing: it is on gpui-kit 1.1 |
| PCPanel-rs | gpui-kit 0.11 to 1.1, then a look at its volume overlay and its windows |
| alt-tab | gpui-kit 0.12 to 1.1 (its `Cargo.toml` asks for a look at the overlay before any bump). For the settings part also its config on `beals-config`: it has its own JSON Schema with `x-` keys now |

An app keeps its own `gpui-kit` entry at 1.1, so that cargo gives both one version. Start with tavo: smallest step, longest hand-written page.

Tests that look for a row of `Controls::row` need its section: the ids are `row:<section>:<id>` and, in a list of search results,
`place:row:<section>:<id>`. In v0.3.12 and v0.3.13 they are
still `row:<id>` and `place:row:<id>`.

## tavo

| Now | Then |
|---|---|
| `tavo-gui/src/pages/settings.rs` (2,080 lines), `settings_vm.rs` | `Preset::Live` (each change at once, as now) over a `Store` that sends to the daemon. All controls come from the struct, but not today's sections: `SettingsFile` as it is gives "General" (all root and daemon settings) and "Gui". The backup list and buttons such as "open folder" are `Controls::row`s in one of those; its placement picker is a control of its own |
| `assets.rs`, `theme/files.rs`, `theme/resolve.rs` | `Embedded`, `load_fonts`, `theme::{scan, keep_broken, Keys}` |
| window always centred at 1280x760 (`main.rs:116`) | `beals-window-state`: `saved.options(APP.name, ..)`, which also gives the window its app id on Wayland |

To settle first:

- **The shape.** The form needs `SettingsFile`'s shape and values, which are in `tavo-config`, and tavo's rule is that the window never
  links that crate. A shape has functions in it, so the daemon can't send it. Move `SettingsFile`'s description to a crate that the
  window may link, or change the rule.
- **The sections.** General, Layout, Profiles, Devices, Files and Advanced need `group` labels on the root's fields. A group is
  made only of the root's own fields, so those of `gui` stay a section, with groups as headings in it.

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

`Preset::Pages` is nearest to today's tab rail. Its types come from `file_struct!`, not the derive: hints go in `Controls::hint`.

**What changes for the user:** today a draft with unsaved changes ignores a new value from outside; the form takes it in and keeps the user's changes on top.

| Now | Then |
|---|---|
| `window_state.rs` | `beals-window-state`: `saved.options(APP.name, ..)`, with `add_width` as the app's own value; the existing `window.json` still reads |
| `theme/files.rs`, `theme/resolve.rs`, `theme/fonts.rs`, `assets.rs` | as for tavo. A colour such as `blue-ish` is reported now, not shown as blue |
| `pcpanel-overlay/src/win32.rs`: frame, click-through, `exe_icon` | `overlay` functions; `beals_platform::exe_icon` with `icon_image` |

## alt-tab

| Now, in `alt-tab-ui/src/settings/` | Then |
|---|---|
| `options.rs`, `field.rs`, the pages part of `shell.rs` | generated; its `x-custom` renderers become `Controls::named` |
| `appearance.rs` | the theme picker as the control for `appearance.theme`, its sample in `beside` |
| `cards.rs` (948 lines) | `[[overlay.element]]` as a list with kinds and a detail pane |
| `switcher_preview.rs`, `scene.rs` | stay, shown in `beside` on Layout and Overlay |
| `view.rs`, `simple_view.rs`, `diagram_view.rs`, `preview.rs` (shortcuts and rules) | stay, as a control for the shortcuts field or a page of their own |

**It would lose undo** (Ctrl+Z over all settings), which `Form` doesn't have. Keep the settings window as it is until `Form` has it, or take the rest first.

`status_text`, `readable`, `contrast` in `theme.rs`: `beals_gui::readable`. `overlay.rs:45-62`: `overlay_options`. `icons.rs` `to_image`: `icon_image`.
Window size: `window_width` and `window_height` in its config are the size at the first start; after that the remembered one wins, and changing the two settings applies them at once.
