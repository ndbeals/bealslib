# beals-widgets W06: colour picker

Part of [beals-widgets](../specs/2026-12-23-beals-widgets-design.md). Needs W03, W05. Limits as in W01; Linux only.

Both are a swatch that opens a panel: a saturation and brightness square, a hue strip, a hex field, RGB values, presets. PCPanel-rs adds alpha and a labelled row as trigger, tavo the arrow keys.

1. `src/colour.rs` **[gemini]**: `Hsv { h, s, v }`, `Rgba8([u8; 4])`, `Hsv::of`, `rgb`, `parse_hex` (3, 6 and 8 digits, with or without `#`; no sign), `hex(alpha: bool)`. Tests: round trips, grey, black, bad text.
2. `src/colour_picker.rs` **[self]**:

```rust
pub struct ColourPicker; // new(id, value: Rgba8), alpha(bool), presets(Vec<Rgba8>), trigger(Swatch | Row(label)), hex_case(Upper | Lower), disabled, look
    // on_change(Rgba8, ..): while dragging;  on_pick(Rgba8, ..): when a drag, key, preset or typed colour is done
pub struct ColourLook { pub swatch: Shape, pub panel: Surface, pub square: Size<Pixels>, pub strip: Pixels, pub cursor: .., pub input: Kind, pub preset: Shape }
```

What must hold, each with a test:

- a drag through grey or black keeps the hue
- **a value that comes back late doesn't pull a running drag back** (PCPanel-rs's daemon echoes every value): while an edit runs, and until its last value has come back, incoming values are ignored; one from outside after that (an undo) is taken
- closing the panel or leaving the window in the middle of a drag ends it with `on_pick`
- half-typed text in the hex field isn't overwritten, and is dropped if it is no colour
- arrow keys: 1 % or 1°, ten times that with Shift; one `on_pick` when the key is let go

Commit: `feat(beals-widgets): one colour picker for both apps`.

## As built

- `ColourPicker::new(id, value)`, `label` (the trigger is then a row, else a swatch), `alpha`, `presets`, `side`, `disabled`, `on_change`, `on_pick`, `look`. `ColourLook` has every part of the panel as a `Look`; only the white cursors are fixed, as they are the same in both apps.
- Left out: `hex_case`, as both apps write upper case. tavo's `#` is in the text, PCPanel-rs's before the field (`hex_sign`).
- Six digits (or eight with the opacity) are taken as they are typed, as in PCPanel-rs, with `on_change`; `on_pick` follows at Enter or when the focus leaves. A shorter form counts only then.
- `on_change` never gives the same colour twice, and `on_pick` only comes if there was a change. tavo's picker also reported a press that changed nothing.
- A colour that the app never passes back keeps the panel on its own until it is closed.
- Both handlers run after the picker's own update, always those of the last frame.
- PCPanel-rs gains the arrow keys, with a line around the strip that has the focus.
- The text field is the kit's `Input` in a `Look`, like the search field of a select, so W05 wasn't needed.
- Tests: the rules above in `tests/looks/colour_picker.rs`; the pure parts in `src/colour_picker.rs`. Leaving the window is tested by taking the focus away, not with a second window.
