# beals-widgets W02: switch, segmented, tooltip

Final path: `docs/superpowers/plans/2026-12-23-beals-widgets-02-switch-segmented.md` (spec and plan in one). Part of [beals-widgets](../specs/2026-12-23-beals-widgets-design.md). Needs W01. Limits as in W01; Linux only. Not compiled.

**`Switch`** **[sonnet]**, `src/switch.rs`, on `gpui_kit::base::{Switch, SwitchTrack, SwitchThumb}`. Sources: tavo `switch.rs` (start here), PCPanel-rs `toggle.rs`.

```rust
pub struct SwitchLook { pub track: Size<Pixels>, pub knob: Pixels, pub inset: Pixels, pub on: SwitchFace, pub off: SwitchFace, pub off_hover: Option<SwitchFace>, pub disabled: SwitchDisabled, pub label: Font, pub gap: Pixels, pub focus: Option<FocusRing> }
pub struct SwitchFace { pub track: Background, pub border: Option<Hsla>, pub knob: Hsla, pub knob_shadow: Vec<BoxShadow> }
pub enum SwitchDisabled { Whole(f32), Track { track: f32, knob: f32 } }   // PCPanel-rs; tavo fades the track, or it would show through the knob
impl Switch { new(id, on), label, name, disabled, on_change(&bool, ..), look }
```

A click on the label counts. The caller passes the new value back in. The knob slides unless motion is reduced.

**`Segmented`** **[sonnet]**, `src/segmented.rs`, on `base::ToggleGroup` if it moves with the arrow keys and holds one value, else on `base::Button`s (check when building). Sources: `segmented.rs` in both.

```rust
pub struct SegmentedLook { pub track: Look, pub segment: Look, pub gap: Pixels }     // the active segment is `segment.selected`
pub struct Segment<V> { pub value: V, pub label: SharedString, pub icon: Option<Icon>, pub refused: Option<SharedString> }
impl<V: Clone + PartialEq + 'static> Segmented<V> { new(id, segments, selected: Option<V>), kind, disabled, muted(bool), fill, on_change(V, ..), look }
```

Values, as PCPanel-rs has; tavo's index is `V = usize`. `Style::segmented: Looks<SegmentedLook>`, so tavo's `mono` and `small` are kinds. `muted`: shown as not set here, and nothing clicks. `refused`: greyed out with the reason as its tooltip.

**`tooltip`** **[self]**, `src/tooltip.rs`: `tooltip(text)` for `.tooltip(..)`, and `Surface { fill, border, radius, shadow, padding, font }` in `style.rs`, which W03 and W04 use too. The kit's tooltip surface can't be changed, so this is a view of our own. `Button` then uses it, also while disabled.

Tests: both looks' numbers added to `tests/looks.rs`; clicks, keys and names; disabled does nothing; a refused segment; `muted`. Commit per widget: `feat(beals-widgets): ..`.

## As built

- `base::ToggleGroup` is only a container without keys, so the segments are this crate's own `Button`s. Each is a Tab stop, as in tavo.
- `SwitchLook` has faces for disabled on and off instead of `SwitchDisabled`; no `off_hover` or knob shadow, which neither app has. The glow is the track's shadow.
- `FocusRing` gained `always` (tavo's switch takes the focus and shows its ring after a click too) and `edge` (the kit's line inside the ring).
- PCPanel-rs's segments and switches gain the keyboard, as its buttons did.
