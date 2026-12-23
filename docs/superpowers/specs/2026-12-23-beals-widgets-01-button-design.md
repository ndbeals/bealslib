# beals-widgets W01: the style and the button

2026-12-23. Final path: `docs/superpowers/specs/2026-12-23-beals-widgets-01-button-design.md`. Part of [beals-widgets](2026-12-23-beals-widgets-design.md). Needs nothing but `feat/beals-gui` for the gpui-kit setup.

## The proof

One `Button` on `gpui_kit::base::Button` that draws PCPanel-rs's five variants and icon buttons, and tavo's ten kinds, from data alone.

| PCPanel-rs needs | From |
|---|---|
| a 145° gradient, `accent` to `accent_deep`; on hover both 5 % lighter | `Face::fill` is a `Background`, per state |
| the icon takes the hover colour, unless it has its own | `Face::icon`, chosen by the pointer state that the widget keeps itself |
| no fixed height: padding 9 and 15 | `Shape::height` is optional |
| 34 and 30 square icon buttons, radius 9, disabled at 35 % | a kind with `Shape::width`, and `Face::opacity` |
| loading shows a ring in place of the icon and doesn't disable | `Look::loading_blocks`, `Look::spinner` |
| a hand on a live button, "not allowed" on a disabled one | `Face::cursor` |
| the line height of the text around it (the base button sets 1.0) | `Font::line` left out keeps the surrounding one |

| tavo needs | From |
|---|---|
| ten kinds; `compact`, `marked` (they change colours too) | kinds |
| `wide`, `mono` | sizes, as a second name: they change only the `Shape` |
| loading: 80 % and a spinner in the text's colour, 8 from the label | `Look::loading`, `Look::spinner`, `Look::loading_gap` |
| quiet shrinks and ends in an ellipsis | `Shape::shrinks` |
| `toggled` | the `selected` face |
| a disabled button inside something dimmed isn't dimmed twice | `Dimmed` |
| 2 px edge at the left only | `Shape::border` has four sides |
| a dot before the label; an icon of another colour | `dot`, `icon_color` |

## Rules

- Faces are laid over each other: rest, then disabled, then selected, then loading, then hover, then pressed; disabled, or loading that blocks, has no hover or pressed. (Selected is over disabled because tavo's disabled toggled button keeps its accent text.) A field left out keeps what is under it. A selected button can so keep its colour on hover: its look sets `selected_hovers: false`.
- An icon-only button needs a name: its tooltip, or `name(..)`. In a debug build one without either warns.
- Enter and Space, Tab, the role and the disabled state are the base button's. The focus ring shows only for the keyboard; `Shape::focus` sets or removes it. A press doesn't move the focus in tavo; in PCPanel-rs it takes it from a text field, which then saves its text: `Style::press_moves_focus`.
- `Button` is `Selectable`, so it can open a popover or menu. That `selected` doesn't give the selected face; only `toggled` does. While open, tavo's (the kit's) has no hover, and PCPanel-rs's has: `Look::open_hovers`.
- A disabled button doesn't look as if it were loading, but shows the spinner.
- A click handler isn't called while disabled, nor while loading if the look says that blocks.

## As built

- **The approach works:** the gradient is painted at rest and on hover, also while a press is held and moved, and tavo's ten kinds are data alone (`tests/looks.rs`). No fallback was needed.
- tavo's gear, pin and title bar buttons are kinds of its own (`LIGHTS`, `COMPACT`, `MARKED`), as they change colours too. PCPanel-rs's 34 square button of any variant is a size (`SQUARE`).
- `Face::icon` is set by neither app: their icons follow the text.
- New besides the look: a toggled button says so to screen readers, and PCPanel-rs's icon buttons have their tooltip as a name.
- The colour of the drawn icon and text isn't tested, as the test window only gives the boxes; the faces they come from are.
