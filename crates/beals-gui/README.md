# beals-gui

GUI code shared by apps on [gpui-kit](https://gpui-kit.com) 1.1 with its `gpui-fast` backend. An app must be on the
same gpui-kit: types of two GPUI versions don't mix.

| Feature | Adds |
|---|---|
| (always) | `contrast`, `readable`, `Embedded`, `load_fonts`, `theme` (files, applying one, following changes), `overlay_options`, `remove_frame`, `click_through` |
| `icons` | `icon_image`: an icon from `beals-platform` as a GPUI image. `IconCache`: keeps them, and frees those that nothing shows any more |
| `settings` | settings from a `beals-config` struct: `Tree`, `Form`, `FileStore`, `Controls`, `row`, `SettingsView` |
| `widgets` | `Controls::with_widgets`: the settings pages drawn with `beals-widgets`, so they look like the rest of the app. A middle click then scrolls a page too |
| `testing` | `testing::TestWindow` for tests of windows, and `testing::Picture`, which draws a view to a PNG without a desktop |
| `themes` | `theme::KIT_THEMES`: the 36 themes that gpui-kit has in its repo and not in its crate |

## Settings from a config struct

A struct that derives `beals-config`'s `FileType` gets a whole settings window: a list of sections, a control for each
setting, checks, search, resets, and a bar to save. The file keeps its comments and hand edits.

```rust,no_run
use beals_config::{ConfigFile, FileType};
use beals_gui::settings::{self, Controls, FileStore, Form, Preset, SettingsView};
use gpui_kit::{AppContext, WindowOptions};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Settings {
    /// Starts with the system.
    autostart: bool,
    overlay: Overlay,
}

/// The window that shows the volume.
#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Overlay {
    /// How long it stays.
    #[file(range = 0..=5000, unit = "ms", step = 50, keywords("time", "hide"))]
    delay: u32,
    /// For a second screen.
    #[file(advanced, placeholder = "The main one")]
    monitor: String,
}

impl ConfigFile for Settings {}

gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
    gpui_kit::init(cx);
    settings::init(cx);
    // The path is used as it is: a relative one is in whatever folder the app was started from.
    let file = std::path::Path::new("the app's config folder").join("settings.toml");
    let store = FileStore::<Settings>::open("my-app", file).expect("a file without errors");
    let form = cx.new(|_| Form::new(store));
    gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
        cx.new(|cx| SettingsView::new(&form, Controls::new(), Preset::Desktop, window, cx))
    })
    .detach();
});
```

The descriptions are the doc comments. The hints (`advanced`, `hidden`, `keywords`, `unit`, `step`, `placeholder`,
`item_title`) and labels (`title`, `group`, `icon`, `custom`) are in
[beals-config's README](../beals-config/README.md). To see it all, run
`cargo run -p beals-gui --example gallery --all-features`. It asks before it closes with unsaved input, and with `-- <folder>` keeps its
file there. With `-- --shots <folder>` it draws pictures of the pages instead,
in light and dark and without opening a window: with the kit's controls as `<name>-<mode>.png`, and with the
`widgets` feature also in each look of the [beals-widgets](../beals-widgets/README.md) gallery as
`<name>-<look>-<mode>.png`.

### Layouts and presets

A preset is where to start, and any option can be changed: `Options { sidebar: Side::Right, ..Preset::Desktop.into() }`.

| Preset | Is |
|---|---|
| `Desktop` | all sections in one scroll, with Save and Discard |
| `Pages` | a page for each section |
| `Compact` | a tab for each section, with descriptions as tooltips and without the two switches: only a search finds `advanced` settings |
| `Live` | as `Desktop`, saving each change |

`Options::save` decides when the form saves: a `SettingsView` sets it on the form, over `Form::save_mode`.

| `Layout` | What is on the page |
|---|---|
| `Scroll` | all sections; the list beside them follows the scrolling |
| `Pages` | one top section, or one section or subsection |
| `Tabs` | one top section, with a tab for each |
| `Collapsible` | all sections, folded: a closed one says how many settings were changed in it and whether one has a problem |
| `DrillDown` | one section, with the way back above it (`SettingsView::back`, Alt+Left, Escape, the mouse's back button) |
| `Custom` | what the app draws from the parts of `Page` |

- `Controls::beside` docks a pane, such as a preview, beside a section, and the page pads it. `Controls::badge` puts
  something small after its name, and `Controls::row` adds a row that isn't a setting. Sections are named by path
  (`"overlay"`), `"group:<name>"` for a group in the root, or `"group:"` for "General". A row whose section isn't there is
  not shown, with a warning in the log.
- `SettingsView::show` opens the page of a setting and focuses it.
- `settings::init(cx)` binds the keys: Ctrl+S saves, Ctrl+F searches, Escape ends the search.
- Before a window closes, the app asks `Form::is_dirty` whether something is unsaved. Pending input, which is typed or picked
  but not entered yet, counts too. For "Save and close", `Form::save_and_wait` also saves that, and says whether all is
  saved or why not.

Every layout can have a search, a switch for the settings marked `advanced` and one to see only what isn't at its default. A
search finds a setting by the starts of the words in its title, description, key, `keywords`, choices, group and sections.
`SearchStyle::Results` shows what is found in one list instead, and `SearchStyle::First` has only that list.

### The form and its store

A `Tree` says which settings a `beals-config` type has, by section and group, with their titles, descriptions and hints. A
`Form` holds their values and checks, resets and saves them. A `FileStore` keeps them in a config file, with its comments and
hand edits. An app that keeps them elsewhere, such as in its daemon, implements `Store`.

```rust,no_run
use std::path::PathBuf;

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

fn open(file: PathBuf, cx: &mut App) -> Result<Entity<Form>, OpenError> {
    let store = FileStore::<Settings>::open("my-app", file)?;
    let form = cx.new(|_| Form::new(store).save_mode(SaveMode::Each));
    for (section, item) in Tree::new(form.read(cx).shape()).items() {
        println!("{} / {}: {:?}", section.title, item.title, form.read(cx).get(&item.path));
    }
    form.update(cx, |form, cx| form.set(&key_path("delay"), Value::Int(100), cx));
    Ok(form)
}
```

A store for a daemon sends what changed, and answers with what the daemon then has. When the daemon has something new by
itself, give it to `Form::reload`: the user's unsaved changes stay on top. A store that merges by itself,
as `FileStore` does, uses `beals_config::merge` with `MergeRules::by_field`: what the user didn't change is then always as
the daemon has it.

`Form::clear` takes an optional setting out, also a whole table, such as for a button of the app's in a `Controls::row`.

```rust
use beals_config::{FileType, Shape, Value};
use beals_gui::settings::{Failure, Store, Stored};
use gpui_kit::{App, Task};

# #[derive(Clone, Debug, Default, PartialEq, FileType)]
# struct Settings { delay: u32 }
struct Daemon {
    settings: Settings,
}

impl Store for Daemon {
    fn value(&self) -> Value {
        self.settings.to_value()
    }

    fn shape(&self) -> Shape {
        Settings::shape()
    }

    fn save(&mut self, _: &Value, draft: &Value, cx: &mut App) -> Task<Result<Stored, Failure>> {
        let draft = draft.clone();
        cx.background_executor().spawn(async move {
            // Ask the daemon here. A `Failure` has a message, and problems for single settings.
            Ok(Stored { value: draft, notes: Vec::new() })
        })
    }
}
```

**Secrets.** A `secret` field isn't in the shape, so it is in no form and on no page. A struct made from a form's value has the
default there: a store must never write that over the real one. Draw it with `Controls::row`. The control `password` only
hides what is typed: its text is in the file like any other.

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
`Controls::list("profiles", ListOptions { remove: false, ..ListOptions::default() })` allows less. An item is moved by dragging it
in its list, with its buttons, or with Alt+Up and Alt+Down. A control for `profiles.*.name` is used in each item.

Text and numbers are written while typing with `SaveMode::Draft`, and on Enter or on leaving the input with `SaveMode::Each`.
An input that has the focus is never overwritten, but for a reset or a discard.

An app's own control that keeps something to itself until the user is done tells the form of it, so that it counts as unsaved,
every save has it, and a reset gives it up. There are two ways:

- `SettingField::text_input` (`text_area` for several lines) gives the state of a text input, to draw with any widget for it. It
  does all of that, and keeps a text that is refused, with the reason.
- `SettingField::pending` is for any other control. The control says when it has something, and gets a call to write it and one
  to forget it. For a widget of `beals-widgets` that takes a `PendingInput`, `SettingField::pending_widget` does it, and the
  widget's handler for a closed window (`on_edit_at_close`, `on_pick_at_close`) has to write too.

All of them take a name for the part first, as `SettingField::id` does, which tells two widgets in one setting's control apart.

```rust
use beals_config::Value;
use beals_gui::settings::Controls;
use gpui_kit::component::input::Input;

// Seconds in the file, minutes on the page.
let controls = Controls::new().at("break", |field, window, cx| {
    let read = |text: &str| match text.trim().parse::<u16>() {
        Ok(minutes) => Ok(Some(Value::Int(i64::from(minutes) * 60))),
        Err(_) => Err("not a number of minutes".to_owned()),
    };
    let show = |value: Option<&Value>| match value {
        Some(Value::Int(seconds)) => (seconds / 60).to_string(),
        _ => String::new(),
    };
    Input::new(&field.text_input("minutes", read, show, window, cx))
});
```

### Limits

- There is no undo, and a setting can't depend on another one. A type's own check (`Store::check`) can say what doesn't go
  together.
- Renaming an item of a list doesn't change a field elsewhere that names it by its id.
- The texts are English only.
- On Wayland, `gpui-fast-linux` 0.1.24 panics when a window closes while a popup is open, such as a dropdown. After a click in a
  question about closing, wait two frames before `remove_window`, as the gallery does.
- All rows of a page are drawn at once. For many hundreds, use a layout with pages.
- A colour picker writes at each step of its sliders, also with `SaveMode::Each`.
- An app's own input that uses neither `text_input` nor `pending` and writes when it loses the focus is saved by Ctrl+S and the
  Save button, which take the focus away for a moment, but not by `Form::save_and_wait`. `Form::is_dirty` doesn't know of it.

## Colours that read

A theme's accent isn't always readable as text on its background. `readable` keeps it if it is.

```rust
use beals_gui::{contrast, readable};
use gpui_kit::{Hsla, rgb};

let [accent, background, text] = [0x7f0000, 0x000000, 0xffffff].map(|hex| Hsla::from(rgb(hex)));
assert!(contrast(accent, background) < 4.5);
assert_eq!(readable(accent, background, text), text);
```

## Icons

With the feature `icons`. GPUI keeps every image that it has drawn until it is told to drop it, so an app that shows the icons
of programs gives them to an `IconCache`. It holds 256, and drops an image once it has left the cache and no view holds
it.

```rust,no_run
use std::path::Path;
use std::sync::Arc;

use beals_gui::{IconCache, icon_image};
use gpui_kit::{App, RenderImage};

/// Reads each icon once, also of a program that has none.
fn icon(cache: &mut IconCache, exe: &str, cx: &mut App) -> Option<Arc<RenderImage>> {
    if let Some(known) = cache.get(exe) {
        return known;
    }
    let icon = beals_platform::exe_icon(Path::new(exe), 32).ok().flatten().and_then(icon_image);
    cache.insert(exe, icon.clone(), cx);
    icon
}
```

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

A name in `slots` or `follows` that isn't in `fields` fails a debug build.

### Applying a theme

`theme::start` applies the chosen theme and keeps it applied. The app says in `Palette` what its colours are and where they go
in the kit's; the rest is the same for every app:

- The app's colours stay over the kit's when the kit reloads its themes.
- With `theme::watch`, the themes in a folder can be chosen too, and changes to them show at once. A file that an editor is
  halfway through saving keeps its last good themes.
- One of the app's own themes of the same mode stands in for a theme that isn't there, until it is.
- What one theme sets, such as its corners, shadow or font, is gone with the next one.
- The global `theme::Status` says which theme is in use, which files can't be used, and which keys were skipped.

```rust,no_run
use beals_gui::theme::{self, Choice, Keys, Palette, Status};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Global, Hsla, rgb};

#[derive(Clone)]
struct Colours {
    accent: Hsla,
}

impl Global for Colours {}

impl Palette for Colours {
    const KEYS: Keys<Colours> = Keys {
        prefix: "myapp.",
        fields: &[("accent", |c| &mut c.accent)],
        slots: &[("accent", "primary.background")],
        follows: &[],
    };

    fn base(mode: ThemeMode) -> Colours {
        let accent = if mode.is_dark() { 0x7aa2f7 } else { 0x2e7de9 };
        Colours { accent: rgb(accent).into() }
    }

    fn apply(&self, cx: &mut App) {
        // An app with `beals-widgets` calls its `set_style` here too.
        Theme::update(cx, |theme| {
            theme.colors.primary = self.accent;
            theme.font_family = "Inter".into();
        });
    }
}

const OWN: &str = r#"{"themes": [{"name": "Night", "mode": "dark"}, {"name": "Day", "mode": "light"}]}"#;

gpui_kit::application().run(|cx| {
    // The kit first: its colours would be on top otherwise.
    gpui_kit::init(cx);
    let choice = Choice { mode: None, dark: "Night".into(), light: "Day".into() };
    theme::start::<Colours>(&[OWN], &[], choice, cx).expect("a theme file");
    theme::watch("the config folder/themes".into(), cx);
    cx.observe_global::<Status>(|cx| {
        let status = cx.global::<Status>();
        for problem in &status.files {
            eprintln!("{problem}");
        }
        for problem in &status.skipped {
            eprintln!("{}: {problem}", status.name);
        }
    })
    .detach();
    // When the settings change:
    theme::select(Choice::only("Night"), cx);
});
```

- A `Choice` with `mode: None` follows the system: call `theme::follow` with the main window.
- `theme::preview` shows another choice while the user looks at a settings page, and `theme::themes` lists what can be chosen.
- With the feature `themes`, `&theme::KIT_THEMES` as the second argument offers gpui-kit's 36 themes. They are under the Apache
  License 2.0, so an app that ships them ships `theme::KIT_THEMES_LICENSE` too, such as beside its program or on an "About" page
  ([where they are from](themes/NOTICE.md)).
- An app without colours of its own has a `Palette` without fields, for what it sets in every theme, such as its fonts.

An app that applies its themes itself scans again at each change and passes the result through `theme::keep_broken`.

## Overlay windows

A window that floats over the others and doesn't take the focus when it opens. On Windows a click on it still
activates it, unless it is click-through. `remove_frame` and `click_through` act on Windows only: elsewhere they do
nothing, so the window takes the clicks.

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

## Tests and pictures of windows

With the feature `testing`, on in `dev-dependencies`, `TestWindow` is a window in a `#[gpui_kit::test]`: `click`, `press`,
`type_into`, `has`, `shows`, `settle`. Each draws a frame first and lets everything that follows happen, so that the next line sees
it. A window that the app opened itself becomes one with `TestWindow::from`, and `update` gives the kit's window for the
rest, such as a drag.

```rust,no_run
use beals_gui::testing::TestWindow;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AppContext, Context, IntoElement, ParentElement, Render, TestAppContext, Window, div, px, size,
};

struct Page {
    saved: bool,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let save = cx.listener(|page, _, _, _| page.saved = true);
        div().child(Button::new("save").label("Save").on_click(save))
    }
}

// With `#[gpui_kit::test]`.
fn the_button_saves(cx: &mut TestAppContext) {
    // What the app does before its window opens: its theme, fonts and keys too.
    cx.update(gpui_kit::init);
    let (window, page) = TestWindow::open(size(px(800.), px(600.)), cx, |_, cx| {
        cx.new(|_| Page { saved: false })
    });
    window.click("save", cx);
    assert!(page.read_with(cx, |page, _| page.saved));
}
```

`Picture` draws a view with the system's fonts and GPU, but without a window or a desktop, for a page to look at after a change
or a table of an app's screens. Its clock stands still and animations are off, so the same view gives the same file.

```rust,no_run
use std::path::Path;

use beals_gui::testing::Picture;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Render, Window, px, size};

# struct Page;
# impl Render for Page {
#     fn render(&mut self, _: &mut Window, _: &mut gpui_kit::Context<Self>) -> impl gpui_kit::IntoElement {
#         gpui_kit::div()
#     }
# }
fn draw(to: &Path) -> gpui_kit::Result<()> {
    let init = |cx: &mut gpui_kit::App| Theme::change(ThemeMode::Dark, None, cx);
    let size = size(px(1280.), px(760.));
    let mut picture = Picture::open(size, gpui_kit::assets::Assets, init, |(), _, cx| {
        cx.new(|_| Page)
    })?;
    // What the user did before, if anything: a click, an open menu.
    picture.update(|window, cx| window.click("menu", cx))?;
    picture.save(to)
}
```

## Not on macOS

The crate is empty there, because CI can't link GPUI for macOS from Linux. To check the code for it from Linux, take the
`cfg` out of `lib.rs` and `Cargo.toml` and set `DOCS_RS=1`, which makes GPUI's build script write placeholder shaders.
