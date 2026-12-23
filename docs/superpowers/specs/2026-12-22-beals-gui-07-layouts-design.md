# beals-gui slice 7: the settings view, its first layouts and presets

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-07-layouts-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slice 6.

## Intent

A whole settings page in a few lines, whose layout is one option:

```rust,ignore
let form = cx.new(|cx| Form::new(FileStore::<Settings>::open("myapp", path)?, cx));
let view = cx.new(|cx| SettingsView::new(&form, controls, Preset::Desktop, window, cx));
// or, from a preset with something changed:
Options { sidebar: Side::Right, ..Preset::Desktop.into() }
```

## Layouts here

| `Layout` | What is on the page | The list at the side |
|---|---|---|
| `Scroll` | all sections under each other, a subsection under a smaller heading | all sections, nested; marks the one at the top as you scroll; a click scrolls there |
| `Pages { depth: Depth::Section }` | one top section with its subsections under each other | the same tree; a click on a subsection opens its section, scrolled to it |
| `Pages { depth: Depth::Subsection }` | one section or subsection, without what is inside it | the same tree; a section with no items of its own opens its first subsection |
| `Custom(..)` | what the app draws from the parts below | the app's |

A top section is what the owner called a group; a root `group` in the struct makes one too (slice 5).

**Parts for an app's own layout**, public because "very composable" was asked for: `Page` gives the visible sections, `section(..)` draws one with its
rows, `nav(..)` the list at the side, `go_to(..)` moves. The crate's layouts use nothing else.

## Beside and on a section

- `Controls::beside(section, draw)`: a pane of the app's docked at the right of that section, for a live preview or a visualizer. It stays in view while the settings scroll; under 900 px it goes above them. In `Scroll`
  it shows the pane of the marked section. PCPanel-rs (overlay) and alt-tab (switcher) both have such a preview today.
- `Controls::badge(section, draw)`: something small after the section's name in the list and its heading, such as a connection's state (PCPanel-rs's dots).
- A section's icon is the shape's `icon`, as the asset `icons/<name>.svg` (an app's embedded ones come first, slice 2). One that isn't there draws nothing.

## Options

| Option | Values, default first |
|---|---|
| `layout` | `Scroll`, the others |
| `sidebar` | `Side::Left`, `Side::Right`; the user can drag its width |
| `descriptions` | `Below`, `Tooltip`, `Hidden` |
| `save` | `SaveMode::Draft` with the save bar, `SaveMode::Each` without it |
| `search`, `advanced_switch`, `changed_switch` | on (they work from slice 8) |
| `content_width` | 720 px at most, so that lines stay readable |

| Preset | Is |
|---|---|
| `Desktop` | `Scroll`, list at the left, everything on, Save and Discard |
| `Pages` | `Pages` by section, otherwise as `Desktop` |
| `Compact` | tabs (slice 9; `Pages` until then), descriptions as tooltips, no switches |
| `Live` | as `Desktop`, saving each change |

## The save bar

Shown in `Draft` mode when something is unsaved, a save failed or a problem is open: "3 unsaved changes", Discard, Save; "2 settings need fixing" is a
link to the first; a failure shows its message. Save is off while a problem blocks it. In `Each` mode only a failure shows it. A read-only form
has a line at the top that says why. Ctrl+S saves; it is an action (`settings::Save`) that an app can bind otherwise.

Leaving the page or closing the window with unsaved changes is the app's question to ask: `form.is_dirty()`.

## `show(path)`

Opens the page a setting is on, scrolls to it and focuses its control; search results and problem links use it, and so can the app ("Change this in
settings"). An advanced setting that is hidden turns the switch on.

## Decisions the owner may want to reverse

The list at the side is the kit's `Sidebar` menu, which has keyboard and accessibility already. The page isn't virtualized: a few hundred rows
are drawn at once. If an app is slow with that, a page per section is the way out.
