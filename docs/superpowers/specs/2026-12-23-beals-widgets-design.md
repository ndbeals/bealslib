# beals-widgets: overview

2026-12-23. Final path: `docs/superpowers/specs/2026-12-23-beals-widgets-design.md`. Status: decided without the owner; what they may reverse is at the end.

## Intent

tavo and PCPanel-rs each have some 25 widgets that overlap strongly. One configurable widget per pair replaces both, and **each app looks exactly as it does now**: PCPanel-rs's look is the original Java app's on purpose.
alt-tab, which uses the kit's widgets, can take these with a plain look. This overrules "not a goal: a widget library" in [beals-gui](2026-12-22-beals-gui-design.md).

- **Goal:** an app sets one `Style` and every widget follows; one widget can still differ on the spot.
- **Not a goal:** new looks, or widgets that no app has.
- **Failure would be:** a widget with a switch per app inside it (`if pcpanel`). Looks are data; behaviour is options.

## Approach: the kit's unstyled layer, with a look on top

gpui-kit has two layers. `gpui-component` is styled, and that is what tavo's comments struggle with. **`gpui-base` is the same behaviour without a look** (focus, keyboard, accessibility, open and closed): `Button`, `Switch`, `Slider`, `Select`,
`Popover`, `Dialog`, `Tabs`, `ToggleGroup`, `Checkbox`, `Tooltip`, `Toast`, and more. tavo's switch and PCPanel-rs's slider are built on it already. All widgets here are.

| Tried by reading | Result |
|---|---|
| wrap the styled kit button | **no**: its hover and pressed fills are one colour each (`ButtonCustomVariant`), set over any style of ours, so no gradient on hover; its own padding and heights are in the way too |
| `gpui_kit::base::Button` | **yes**: `Styled` and `InteractiveElement`, so each state takes any fill |
| fallback, if a base part falls short | our own element with that part's behaviour copied, in that one widget, with the reason in a comment |

tavo's limits in kit 1.1 (its styled layer still has those I read; each is moot on the base layer): one knob colour for both switch states; segmented heights of 24 or 32 and a pill in the page's colour; hover text colour that comes too late for text and icons (**so a widget notes the
pointer itself**, as tavo does); a select's list rows without a hook; a tooltip, popover and dialog surface with the kit's own border and shadow; a number input that centres its value.

## The style

A `Style` is a global: a look per widget, by `Kind` where a widget has several. `Kind` is a name, so an app adds its own (tavo's "quiet"). A look is a `Shape` (sizes, radius, font) and a `Face` per state (fill, text, icon, border, shadow). W01 has the types.

- Each app builds its `Style` from its palette and sets it again when the theme changes.
- Without one, `Style::plain` follows the kit's theme: alt-tab's case.
- The two apps' styles are written once in this crate's examples, for the gallery and the tests, and move to the apps when those migrate.

## Which pairs

| Widget | tavo | PCPanel-rs | Slice |
|---|---|---|---|
| `Button`, icon button | `button` | `button` | W01 |
| `Spinner`, `Dimmed` | `spinner`, `dimmed` | `spinner`, plain opacity | W01 |
| `Switch` | `switch` | `toggle` | W02 |
| `Segmented` | `segmented` | `segmented` | W02 |
| `tooltip` | `tooltip` | `tooltip` | W02 |
| `Popover`, `Select`, `Menu` and right-click menu | `popover`, `select`, `menu`, `context_menu` | `popover`, `select`, `menu` | W03 |
| `Dialog` | `dialog` | `dialog` | W04 |
| `Slider`, `Card`, `SettingRow` | the same | `slider`, `card`, `row` | W05 |
| `Tag` | `tag` | `chip` | W05 |
| `Input`, number field | `input`, `number` | `field` | W05 |
| `Notice` (floats, leaves by itself) | `notice` | `toast` | W05 |
| `Banner` (stays in the page) | `banner` | `hint` | W05 |
| `ColourPicker` | `colour_picker` | `color_picker` | W06 |
| `Checkbox` | `checkbox` | – | W05, as generated settings pages need one |

The brief paired tavo's banner with the toast. By what they do, the banner is PCPanel-rs's hint box (it stays in the page), and the toast is tavo's notice.

**Left in the apps:** tavo's battery graph, device, device tabs, DPI scale, layer card, on-board diff, swatch, grid, split, list, tree, rail, page rail, sidebar, title bar, radio, empty state; PCPanel-rs's app picker, bottom bar, connection badge, history buttons, status dot,
micro label. Each is one app's, or a few lines. "Save to mouse" is a preset in tavo.

## Crate

`crates/beals-widgets`, gpui-kit 1.1 with `component` (for `Icon`, the theme and the dialog layer). Empty on macOS, like `beals-gui`. It doesn't depend on `beals-gui`; `beals-gui` gets a feature `widgets` (W07).

## Slices

W01 style and button; W02 switch, segmented, tooltip; W03 popover, select, menu; W04 dialog; W05 the rest; W06 colour picker; W07 settings pages with these widgets; W08 gallery, README, migration notes. Each needs W01; W03 needs W02's tooltip surface; W04 and W06 need W03;
W07 needs W05 and W06; W08 all.

Tests are headless: resolved looks against numbers from the apps' sources, behaviour, keyboard, names. **"Exactly as today" can only be judged by eye**, in the gallery and in the apps.

## The owner may want to reverse

The base layer instead of the styled widgets; kinds as names instead of an enum (an app can add one, but a typo gets the default look, with a warning in the log); PCPanel-rs's buttons gain keyboard focus, which they don't have today, **with a focus ring as the one visible
difference** (`Face` can turn it off).
