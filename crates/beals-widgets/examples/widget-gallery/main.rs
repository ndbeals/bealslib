//! Every widget in tavo's look, PCPanel-rs's and the plain one, to compare by eye:
//! `cargo run -p beals-widgets --example widget-gallery`. With `-- --shots <folder>` it draws pictures instead.

#[cfg(not(target_os = "macos"))]
mod page;
#[cfg(not(target_os = "macos"))]
mod shots;

/// The crate is empty on macOS.
#[cfg(target_os = "macos")]
fn main() {}

#[cfg(not(target_os = "macos"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (Some(flag), Some(folder)) if flag == "--shots" => shots::run(folder.as_ref()),
        (Some(flag), None) if flag == "--shots" => {
            Err("usage: widget-gallery --shots <folder>".into())
        }
        _ => {
            window::run();
            Ok(())
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod window {
    use gpui_kit::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};

    use super::page::looks::{Icons, load_fonts};
    use super::page::{self, Page};

    pub fn run() {
        gpui_kit::application().with_assets(Icons).run(|cx| {
            gpui_kit::init(cx);
            page::init(cx);
            let missing = load_fonts(cx);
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
}
