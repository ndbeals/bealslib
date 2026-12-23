# beals-gui

GUI code shared by apps on [gpui-kit](https://gpui-kit.com) 1.1 with its `gpui-fast` backend. An app must be on the
same gpui-kit: types of two GPUI versions don't mix.

| Feature | Adds |
|---|---|
| (always) | `contrast`, `readable`, `Embedded`, `load_fonts`, `theme`, `overlay_options`, `remove_frame`, `click_through` |
| `icons` | `icon_image`: an icon from `beals-platform` as a GPUI image |
| `settings` | settings from a `beals-config` struct: `Tree`, `Form`, `FileStore`, `Controls`, `row`, `SettingsView` |

## Embedded files and fonts

An app's own files come before gpui-kit's icons, and its `fonts/*.ttf` go to GPUI. The app has `rust-embed` itself, for
the derive.

```rust,no_run
use beals_gui::{Embedded, load_fonts};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "tests/assets"]
struct Files;

gpui_kit::application()
    .with_assets(Embedded::<Files, _>::before(gpui_kit::assets::Assets))
    .run(|cx| {
        gpui_kit::init(cx);
        load_fonts::<Files>(cx).expect("the fonts are fine");
    });
```

## Colours that read

A theme's accent isn't always readable as text on its background. `readable` keeps it if it is.

```rust
use beals_gui::{contrast, readable};
use gpui_kit::{Hsla, rgb};

let [accent, background, text] = [0x7f0000, 0x000000, 0xffffff].map(|hex| Hsla::from(rgb(hex)));
assert!(contrast(accent, background) < 4.5);
assert_eq!(readable(accent, background, text), text);
```

## Settings from a config struct

A whole settings page, with its list of sections, its controls and a bar to save:

```rust
use beals_gui::settings::{Controls, Form, Options, Preset, SettingsView};
use gpui_kit::component::Side;
use gpui_kit::{App, AppContext, Entity, Window};

fn page(form: &Entity<Form>, window: &mut Window, cx: &mut App) -> Entity<SettingsView> {
    let options = Options { sidebar: Side::Right, ..Preset::Desktop.into() };
    cx.new(|cx| SettingsView::new(form, Controls::new(), options, window, cx))
}
```

| Preset | Is |
|---|---|
| `Desktop` | all sections in one scroll, with Save and Discard |
| `Pages` | a page for each section |
| `Compact` | a tab for each section, with descriptions as tooltips |
| `Live` | as `Desktop`, saving each change |

`Options` has what can be changed in each, such as `layout`, `sidebar`, `descriptions` and `save`. With
`Layout::Collapsible` the sections fold: a closed one says how many of its settings were changed and whether one has a
problem. With `Layout::DrillDown` each section is a page of its own, with a way back:
`SettingsView::back`, Alt+Left, Escape or the mouse's back button. With `Layout::Custom` an app draws its own from the parts of `Page`. `Controls::beside` docks a pane, such as a preview, beside a
section, and `Controls::badge` puts something small after its name. `SettingsView::show` opens the page of a setting and
focuses it. Call `settings::init(cx)` once at the start for the keys: Ctrl+S saves, Ctrl+F
searches, Escape ends the search. Before it closes, the app asks
`Form::is_dirty` whether something is unsaved.

Every layout has a search, a switch for the settings marked `advanced` and one to see only what isn't at its default. A
search finds a setting by the starts of the words in its title, description, key, `keywords`, choices, group and sections.
`SearchStyle::Results` shows what is found in one list instead, and `SearchStyle::First` has only that list.

### The parts

A `Tree` says which settings a `beals-config` type has, by section and group, with their titles, descriptions and hints. A
`Form` holds their values and checks, resets and saves them. A `FileStore` keeps them in a config file, with its comments and
hand edits. An app that keeps them elsewhere, such as in its daemon, implements `Store`.

```rust,no_run
use beals_config::{ConfigFile, FileType, Value};
use beals_gui::settings::{FileStore, Form, OpenError, SaveMode, Tree, key_path};
use gpui_kit::{App, AppContext, Entity};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Settings {
    /// How long to wait before showing the window.
    #[file(range = 0..=5000, unit = "ms")]
    delay: u32,
}

impl ConfigFile for Settings {}

fn open(cx: &mut App) -> Result<Entity<Form>, OpenError> {
    let store = FileStore::<Settings>::open("my-app", "settings.toml")?;
    let form = cx.new(|_| Form::new(store).save_mode(SaveMode::Each));
    for (section, item) in Tree::new(form.read(cx).shape()).items() {
        println!("{} / {}: {:?}", section.title, item.title, form.read(cx).get(&item.path));
    }
    form.update(cx, |form, cx| form.set(&key_path("delay"), Value::Int(100), cx));
    Ok(form)
}
```

### Controls

Every setting has a control without a line of code, by its shape:

| Shape | Control |
|---|---|
| `bool` | switch; if optional, a dropdown with "Not set" |
| number | number input, with the hints' `unit` and `step` |
| text | text input, with the hint's `placeholder` |
| enum without data | dropdown, with each variant's doc comment |
| list of such enums | a checkbox for each |
| list of texts or numbers | tags, with an input to add one |
| list or map of structs, list of enums with data | the items, with the settings of the chosen one beside them |
| map of single values | a row for each key |
| enum with data | a dropdown for its kind, and that kind's settings |
| anything else | "Edited in the file", with a button if the app gives `on_open_file` |

`custom = ".."` in the derive picks another by name: `slider` (a number with a range), `password`, `multiline`, `colour`
(texts) or `segmented` (a choice). An app adds to a control or replaces it with `Controls`, by path, name, type or kind of
shape, in that order. The row around it, with the problem, the reset and the saving, stays the same:

```rust
use beals_config::Value;
use beals_gui::settings::{Controls, ShapeKind};
use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::{ParentElement, Styled};

let controls = Controls::new()
    // Adds to the setting's own control: a button after it.
    .at("overlay.monitor", |field, window, cx| {
        let identify = Button::new("identify").label("Identify");
        h_flex().gap_2().child(field.default_control(window, cx)).child(identify)
    })
    // Replaces the control of every setting with `custom = "volume"`.
    .named("volume", |field, _, _| {
        let field = field.clone();
        Button::new(field.id("control")).label("Loud").on_click(move |_, _, cx| {
            field.set(Value::Int(100), cx);
        })
    })
    // Replaces every switch, but for those with a path, name or type of their own.
    .for_kind(ShapeKind::Bool, |field, _, cx| {
        let (field, on) = (field.clone(), field.read::<bool>(cx).unwrap_or_default());
        Button::new(field.id("control")).label(if on { "On" } else { "Off" }).on_click(move |_, _, cx| {
            field.write(&!on, cx);
        })
    })
    // Hints for a type that the derive isn't on. `*` is any one key or index.
    .hint("profiles.*.id", |hints| hints.advanced = true);
```

In a list, an item is called by the field that `item_title = ".."` names in the derive, or else by its `name`, `title`,
`label`, id or key. Items can be added, copied, moved and removed as far as the shape allows it, and
`Controls::list("profiles", ListOptions { remove: false, ..ListOptions::default() })` allows less. A control for
`profiles.*.name` is used in each item.

Text and numbers are written while typing with `SaveMode::Draft`, and on Enter or on leaving the input with `SaveMode::Each`.
An input that has the focus is never overwritten, but for a reset or a discard.

## Theme files

An app can put colours of its own in gpui-kit's theme files, beside the kit's: `"myapp.panel": "#292e42"`. `theme::scan`
reads a folder of them, and `Keys` says which keys set which colours of the app's palette. A theme that has only the
kit's keys still gives a whole palette.

```rust
use beals_gui::theme::{Alpha, Follow, Keys};
use gpui_kit::{Hsla, rgb};

#[derive(Clone)]
struct Palette {
    accent: Hsla,
    accent_tint: Hsla,
}

const KEYS: Keys<Palette> = Keys {
    prefix: "myapp.",
    fields: &[("accent", |p| &mut p.accent), ("accent_tint", |p| &mut p.accent_tint)],
    // The kit's key for a field, if the theme doesn't have ours.
    slots: &[("accent", "primary.background")],
    // Without a key of its own, the tint is the theme's accent at this alpha.
    follows: &[Follow { field: "accent_tint", source: "accent", alpha: Alpha::Fixed(0x22) }],
};

let blue = Hsla::from(rgb(0x7aa2f7));
let base = Palette { accent: blue, accent_tint: blue.opacity(0.1) };
let colors = serde_json::json!({ "primary.background": "#ff0000", "myapp.acent": "#00ff00" });
let (palette, problems) = KEYS.resolve(&base, colors.as_object().unwrap());
assert_eq!(palette.accent, rgb(0xff0000).into());
assert_eq!(palette.accent_tint.h, palette.accent.h);
assert_eq!(problems.len(), 1); // myapp.acent
```

To follow changes, watch the folder with gpui-kit's `ThemeRegistry::watch_dir`, scan again on each, and pass the result
through `theme::keep_broken`: a file that an editor is halfway through saving then keeps its themes.

## Overlay windows

A window that floats over the others and never takes the focus. `remove_frame` and `click_through` act on Windows only:
elsewhere they do nothing, so the window takes the clicks.

```rust,no_run
use beals_gui::{click_through, overlay_options, remove_frame};
use gpui_kit::{App, AppContext as _, Bounds, Empty, point, px, size};

fn show(cx: &mut App) {
    let bounds = Bounds::new(point(px(100.), px(100.)), size(px(300.), px(80.)));
    // GPUI's own `open_window`: gpui-kit's paints the theme's background over the whole window.
    cx.open_window(overlay_options(bounds, None), |window, cx| {
        for result in [remove_frame(window), click_through(window)] {
            if let Err(error) = result {
                eprintln!("the overlay: {error}");
            }
        }
        cx.new(|_| Empty)
    })
    .detach();
}
```

## Not on macOS

The crate is empty there, because CI can't link GPUI for macOS from Linux. To check the code for it from Linux, take the
`cfg` out of `lib.rs` and `Cargo.toml` and set `DOCS_RS=1`, which makes GPUI's build script write placeholder shaders.
