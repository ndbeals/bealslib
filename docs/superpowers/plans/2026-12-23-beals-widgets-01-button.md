# beals-widgets W01: the style and the button, plan

Final path: `docs/superpowers/plans/2026-12-23-beals-widgets-01-button.md`. Spec: [W01](../specs/2026-12-23-beals-widgets-01-button-design.md). Limits as in `2026-12-22-beals-gui-01-config-hints.md`; Linux only. Not compiled.

## Task 1: crate and style **[self]**

- [ ] Branch `feat/beals-widgets` from `feat/beals-gui`, in a worktree of its own. `crates/beals-widgets` set up and registered as `beals-window-state` was (`Cargo.toml`, macOS gate, `features` task, `CLAUDE.md`). Commit W00 with it, and correct "Not a goal" in the beals-gui overview.
- [ ] `src/style.rs`:

```rust
/// The name of a look. Apps add their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind(pub &'static str);
impl Kind { pub const DEFAULT: Kind; pub const PRIMARY: Kind; pub const GHOST: Kind; pub const DANGER: Kind; pub const DANGER_GHOST: Kind; pub const LINK: Kind; pub const ICON: Kind; }

/// How one state looks. `None` keeps what is under it.
#[derive(Clone, Default)]
pub struct Face {
    pub fill: Option<Background>, pub text: Option<Hsla>, pub icon: Option<Hsla>, pub border: Option<Hsla>,
    pub shadow: Option<Vec<BoxShadow>>, pub underline: Option<bool>, pub opacity: Option<f32>,
    pub cursor: Option<CursorStyle>,
}
impl Face { pub fn over(self, under: &Face) -> Face; }

/// `line: None` keeps the line height around the widget.
#[derive(Clone, Default)]
pub struct Font { pub family: Option<SharedString>, pub size: Option<Pixels>, pub line: Option<Pixels>, pub weight: Option<FontWeight> }
#[derive(Clone, Default)]
pub struct Shape {
    pub height: Option<Pixels>, pub width: Option<Pixels>, pub padding: Edges<Pixels>, pub border: Edges<Pixels>, pub radius: Pixels,
    pub gap: Pixels, pub font: Font, pub icon: Pixels, pub focus: Option<FocusRing>,
    pub dashed: bool,     // the border; PCPanel-rs's "add" chip (W05)
    pub shrinks: bool,    // narrower than its label, which then ends in an ellipsis
}
#[derive(Clone)]
pub struct FocusRing { pub color: Hsla, pub width: Pixels }

#[derive(Clone, Default)]
pub struct Look {
    pub shape: Shape,
    pub rest: Face, pub hover: Face, pub pressed: Face, pub selected: Face, pub disabled: Face, pub loading: Face,
    pub selected_hovers: bool, pub loading_blocks: bool,
    pub spinner: Option<SpinnerLook>, pub loading_gap: Option<Pixels>,   // else `Style::spinner`, `Shape::gap`
}
pub struct State { pub hover: bool, pub pressed: bool, pub selected: bool, pub disabled: bool, pub loading: bool }
impl Look { pub fn face(&self, state: State) -> Face; }

/// Looks by kind; one that isn't there gives the default's, and warns once.
pub struct Looks<L> { default: L, named: Vec<(Kind, L)> }
impl<L: Clone> Looks<L> { pub fn new(default: L) -> Self; pub fn with(self, kind: Kind, look: L) -> Self; pub fn get(&self, kind: Kind) -> &L; }

#[non_exhaustive]
pub struct Style { pub button: Looks<Look>, pub sizes: Looks<fn(&mut Shape)>, pub spinner: SpinnerLook /* later slices add theirs */ }
impl Style { pub fn plain(theme: &Theme) -> Style; }     // start here and set fields: it can't be built from outside
pub fn init(cx: &mut App);                                // the plain style, again when the kit's theme changes, until an app sets its own
pub fn set_style(style: Style, cx: &mut App);
pub fn style(cx: &App) -> &Style;
```

- [ ] `src/dimmed.rs`: `Dimmed` ported from `../tavo/crates/tavo-gui/src/widgets/dimmed.rs`, with its test.

Tests: `face` for each rule in the spec; an unknown kind gets the default; a theme change remakes the plain style, but not an app's.

## Task 2: `src/spinner.rs` **[sonnet]**

```rust
#[derive(Clone)]
pub struct SpinnerLook { pub size: Pixels, pub draw: SpinnerDraw }
#[derive(Clone)]
pub enum SpinnerDraw { Ring { width: Pixels, track: Hsla, arc: Hsla }, Icon { icon: SharedString, color: Hsla }, }   // PCPanel-rs; tavo: see its spinner.rs
pub struct Spinner; // new(id), size(px), look(..)
```

It stands still when the kit's reduced motion is on.

## Task 3: `src/button.rs` **[self]**

```rust
impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self;                 // Kind::DEFAULT
    pub fn icon_only(id: impl Into<ElementId>, icon: impl Into<Icon>) -> Self;  // Kind::ICON
    pub fn label(self, text: impl Into<SharedString>) -> Self;  pub fn name(self, ..) -> Self;
    pub fn kind(self, kind: Kind) -> Self;  pub fn size(self, size: Kind) -> Self;
    pub fn icon(self, icon: impl Into<Icon>) -> Self;  pub fn icon_color(self, Hsla) -> Self;  pub fn icon_size(self, Pixels) -> Self;  pub fn dot(self, Hsla) -> Self;
    pub fn toggled(self, bool) -> Self;  pub fn disabled(self, bool) -> Self;  pub fn loading(self, bool) -> Self;
    pub fn tooltip(self, text: impl Into<SharedString>) -> Self;  pub fn on_click(self, ..) -> Self;
    /// This one only.
    pub fn look(self, change: impl FnOnce(&mut Look) + 'static) -> Self;
}
impl Selectable for Button; // and Styled, for margins and the like
```

- The pointer state is kept in `use_keyed_state(id + "hover")` through `on_hover`, and the whole face is chosen in `render`. The hover face goes through `.hover(..)` too: while a press is held, gpui tells `on_hover` "not hovered" at the first move, and the fill would fall back to rest. Pressed goes through `.active(..)`, as the whole `face` with hover and pressed. An icon without a colour of its own in the face inherits the text's.
- The base button sets a line height of 1.0: always set ours, `Font::line` or else `window.text_style().line_height`.
- Focus ring: the widget keeps the `FocusHandle` itself (`use_keyed_state`, `.track_focus(..)`) and, when it is focused and `window.last_input_was_keyboard()`, adds an absolute child with only a border, outside the edge, as the kit's `focus_ring_band` does. Not `.focus_visible(..)` with a shadow: that replaces `Face::shadow` and shows through a button without a fill.
- `.on_any_mouse_down(|_, window, _| window.prevent_default())`, as the kit's button does: else a click takes the focus from a text field, and the next key press draws the ring.
- The dot is 8 with a right margin of 4, besides the gap.
- The label ends in an ellipsis when its row is too narrow and `Shape::shrinks` is set (`flex_shrink`, `min_w_0`, `truncate`); else the button is `flex_none`, its label on one line. The tooltip is W02's; until then the kit's.

## Task 4: the two looks **[sonnet]**: `examples/looks/tavo.rs`, `examples/looks/pcpanel.rs`

`pub fn style() -> Style` in each, built from a small struct of that app's palette with the built-in dark theme's values, every number from `button.rs` and `theme/` there. Later slices add to both files.

Tests (`tests/looks.rs`, taking both files in with `#[path]`): for each PCPanel-rs variant and each tavo kind, rest, hover, disabled and selected: fill, text, icon, border, sizes, against numbers written out in the test. **The gradient on hover is one of them.**
Headless: a click, Enter and Space call the handler; disabled doesn't, nor loading where the look blocks; a click leaves the focus where it was; a held press that moves keeps the hover fill; hover changes the icon's colour; Tab passes a disabled one; an icon button's name is its tooltip.

Commits: `feat(beals-widgets): a style that every widget follows`, `feat(beals-widgets): one button for both apps`.
