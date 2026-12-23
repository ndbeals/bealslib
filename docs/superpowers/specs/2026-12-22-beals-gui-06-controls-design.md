# beals-gui slice 6: controls

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-06-controls-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slice 5.

## Intent

A control for every setting without a line of app code, and two ways to change one: **extend** the default (keep it, add to it) or
**replace** it. Both get the same binding, checks, error, reset and save, because none of those is in the control.

```rust,ignore
let controls = Controls::new()
    // Extend: the default, with a button after it.
    .at("overlay.monitor", |field, window, cx| {
        h_flex().gap_2().child(field.default_control(window, cx)).child(identify_button())
    })
    // Replace: only the binding is left. `curve` is `custom = "curve"` in the derive.
    .named("curve", |field, _, cx| CurveEditor::new(field.read::<Curve>(cx), field.writer()))
    // Every field of a type.
    .for_type("Hotkey", |field, window, cx| hotkey_input(field, window, cx))
    // Hints for a type the derive isn't on.
    .hint("general.theme_mode", |hints| hints.advanced = true)
    // A row that isn't in the file: a secret, a preview, a button.
    .row("server", "password", "Password", |window, cx| secret_row(window, cx));
```

## Which control

By **path** (`at`), then **name** (`custom`), then **type** (`for_type`: the derived type's name), then the **shape**. `default_control` gives the next one down
from where it is called, so an extended control can wrap a named one, and never itself. In a path, `*` stands for one key or index
(`profiles.*.name`).

| Shape | Default |
|---|---|
| `Bool` | switch |
| `Int`, `Float` | number input with steps; `unit` after it, `step` from the hint |
| `Str` | text input with `placeholder` |
| `Choice` | dropdown; each choice's doc is its description |
| `List` of `Choice`, not `fixed` | a checkbox for each choice |
| `List` of texts or numbers, not `fixed` (a `[min, max]` can't lose an item) | tags, with an input to add one |
| anything else | "Edited in the file", with a button if the app gave `on_open_file` (slice 11 adds lists of tables, maps and tagged tables) |

Named ones in the crate, for `custom` or `at`: `slider`, `password`, `multiline`, `segmented`, `colour`. An app's own of the same name wins. One on a
shape it can't draw (a slider without both ends of a range) falls back to the shape's.

An optional field that isn't set shows "Not set" (the placeholder, or a first entry in the dropdown); choosing that, or emptying a number, clears it (`Form::clear`). An optional
`Bool` is a dropdown: Not set, On, Off.

## When a control writes

- Text and numbers: on each keystroke in `Draft` mode, on Enter and on leaving the input in `Each` mode, also when the page changes or the window
  closes under it. Only what the user typed is written: leaving an input they didn't touch shows the form's value, which may have been reloaded. A slider: while dragging, or on release.
- **A focused input is never overwritten**, but for a reset or a discard, which the user asked for.
- A number that isn't one is refused: its text and the message stay, also when the row was off the page meanwhile.
- Steps: the hint's, else 1, or a hundredth of a `Float`'s range (0.1 without one). On an `Int` a fractional step is rounded to at least 1. A step
  stops at the range's ends.

## The row

The view draws it, not the control: icon and title, description, the control, the problem under it, and Reset when the value isn't the
default. Wide controls (tags, multiline, a custom one that asks with `.wide(path)`) go below the title. A row
added with `row` looks the same, without Reset. The control's accessibility label is the title.

## Left out

Controls that depend on other settings (read `field.form()` in one of your own), drag to reorder tags, file pickers (an app extends
the text input).
