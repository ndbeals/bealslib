# beals-gui: overview

2026-12-22. Status: built on 2026-12-23, see [As built](#as-built) for what came out differently. Decided without the owner,
who asked for no stops; what they may want to reverse is under Decisions. Candidate 9 in
[candidates.md](../../candidates.md).

## Intent

The apps alt-tab, tavo and PCPanel-rs draw their windows with GPUI and each keep their own copy of the code around it.
Above all, each builds its settings pages in its own way, while `beals-config` shapes already describe the settings of
tavo and PCPanel-rs (alt-tab has its own JSON Schema with `x-` keys, and must move to `beals-config` before it can use the settings part).
`beals-gui` turns those shapes into settings pages, and holds the GUI code the apps duplicate.

- **Goal:** a settings window in a few lines from a config struct, where any field's control can be extended or replaced,
  and the layout changed, without touching the rest.
- **Goal:** one copy of what at least two apps have, or one has in a clearly generic form that another needs.
- **Not a goal here:** a widget library. The owner has since asked for one: it is a crate of its own, `beals-widgets`, on a branch of its
  own, and these pages are to be able to use it.
- **Failure would be:** a second description of the settings beside the config structs, or a page that must be
  rewritten by hand as soon as one field is special.

No app changes in this job. The apps were read at alt-tab `f379aab`, tavo `ae0ef50`, PCPanel-rs `9b7cd6c`.

## GPUI version

**`gpui-kit` 1.1 with `gpui-fast` (0.1.24 today).** The owner decided on 1.1; these are the newest on crates.io.

- tavo stayed under 1.0 because with gpui-kit 1.0 / gpui-fast 0.1.23 its window stopped redrawing until it was moved.
  Its commit `1a78e41` moved to 1.1.0 and says gpui-fast 0.1.24 fixes that (longbridge/gpui-fast#268). That commit
  changed five lines of GUI code: 1.1's dialogs also confirm on an Enter that a text field passes on.
- **alt-tab (`=0.12.0`) and PCPanel-rs (`0.11.0`) can't use this crate until they are on 1.1:** types of two GPUI versions
  don't mix. alt-tab's `Cargo.toml` asks for a check of the overlay by eye before any bump. Neither was tried.
- The dependency is `default-features = false, features = ["assets", "component", "gpui-fast"]`. gpui-kit's defaults also
  build the stock GPUI beside the fast one, and X11 support, which the owner doesn't want. An app's own features add to
  these, so an app that keeps the defaults still gets them.

## Crates and boundaries

| Where | What |
|---|---|
| `beals-config`, `beals-config-derive` | UI hints as plain data on a field's `Labels`. No GPUI, now or later |
| `beals-gui` (new) | the settings pages and the other shared GPUI code |
| `beals-window-state` (new) | a window's size and place, kept over restarts. Alone, without `beals-gui`: the owner asked for that |
| `beals-platform` | icons (there already) |

Features of `beals-gui`, none on by default: `settings` (`beals-config`), `icons` (`beals-platform`'s). The rest is always there.

**On macOS both new crates are empty** (`#![cfg(not(target_os = "macos"))]`, dependencies for the other targets only). CI builds
the macOS tests on Linux, where GPUI's macOS part can't be linked. Its code does type-check from Linux with `DOCS_RS=1`,
if a Mac app ever wants it. **On Windows** CI needs a resource compiler for gpui-fast's manifest; zig's works (slice 2).

## The settings model

Four parts. Each knows only the one before it.

1. **Shape with hints** (`beals-config`): what a field is, its labels, and hints such as `advanced`, `unit`, `keywords`.
   `Labels::custom` already names a renderer of its own (as `x-custom` does in alt-tab's own schema); here it names the
   control.
2. **`Tree`**: sections and items made from the shape. A field that holds a table is a section, a table inside it a
   subsection, and `group` makes headings inside one. Plain data without GPUI types, so its tests need no window.
3. **`Form`** (an entity): the saved value, the draft and the problems, all as `beals_config::Value` with `KeyPath`s. It
   does get, set, check (`check_field`), reset, changed (`changed_paths`) and save. The type comes back only when it
   saves, through a `Store`: `FileStore<T>` is `beals_config::save`, which keeps comments and merges hand edits, and an
   app with a daemon gives its own. A `secret` field isn't in the value: the struct that comes back has its default
   there, so a `Store` must never write that over the real secret (slice 5 settles how it is told).
4. **`Controls` and `SettingsView`**: a control for each item, and a layout around them.

One path does binding, checks, errors, reset and save for every control. The row (title, description, error, Reset) is
drawn by the view, not by the control, so a replaced control keeps all of it.

### Controls

The default comes from the shape: `Bool` a switch, `Int` and `Float` a number input with the hint's step and unit, `Str` a
text input, `Choice` a dropdown, a short list of texts a tag editor; what has no control says so and offers to open the
file. An app sets its own by **path**, by **name** (`custom = ".."` in the derive) or by **type** (a derived type's
`Shape::Named` name; a generic type has none, nor has a field with list, map or choice options), in that order.
Named ones that come with the crate: `slider`, `password`, `multiline`, `segmented`, `colour`.

```rust
let form = cx.new(|cx| Form::file::<Settings>(path, cx));
let controls = Controls::new()
    // Extend: the default control, with a button after it.
    .at("overlay.monitor", |field, window, cx| {
        h_flex().child(field.default_control(window, cx)).child(identify_button())
    })
    // Replace: only the binding is left.
    .named("curve", |field, _, cx| CurveEditor::new(field.value(cx), field.setter()))
    // Hints for a type the derive isn't on.
    .hint("general.theme_mode", |hints| hints.advanced = true);
SettingsView::new(&form).controls(controls).preset(Preset::Desktop)
```

These names are the plan, not a promise: each slice's spec settles its own.

### Layouts

One `Tree`, so changing the layout never touches a field.

| Layout | In |
|---|---|
| One scroll, with a hierarchical list of categories docked left or right | first |
| Tree with a page per group; page per group and subgroup | first |
| Tabs across the top; collapsible sections | second |
| Drill-down pages with a back button | second to last |
| List with a detail pane, for repeated items | last |

On all of them: search (also as one flat list of results), Basic / Advanced, and "only changed". One matcher does the
search for all: every word of the query starts a word of the title, description, key, keywords, group or choices.

Presets: `Desktop` (scroll, list left, search on, Save and Discard), `Pages` (tree, a page per group), `Compact` (tabs, no
descriptions, for a small window), `Live` (scroll, each change saved at once, as tavo does). Every option can still be
set after a preset.

**List with detail** is built on `Shape::List` with an `id_key` or `kind_key` and on `Shape::Map`: they say what tells items
apart, which kinds there are and what a new one starts as (`default_value`, but that is `None` for an item with a required
field, such as an id, or with kinds: the GUI builds those from the fields). What the shapes don't say, as far as known:
which field is an item's title (the plan: the id, or one more hint, which slice 11 would add), and whether the app
allows adding and removing.

### How the apps do it today

| | Pages from | Saves | Worth keeping |
|---|---|---|---|
| alt-tab (`alt-tab-ui/src/settings/options.rs`) | its own JSON Schema, on gpui-kit's `setting::Settings`; `x-custom` fields drawn by hand | a draft, with Save | a control per kind; the problem under its field; hand-drawn fields among the generated ones |
| tavo (`tavo-gui/src/pages/settings.rs`) | by hand, 2,080 lines | each change at once; typed numbers on Enter or blur | search by words and keywords; a section list that follows the scrolling |
| PCPanel-rs (`pcpanel-gui/src/settings/`) | by hand, a file per page | a draft, with a prompt on leaving | a focused input is never overwritten; secrets as Saved / Replace / Clear |

## Duplicated code to take over

Checked in the source. LOC is what the app could delete, roughly.

| Slice | What | From | LOC |
|---|---|---|---|
| 2 | text contrast (`readable`, `contrast`) | `../alt-tab/crates/alt-tab-ui/src/theme.rs:142-175`; PCPanel-rs has `contrast` in a test | 35 |
| 2 | embedded assets before the kit's, embedded fonts | `../tavo/crates/tavo-gui/src/assets.rs:48-90`, `../PCPanel-rs/crates/pcpanel-gui/src/assets.rs`, `theme/fonts.rs` | 60 each |
| 2 | `beals_platform::Icon` as a GPUI image | `../alt-tab/crates/alt-tab/src/icons.rs:61-69`, `../PCPanel-rs/crates/pcpanel-overlay/src/win32.rs:133-237` | 10, 105 |
| 4 | theme files: scan, keys, colours that follow others, keeping a theme whose file is broken for a moment | `theme/files.rs` and `theme/resolve.rs` in `tavo-gui` and `pcpanel-gui` (near copies) | 250 each |
| 3 | window placement saved and restored | `../PCPanel-rs/crates/pcpanel-gui/src/window_state.rs`; the other two always open centred | 110 |
| 12 | options for an overlay window; no frame; clicks pass through | `../alt-tab/crates/alt-tab/src/overlay.rs:45-62`, `../PCPanel-rs/crates/pcpanel-overlay/src/window.rs:248-292`, `win32.rs:37-94` | 60 each |

**Left out, and why**

- Buttons, toggles, popovers, dialogs, toasts: left to `beals-widgets` (see the goals). Title bars stay in the apps.
- The daemon session (`session/client.rs`, `session/ipc` in tavo and PCPanel-rs): same idea, but the request types, the
  retry rules and what a lost daemon may offer have all diverged. Nothing in it is GUI.
- The tray's message loop (`../tavo/crates/tavo-tray/src/msg_loop.rs`, `../PCPanel-rs/crates/pcpanel-tray/src/ui_win.rs`):
  about 60 lines in two apps, Windows only, and it belongs in `beals-platform`. Noted in the follow-ups.
- alt-tab's focus catcher and window previews, PCPanel-rs's look editor, tavo's diagrams: one app each.
- Bringing an open window to the front: three different ways, none general yet.

## Slices

Each has its own spec and plan, builds and passes its tests alone, and is committed alone.

| # | Slice | Needs |
|---|---|---|
| 1 | UI hints in `beals-config` and its derive | – |
| 2 | `beals-gui`: the crate, its dependencies, CI, contrast, assets, icons | – |
| 3 | `beals-window-state`: a window's place, kept over restarts | 2, for its setup only |
| 4 | Theme files and colour keys | 2 |
| 5 | Settings: tree and form (checks, changes, reset, save) | 1, 2 |
| 6 | Settings: controls, extending and replacing them, the row | 5 |
| 7 | Settings: scroll with a category list, tree, pages; presets | 6 |
| 8 | Settings: search, Basic / Advanced, only changed | 7 |
| 9 | Settings: tabs, collapsible sections | 7 |
| 10 | Settings: drill-down | 7 |
| 11 | Settings: list with detail | 6, 7 |
| 12 | Overlay windows | 2 |
| 13 | README, a runnable gallery, follow-ups, what each app would replace | all |

Slice 4 may move behind 5 to 9: the settings matter more.

## Decisions the owner may want to reverse

1. **One crate for all but window state**, not one for settings and one for the rest. Window state is apart because the
   owner asked for it.
2. **Our own layouts on gpui-kit's parts** (sidebar, tabs, inputs, switches), not its `setting::Settings`. That one (alt-tab's
   pages use it) has two levels (page, group) under plain headings, shows one page at a time and does its
   own filtering in private, so it can't do most of the layouts, "only changed" or a flat list of results.
3. **The form works on `Value`s**, not on the struct. One form serves every type without generated GUI code; a control
   that wants the typed value converts it.
4. **Hints sit in `Labels`, and `custom` names the control**, instead of a new attribute beside it.
5. **Empty on macOS.**
6. **What to save is the app's choice:** a draft with Save and Discard is the default, saving each change an option.

## What can't be checked here

Tests are headless and run on Linux. They check structure, values and callbacks, never the looks. The Windows code is
type-checked from Linux (only with the zig resource compiler of slice 2), and first linked and run by CI after a push.

## As built

The slices' own specs settle the details. Where they or the code differ from this page:

- `Form::new(store)` takes any `Store`; there is no `Form::file`. The view is `SettingsView::new(&form, controls, options, window, cx)`,
  where `options` is an `Options` or a `Preset`. A control writes with `SettingField::set`, `write` or `writer`.
- A control is looked for by path, name, type, and then by the kind of shape (`Controls::for_kind`), which the owner added.
- `Compact` shows descriptions as tooltips and has no switches. `Live` is a scroll that saves each change.
- An item's title is a hint, `item_title`. Whether items can be added, removed or moved is `Controls::list`.
- The number input doesn't change a number that is out of its range: it stays, with the problem under it.
- A secret has no control: an app draws it with `Controls::row`.
- A save merges by what was changed, not only by the values: a `Store` is told with `edited`, so in a table whose fields are all optional a
  hand edit of another field stays. `beals-config` itself takes such a table as one value.
- Clearing a search goes back to the page from before it, unless the user went elsewhere meanwhile.
- A wrong field name in a theme's `Keys` fails a debug build, and is a warning in the log otherwise.
- Windows was not even type-checked after slice 2: the owner asked for no cross builds. CI does it after a push.
