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
