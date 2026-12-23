//! Every widget in tavo's look, PCPanel-rs's and the plain one, to compare by eye:
//! `cargo run -p beals-widgets --example widget-gallery`.

#[cfg(not(target_os = "macos"))]
mod page;

/// The crate is empty on macOS.
#[cfg(target_os = "macos")]
fn main() {}

#[cfg(not(target_os = "macos"))]
fn main() {
    window::run();
}

#[cfg(not(target_os = "macos"))]
mod window {
    use std::borrow::Cow;
    use std::path::PathBuf;
    use std::{env, fs, io};

    use gpui_kit::assets::Assets;
    use gpui_kit::{
        App, AppContext, AssetSource, Bounds, Result, SharedString, WindowBounds, WindowOptions,
        px, size,
    };

    use super::page::{self, Page};

    const APPS: [(&str, &str); 2] = [
        ("tavo", "tavo/crates/tavo-gui/assets"),
        ("PCPanel-rs", "PCPanel-rs/crates/pcpanel-gui/assets"),
    ];

    /// The kit's icons, and those that only an app has.
    struct Icons;

    impl AssetSource for Icons {
        fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
            let own = || {
                let mut folders = APPS.iter().filter_map(|(_, folder)| beside(folder));
                folders.find_map(|folder| fs::read(folder.join(path)).ok())
            };
            // The kit's gives an error for one that it hasn't.
            match Assets.load(path) {
                Ok(Some(icon)) => Ok(Some(icon)),
                other => own().map_or(other, |icon| Ok(Some(icon.into()))),
            }
        }

        fn list(&self, path: &str) -> Result<Vec<SharedString>> {
            Assets.list(path)
        }
    }

    pub fn run() {
        gpui_kit::application().with_assets(Icons).run(|cx| {
            gpui_kit::init(cx);
            page::init(cx);
            let missing: Vec<_> = APPS
                .into_iter()
                .filter(|(_, folder)| load_fonts(folder, cx).is_none())
                .map(|(app, _)| app)
                .collect();
            let bounds = Bounds::centered(None, size(px(1100.), px(900.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Page::new(&missing, window, cx))
            })
            .detach();
        });
    }

    /// A folder of an app whose checkout is beside this repo's, also from a worktree. Nothing of the apps is copied
    /// here.
    fn beside(folder: &str) -> Option<PathBuf> {
        let here = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);
        let mut folders = here.ancestors().map(|above| above.join(folder));
        folders.find(|folder| folder.is_dir())
    }

    fn load_fonts(folder: &str, cx: &App) -> Option<()> {
        let files = fs::read_dir(beside(folder)?.join("fonts")).ok()?;
        let fonts: io::Result<Vec<_>> = files
            .map(|file| fs::read(file?.path()).map(Cow::Owned))
            .collect();
        cx.text_system().add_fonts(fonts.ok()?).ok()
    }
}
