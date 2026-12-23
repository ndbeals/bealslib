# beals-gui

GUI code shared by apps on [gpui-kit](https://gpui-kit.com) 1.1 with its `gpui-fast` backend. An app must be on the
same gpui-kit: types of two GPUI versions don't mix.

| Feature | Adds |
|---|---|
| (always) | `contrast`, `readable`, `Embedded`, `load_fonts` |
| `icons` | `icon_image`: an icon from `beals-platform` as a GPUI image |
| `settings` | settings from a `beals-config` struct: `Tree`, `Form`, `FileStore`, `Controls`, `row` |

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
| anything else | "Edited in the file", with a button if the app gives `on_open_file` |

`custom = ".."` in the derive picks another by name: `slider` (a number with a range), `password`, `multiline`, `colour`
(texts) or `segmented` (a choice). An app adds to a control or replaces it with `Controls`, by path, name or type. The row
around it, with the problem, the reset and the saving, stays the same:

```rust
use beals_config::Value;
use beals_gui::settings::Controls;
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
    // Hints for a type that the derive isn't on. `*` is any one key or index.
    .hint("profiles.*.id", |hints| hints.advanced = true);
```

Text and numbers are written while typing with `SaveMode::Draft`, and on Enter or on leaving the input with `SaveMode::Each`.
An input that has the focus is never overwritten, but for a reset or a discard.

## Not on macOS

The crate is empty there, because CI can't link GPUI for macOS from Linux. To check the code for it from Linux, take the
`cfg` out of `lib.rs` and `Cargo.toml` and set `DOCS_RS=1`, which makes GPUI's build script write placeholder shaders.
