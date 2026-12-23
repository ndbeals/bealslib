# beals-gui

GUI code shared by apps on [gpui-kit](https://gpui-kit.com) 1.1 with its `gpui-fast` backend. An app must be on the
same gpui-kit: types of two GPUI versions don't mix.

| Feature | Adds |
|---|---|
| (always) | `contrast`, `readable`, `Embedded`, `load_fonts`, `theme`, `overlay_options`, `remove_frame`, `click_through` |
| `icons` | `icon_image`: an icon from `beals-platform` as a GPUI image |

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
