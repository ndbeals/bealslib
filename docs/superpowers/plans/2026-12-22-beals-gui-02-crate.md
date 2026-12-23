# beals-gui slice 2: the crate, its dependencies and CI, plan

> For agentic workers: use superpowers:executing-plans, inline, with no subagent per task.

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-02-crate.md`. Spec:
[slice 2](../specs/2026-12-22-beals-gui-02-crate-design.md). The limits in
[slice 1's plan](2026-12-22-beals-gui-01-config-hints.md) hold for every slice.

Everything below was built and tested in a scratch clone of `39b3bec`, so it should work as written.

## Task 1: the crate

- [ ] Root `Cargo.toml`, `[workspace.dependencies]`, in its alphabetical places:

```toml
# Without the defaults: they also build the stock GPUI beside gpui-fast, and X11 support.
gpui-kit = { version = "1.1", default-features = false, features = ["assets", "component", "gpui-fast"] }
# GPUI's images are made of this crate's frames, so it has to be the version GPUI uses.
image = { version = "0.25", default-features = false }
rust-embed = "8.14"
```

- [ ] The files:

**`crates/beals-gui/Cargo.toml`**

````toml
[package]
name = "beals-gui"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false
description = "GUI code shared by apps on gpui-kit"

[features]
# Each builds alone.
icons = ["dep:beals-platform", "dep:image"]

# Not on macOS, where the crate is empty (see lib.rs).
[target.'cfg(not(target_os = "macos"))'.dependencies]
beals-platform = { path = "../beals-platform", features = ["icons"], optional = true }
gpui-kit.workspace = true
image = { workspace = true, optional = true }
rust-embed.workspace = true

[target.'cfg(not(target_os = "macos"))'.dev-dependencies]
gpui-kit = { workspace = true, features = ["test-support"] }
# Without it, a debug build reads the files where they were when it was built: CI runs the Windows tests on
# another machine.
rust-embed = { workspace = true, features = ["debug-embed"] }

[lints]
workspace = true
````

**`crates/beals-gui/src/lib.rs`**

````rust
//! GUI code shared by apps on [gpui-kit](https://gpui-kit.com), with its `gpui-fast` backend.
//!
//! Empty on macOS: CI builds the macOS tests on Linux, which can't link GPUI there. The code itself has nothing
//! against macOS.
#![cfg(not(target_os = "macos"))]

// The README's examples are doc tests.
#[cfg(all(doctest, feature = "icons"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod assets;
mod contrast;
#[cfg(feature = "icons")]
mod icons;

pub use assets::{Embedded, load_fonts};
pub use contrast::{contrast, readable};
#[cfg(feature = "icons")]
pub use icons::icon_image;
````

**`crates/beals-gui/src/assets.rs`**

````rust
//! An app's embedded files, as GPUI's assets and fonts.

use std::borrow::Cow;
use std::marker::PhantomData;

use gpui_kit::{App, AssetSource, Result, SharedString};
use rust_embed::RustEmbed;

/// The files embedded in `E`, and what isn't there from `rest`, such as gpui-kit's icons.
pub struct Embedded<E, R> {
    rest: R,
    files: PhantomData<fn() -> E>,
}

impl<E: RustEmbed, R: AssetSource> Embedded<E, R> {
    pub fn before(rest: R) -> Self {
        Embedded {
            rest,
            files: PhantomData,
        }
    }
}

impl<E: RustEmbed + 'static, R: AssetSource> AssetSource for Embedded<E, R> {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match E::get(path) {
            Some(file) => Ok(Some(file.data)),
            None => self.rest.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = self.rest.list(path)?;
        let ours = E::iter().filter(|file| file.starts_with(path));
        paths.extend(ours.map(|file| SharedString::from(file.into_owned())));
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Gives GPUI every `.ttf` in `E`'s `fonts/` folder. Which of them a theme uses is up to the app.
///
/// # Errors
///
/// If GPUI can't read one of them.
pub fn load_fonts<E: RustEmbed>(cx: &App) -> Result<()> {
    let fonts = E::iter()
        .filter(|path| path.starts_with("fonts/") && path.ends_with(".ttf"))
        .filter_map(|path| E::get(&path).map(|file| file.data));
    cx.text_system().add_fonts(fonts.collect())
}

#[cfg(test)]
mod tests {
    use gpui_kit::{AssetSource, TestAppContext, assets::Assets};
    use rust_embed::RustEmbed;

    use super::{Embedded, load_fonts};

    #[derive(RustEmbed)]
    #[folder = "tests/assets"]
    struct Files;

    #[test]
    fn our_files_come_before_the_others() {
        let assets = Embedded::<Files, _>::before(Assets);
        let load = |path: &str| assets.load(path).unwrap().unwrap();
        // gpui-kit has a `check` too.
        assert_eq!(
            load("icons/check.svg"),
            Files::get("icons/check.svg").unwrap().data
        );
        assert_ne!(
            load("icons/check.svg"),
            Assets.load("icons/check.svg").unwrap().unwrap()
        );
        assert!(!load("icons/search.svg").is_empty(), "gpui-kit's");
        assert!(
            assets.load("icons/no such.svg").is_err(),
            "as gpui-kit does"
        );
    }

    #[test]
    fn a_list_has_both_and_each_once() {
        let assets = Embedded::<Files, _>::before(Assets);
        let icons = assets.list("icons/").unwrap();
        for icon in ["icons/check.svg", "icons/mine.svg", "icons/search.svg"] {
            assert_eq!(
                icons.iter().filter(|path| *path == icon).count(),
                1,
                "{icon}"
            );
        }
        assert_eq!(
            assets.list("fonts/").unwrap(),
            ["fonts/a.ttf", "fonts/licence.txt"]
        );
    }

    #[gpui_kit::test]
    fn fonts_load(cx: &mut TestAppContext) {
        // The tests' text system takes any bytes, so this only shows that nothing else fails.
        cx.update(|cx| load_fonts::<Files>(cx).unwrap());
    }
}
````

**`crates/beals-gui/src/contrast.rs`**

````rust
//! Whether a colour reads as text on another.

use gpui_kit::Hsla;

/// The contrast that WCAG 2 asks for in normal text.
const READS: f32 = 4.5;

/// `preferred` if it reads as text on `background` (a contrast of 4.5 or more), or else whichever of
/// `preferred` and `fallback` reads better. For a colour that a theme picks, such as its accent.
#[must_use]
pub fn readable(preferred: Hsla, background: Hsla, fallback: Hsla) -> Hsla {
    let mine = contrast(preferred, background);
    if mine >= READS || mine >= contrast(fallback, background) {
        preferred
    } else {
        fallback
    }
}

/// The WCAG 2 contrast ratio of two colours, from 1 to 21. Alpha is ignored.
#[must_use]
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(colour: Hsla) -> f32 {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let rgb = colour.to_rgb();
    0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Hsla, rgb};

    use super::{contrast, readable};

    fn colour(hex: u32) -> Hsla {
        rgb(hex).into()
    }

    #[test]
    fn contrast_goes_from_1_to_21() {
        let (black, white) = (colour(0x000000), colour(0xffffff));
        assert!((contrast(black, white) - 21.0).abs() < 0.01);
        assert!((contrast(white, black) - 21.0).abs() < 0.01);
        assert!((contrast(white, white) - 1.0).abs() < 0.01);
        // WCAG's own example of a grey that just passes.
        assert!((contrast(colour(0x767676), white) - 4.54).abs() < 0.01);
    }

    #[test]
    fn a_colour_that_reads_stays_and_one_that_does_not_is_swapped() {
        let (night, blue) = (colour(0x1a1b26), colour(0x7aa2f7));
        assert_eq!(readable(blue, night, colour(0xc0caf5)), blue);
        let (black, red, white) = (colour(0x000000), colour(0x7f0000), colour(0xffffff));
        assert_eq!(readable(red, black, white), white);
        // Neither reads: the better one.
        assert_eq!(readable(colour(0x888888), colour(0x777777), black), black);
    }
}
````

**`crates/beals-gui/src/icons.rs`**

````rust
//! The OS's icons as GPUI images.

use std::sync::Arc;

use beals_platform::Icon;
use gpui_kit::RenderImage;
use image::{Frame, RgbaImage};

/// `icon` as an image for `img`, without copying its pixels. `None` if it is empty, or its pixels don't fit its
/// size.
///
/// GPUI keeps an image it has drawn until `App::drop_image`, so keep and reuse what this gives.
#[must_use]
pub fn icon_image(icon: Icon) -> Option<Arc<RenderImage>> {
    if icon.width == 0 || icon.height == 0 {
        return None;
    }
    // `RenderImage` holds BGRA in the RGBA type, as `Icon` does.
    let pixels = RgbaImage::from_raw(icon.width, icon.height, icon.bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

#[cfg(test)]
mod tests {
    use beals_platform::Icon;
    use gpui_kit::size;

    use super::icon_image;

    #[test]
    fn an_image_has_the_icons_pixels() {
        let bgra = vec![0, 0, 255, 128, 0, 0, 0, 0];
        let icon = |width, height, bgra: &[u8]| Icon {
            width,
            height,
            bgra: bgra.to_vec(),
        };
        let image = icon_image(icon(2, 1, &bgra)).unwrap();
        assert_eq!(image.size(0), size(2.into(), 1.into()));
        assert_eq!(image.as_bytes(0), Some(&bgra[..]));
        assert!(icon_image(icon(0, 0, &[])).is_none());
        assert!(icon_image(icon(2, 2, &bgra)).is_none(), "too few pixels");
    }
}
````

**`crates/beals-gui/README.md`**

````markdown
# beals-gui

GUI code shared by apps on [gpui-kit](https://gpui-kit.com) 1.1 with its `gpui-fast` backend. An app must be on the
same gpui-kit: types of two GPUI versions don't mix.

| Feature | Adds |
|---|---|
| (always) | `contrast`, `readable`, `Embedded`, `load_fonts` |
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

## Not on macOS

The crate is empty there, because CI can't link GPUI for macOS from Linux. To check the code for it from Linux, take the
`cfg` out of `lib.rs` and `Cargo.toml` and set `DOCS_RS=1`, which makes GPUI's build script write placeholder shaders.
````

Test files, one line each: `tests/assets/icons/check.svg`
`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><path d="M0 0h1"/></svg>`, `tests/assets/icons/mine.svg` the same with
`M0 1h1`, `tests/assets/fonts/a.ttf` `not a real font`, `tests/assets/fonts/licence.txt` `not a font`.

- [ ] `cargo metadata` updates `Cargo.lock`. Check that only new crates came in: this lists the versions that went away, and
  should print nothing (the diff itself has many `-` lines that only moved). If it prints one, say which.

```bash
vers() { awk '/^name/{n=$3} /^version/{print n, $3}' | sort; }
comm -23 <(git show HEAD:Cargo.lock | vers) <(vers < Cargo.lock)
```

- [ ] Checks, one at a time:
  - `mise exec -- cargo nextest run -p beals-gui --all-features` (6 tests)
  - `mise exec -- cargo test -q -p beals-gui --all-features --doc` (2)
  - `mise exec -- cargo clippy -p beals-gui --all-targets --all-features -- -D warnings`

## Task 2: where a crate is registered

- [ ] `mise.toml`, `[tasks.features]`: at the end of `run`, and name `beals-gui` in the description:

```toml
    "cargo check -q -p beals-gui --lib",
    "cargo check -q -p beals-gui --no-default-features --all-targets",
    "cargo check -q -p beals-gui --no-default-features --features icons --all-targets",
```

- [ ] `CLAUDE.md`: in the crate list, after `beals-golden`:
  `- \`beals-gui\`: GUI code for apps on gpui-kit (GPUI): text contrast, embedded files and fonts, icons; empty on macOS`. Name it in
  the `features` row of the task table. Later slices extend that line. Add to it that building it on Linux needs
  `libfontconfig-dev` (Debian's name).
- [ ] `docs/candidates.md`, row 9: `(**being built:** \`beals-gui\`)`, and that all are to be on gpui-kit 1.1.
- [ ] Commit both tasks: `feat(beals-gui): the crate, on gpui-kit 1.1`. The body says why the lean features and why empty on macOS.

## Task 3: CI, and Windows from Linux

- [ ] `.github/workflows/test.yml`, job `linux`, before `- run: mise run test`. `cross-test.yml` doesn't need it: nothing it
  builds for Windows, macOS or the host uses fontconfig.

```yaml
      # GPUI finds fonts with fontconfig, and its build needs the development files.
      - run: sudo apt-get update && sudo apt-get install -y --no-install-recommends libfontconfig-dev
```

- [ ] The wrapper, executable (`git update-index --chmod=+x` if git doesn't see it):

**`.github/cross/zigrc.sh`**

````sh
#!/bin/sh
# Resource compiler for Windows: zig's. embed-resource calls it as it would llvm-rc.
case "$*" in
*"/?"*)
    # It asks which compiler this is.
    echo "LLVM Resource Converter"
    exit
    ;;
esac
# The last argument is the script, which cc has preprocessed. zig doesn't take cc's line markers.
for script; do :; done
sed -i '/^# [0-9]/d' "$script"
exec zig rc "$@"
````

- [ ] `.github/cross/env.sh`, at the end of the `*-windows-msvc)` branch:

```sh
    # For the manifest that gpui-fast embeds; the runner has no llvm-rc.
    export RC_x86_64_pc_windows_msvc="$PWD/.github/cross/zigrc.sh"
```

- [ ] Check it **without sourcing `env.sh`**, which would download Microsoft's SDK (the user's yes is needed for that):
  `RC_x86_64_pc_windows_msvc=$PWD/.github/cross/zigrc.sh mise exec -- cargo clippy -p beals-gui --all-targets --all-features --target x86_64-pc-windows-msvc -- -D warnings`
- [ ] `mise exec -- cargo check -p beals-gui --all-targets --all-features --target aarch64-apple-darwin` (an empty crate, seconds).
- [ ] `mise run features` passes.
- [ ] Follow-ups file, a section "Not checked": linking and running the Windows tests with the zig resource file; the
  Linux job's `apt-get` step; how long CI
  takes with GPUI in it (its jobs stop after 60 minutes); `docs/followups.md` of tavo no longer asks for a look at
  redraws on 1.1, and no look is recorded.
- [ ] Commit: `ci: build GPUI on Linux, and for Windows from there`.

Then update `NOTES.md` and take the next line of `READY.md`.
