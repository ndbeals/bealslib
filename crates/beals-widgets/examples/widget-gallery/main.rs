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
    use std::path::{Path, PathBuf};
    use std::{env, fs};

    use gpui_kit::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};

    use super::page::Page;

    pub fn run() {
        gpui_kit::application()
            .with_assets(gpui_kit::assets::Assets)
            .run(|cx| {
                gpui_kit::init(cx);
                let missing: Vec<_> = [
                    ("tavo", "tavo/crates/tavo-gui/assets/fonts"),
                    ("PCPanel-rs", "PCPanel-rs/crates/pcpanel-gui/assets/fonts"),
                ]
                .into_iter()
                .filter(|(_, folder)| load_fonts(folder, cx).is_none())
                .map(|(app, _)| app)
                .collect();
                let bounds = Bounds::centered(None, size(px(1100.), px(900.)), cx);
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, move |_, cx| {
                    cx.new(|cx| Page::new(&missing, cx))
                })
                .detach();
            });
    }

    /// The fonts of an app whose checkout is beside this repo's: they aren't copied here.
    fn load_fonts(folder: &str, cx: &App) -> Option<()> {
        let here = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);
        let mut folders = here.ancestors().map(|above: &Path| above.join(folder));
        let fonts = fs::read_dir(folders.find(|folder| folder.is_dir())?)
            .ok()?
            .filter_map(|file| fs::read(file.ok()?.path()).ok())
            .map(Cow::Owned)
            .collect();
        cx.text_system().add_fonts(fonts).ok()
    }
}
