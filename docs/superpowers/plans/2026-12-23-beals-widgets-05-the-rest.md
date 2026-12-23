# beals-widgets W05: slider, card, row, tag, input, checkbox, notice, banner

Final path: `docs/superpowers/plans/2026-12-23-beals-widgets-05-the-rest.md` (spec and plan in one). Part of [beals-widgets](../specs/2026-12-23-beals-widgets-design.md). Needs W02. Limits as in W01; Linux only. Not compiled. Each is a file and a commit of its own; names of the sources are in the overview's table.

| Widget | Who | API and look | Mind |
|---|---|---|---|
| `Slider` | sonnet | over the kit's `SliderState`, as both do; `SliderLook { track, fill: Background, glow, thumb, thumb_border, sizes, disabled }` | PCPanel-rs's fill is a gradient with a glow |
| `Card` | self | `Card::new().kind(..)`, `Styled`, `ParentElement`; `Looks<Surface>` | a caller's own fill and border win, as in PCPanel-rs's |
| `SettingRow` | self | `new(label)`, `hint`, `control`, `disabled`, `keywords`, `texts()`; `RowLook { label: Font, hint: Font, colours, columns: Columns, gap, padding }` | `Columns::{Fixed(px), Ends}`: tavo has a 260 label column, PCPanel-rs pushes the controls to the right |
| `Tag` | sonnet | `new(kind, text)`, `icon`, `dot`, `on_click`, `on_remove`, `selected`; `Looks<Look>` | tavo's 14 kinds are kinds of its style; PCPanel-rs's `chip` clicks |
| `Input`, `NumberField` | sonnet | over the kit's `InputState`; `kind`, `prefix_icon`, `unit`, `align`, `color`, `no_menu`, `disabled`; `InputLook { field: Look, focus: Face, placeholder }` | tavo's three fixes stay: a press on the padding types, a disabled one passes the focus on, the kit's number input centres its value so it isn't used |
| `Checkbox` | sonnet | as `Switch` in W02 | |
| `Notice` | self | `notice(Notice { kind, title, detail, action, stays }, window, cx)`; `NoticeLook { surface, icons, width, place, seconds }` | on the kit's notification layer, as both are if PCPanel-rs's `toast` is; an error in PCPanel-rs has a report button: `action` |
| `Banner` | self | `new(text)`, `detail`, `action(Button)`, `child`, `icon`; `Looks<BannerLook>` | covers PCPanel-rs's `hint_box` with rich content |

Tests: both looks' numbers; clicks, keys and names where there are any; the three input fixes; a notice leaves after its time, and one that `stays` doesn't.

## As built

- **A kind for everything that has kinds:** a notice too. `Kind::DEFAULT` is for information, then `SUCCESS`, `WARNING` and `DANGER`, each a whole `NoticeLook`. The notice's own `icon` replaces the look's, as tavo picks one per call.
- **A notice's shadow is the kit's**, whatever the look says: the kit's animation sets it on every frame. PCPanel-rs's stronger one can't be drawn on kit 1.1. It leaves after the kit's 5 s, the time of both apps, so there is no `seconds`.
- **tavo's slider and checkbox are the kit's**, whose sizes are in parts of the font size, 14 in tavo: a track of 5.25, a thumb of 14, a box 0.66 under the label's top. The style has those numbers.
- `Slider` has one thumb. PCPanel-rs's gains the keyboard, with a ring.
- `Tag` has no look under the pointer, as neither app has one. It can open a `Popover`. One that is clicked can't also be removed: a button can't be in a button. The remove icon keeps its colour under the pointer, as in PCPanel-rs today.
- `Checkbox` has no third state. PCPanel-rs has no checkbox: its look is made up from its switch.
- `InputLook` has no `placeholder`: the kit takes that colour from its theme. PCPanel-rs's field with the label inside is `Input::label`. A press on its padding now types, and a disabled one passes the focus on.
- **Focus that lands on a disabled field goes past all disabled ones at once.** One by one, as in tavo, never ends on a page where nothing else takes the focus.
- `Card` has a title row, for tavo. The rows of a form are `Style::row`.
- Not covered: a banner without an id of its own, PCPanel-rs's `not_available_tag` (a tag kind that the app adds) and its bare kit inputs in the top bar and the pickers.
