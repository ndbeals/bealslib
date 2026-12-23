//! The gallery's three looks, and what each app sets for its whole window besides the widgets' style. Also for the
//! pictures of `beals-gui`'s settings pages.

use std::borrow::Cow;
use std::path::PathBuf;
use std::{env, fs, io};

use beals_widgets::{Style, set_style};
use gpui_kit::assets::AllAssets;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{
    App, AssetSource, Context, Div, Global, IntoElement, Render, Result, SharedString, Stateful,
    Styled, Window, div, px, relative, rgb,
};

pub mod pcpanel;
pub mod tavo;

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Tavo,
    PcPanel,
    Plain,
}

impl Global for Look {}

/// Each look in each mode that it has, for the pictures: the apps' palettes here are dark only.
pub const PICTURES: [(Look, ThemeMode, &str); 4] = [
    (Look::Plain, ThemeMode::Light, "plain-light"),
    (Look::Plain, ThemeMode::Dark, "plain-dark"),
    (Look::Tavo, ThemeMode::Dark, "tavo-dark"),
    (Look::PcPanel, ThemeMode::Dark, "pcpanel-dark"),
];

const APPS: [(&str, &str); 2] = [
    ("tavo", "tavo/crates/tavo-gui/assets"),
    ("PCPanel-rs", "PCPanel-rs/crates/pcpanel-gui/assets"),
];

/// The kit's icons, and those that only an app has.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let own = || {
            let mut folders = APPS.iter().filter_map(|(_, folder)| beside(folder));
            folders.find_map(|folder| fs::read(folder.join(path)).ok())
        };
        // The kit's gives an error for one that it hasn't.
        match AllAssets.load(path) {
            Ok(Some(icon)) => Ok(Some(icon)),
            other => own().map_or(other, |icon| Ok(Some(icon.into()))),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        AllAssets.list(path)
    }
}

/// A folder of an app whose checkout is beside this repo's, also from a worktree. Nothing of the apps is copied here.
fn beside(folder: &str) -> Option<PathBuf> {
    let here = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);
    let mut folders = here.ancestors().map(|above| above.join(folder));
    folders.find(|folder| folder.is_dir())
}

/// Adds the apps' fonts. Gives the apps whose checkouts weren't found.
pub fn load_fonts(cx: &App) -> Vec<&'static str> {
    let load = |folder| {
        let files = fs::read_dir(beside(folder)?.join("fonts")).ok()?;
        let fonts: io::Result<Vec<_>> = files
            .map(|file| fs::read(file?.path()).map(Cow::Owned))
            .collect();
        cx.text_system().add_fonts(fonts.ok()?).ok()
    };
    let missing = APPS
        .into_iter()
        .filter(|(_, folder)| load(folder).is_none());
    missing.map(|(app, _)| app).collect()
}

/// What PCPanel-rs sets for its whole window. Dialogs and notices aren't in the page.
struct Lines;

impl Render for Lines {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl RootPlugin for Lines {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, cx: &mut App) {
        if cx.try_global::<Look>() == Some(&Look::PcPanel) {
            surface.style().text.line_height = Some(relative(1.3));
        }
    }
}

/// Before the window opens.
pub fn init(cx: &mut App) {
    Root::register_plugin::<Lines>(cx, |_, _| Lines);
}

/// What the app sets for its whole window, then the widgets' style. `fonts` are the theme's, before any app's were set.
pub fn apply(look: Look, mode: ThemeMode, fonts: &[SharedString; 2], cx: &mut App) {
    // The font size, the fonts, and the colours of the page, its text, dimmed text and lines.
    let app = match look {
        Look::Tavo => {
            let p = tavo::Palette::dark();
            let colors = [p.background, p.text, p.muted_text, p.border];
            Some((14., ["Inter", "JetBrains Mono"], colors))
        }
        Look::PcPanel => {
            let p = pcpanel::Palette::dark();
            // The first is its `canvas`, which no widget uses.
            let colors = [rgb(0x0b0c0f).into(), p.text_1, p.text_2, p.line];
            Some((16., ["IBM Plex Sans", "IBM Plex Mono"], colors))
        }
        Look::Plain => None,
    };
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        theme.font_size = px(16.);
        [theme.font_family, theme.mono_font_family] = fonts.clone();
        if let Some((size, [ui, mono], [fill, text, muted, line])) = app {
            theme.font_size = px(size);
            theme.font_family = ui.into();
            theme.mono_font_family = mono.into();
            theme.colors.background = fill;
            theme.colors.foreground = text;
            theme.colors.muted_foreground = muted;
            theme.colors.border = line;
        }
    });
    let style = match look {
        Look::Tavo => tavo::style(),
        Look::PcPanel => pcpanel::style(),
        Look::Plain => Style::plain(cx.theme()),
    };
    set_style(style, cx);
    cx.set_global(look);
}
