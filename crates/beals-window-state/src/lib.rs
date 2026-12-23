#![doc = include_str!("../README.md")]
// Empty on macOS: CI builds the macOS tests on Linux, which can't link GPUI there.
#![cfg(not(target_os = "macos"))]

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use beals_files::{Fs, RealFs, Replaced};
use gpui_kit::{
    App, AppContext, Bounds, Context, DisplayId, Pixels, Size, Subscription, Window, WindowBounds,
    WindowOptions, point, px, size,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// What the file held: where the window was, and the app's own values.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Saved<T = ()> {
    placement: Placement,
    pub app: T,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Placement {
    /// x, y, width and height when not maximized, on `display`.
    bounds: Option<[f32; 4]>,
    maximized: bool,
    /// The monitor's UUID.
    display: Option<String>,
}

/// Reads `path`. A missing or broken file gives the defaults, and so does a broken half of it: the
/// placement and the app's values are read apart.
#[must_use]
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> Saved<T> {
    let bytes = std::fs::read(path).unwrap_or_default();
    Saved {
        placement: serde_json::from_slice(&bytes).unwrap_or_default(),
        app: serde_json::from_slice(&bytes).unwrap_or_default(),
    }
}

impl<T> Saved<T> {
    /// `options` for reopening the window: its place ([`Saved::place`], never smaller than their
    /// `window_min_size`) and `app_id`, the app's `name` in `beals_instance::App`.
    ///
    /// On Wayland an app can neither know nor set where its window is. The compositor can, and `app_id` is what
    /// its window rules know the app by, so it must stay the same.
    #[must_use]
    pub fn options(
        &self,
        app_id: &str,
        default: Size<Pixels>,
        options: WindowOptions,
        cx: &App,
    ) -> WindowOptions {
        let min = options.window_min_size.unwrap_or_default();
        let (bounds, display_id) = self.place(default, min, cx);
        WindowOptions {
            window_bounds: Some(bounds),
            display_id,
            app_id: Some(app_id.into()),
            ..options
        }
    }

    /// Where to open the window: `window_bounds` and `display_id` of its `WindowOptions`.
    ///
    /// It goes back to its monitor, moved and shrunk to fit if the monitor's size or scale changed. Without
    /// that monitor, or a saved place, it is centred on the main one. It is never smaller than `min`, the
    /// window's `window_min_size`. On Wayland the compositor places it, and it keeps its size.
    #[must_use]
    pub fn place(
        &self,
        default: Size<Pixels>,
        min: Size<Pixels>,
        cx: &App,
    ) -> (WindowBounds, Option<DisplayId>) {
        let Placement {
            bounds,
            maximized,
            display,
        } = &self.placement;
        let display = display.as_deref().and_then(|saved| {
            cx.displays()
                .into_iter()
                .find(|d| d.uuid().is_ok_and(|uuid| uuid.to_string() == saved))
        });
        let wanted = bounds.map_or(default, |[_, _, w, h]| size(px(w), px(h)));
        // Without a main monitor this is Wayland, where GPUI's monitor sizes are too small with a fractional
        // scale (3840x2160 at 1.5 is 1920x1080 there): fitting to them would shrink the window.
        let screen = cx
            .primary_display()
            .map(|main| display.as_ref().unwrap_or(&main).visible_bounds());
        let fits = screen.map_or(wanted, |s| wanted.min(&s.size)).max(&min);
        let placed = match (bounds, &display, screen) {
            (Some([x, y, ..]), Some(_), Some(screen)) => {
                let last = screen.bottom_right() - point(fits.width, fits.height);
                let origin = point(px(*x), px(*y)).min(&last).max(&screen.origin);
                Bounds::new(origin, fits)
            }
            // Not `Bounds::centered`, which shrinks it to the screen even under `min`.
            (_, _, Some(screen)) => Bounds::centered_at(screen.center(), fits),
            _ => Bounds::centered(None, fits, cx),
        };
        let placed = if *maximized {
            WindowBounds::Maximized(placed)
        } else {
            WindowBounds::Windowed(placed)
        };
        (placed, display.map(|d| d.id()))
    }
}

/// Saves the window's place to `path`, with the values `app` gives, when it closes or the app quits. Call
/// it once, when the window is open. A failed save is a warning in the log.
///
/// `T` is a struct, or `()` for nothing. It leaves `on_window_should_close` to the app.
pub fn keep<T: Serialize + 'static>(
    path: PathBuf,
    window: &mut Window,
    cx: &mut App,
    app: impl Fn(&App) -> T + 'static,
) {
    let id = window.window_handle().window_id();
    let placement = Placement::of(window, cx);
    let kept = cx.new(|_| Kept {
        placement,
        subscriptions: Vec::new(),
    });
    let write = Rc::new({
        let kept = kept.clone();
        move |cx: &App| {
            if let Err(error) = save(&path, &kept.read(cx).placement, &app(cx)) {
                tracing::warn!(%error, "couldn't save the window's placement");
            }
        }
    });
    let quit = cx.on_app_quit({
        let write = write.clone();
        move |cx| {
            write(cx);
            async {}
        }
    });
    let closed = cx.on_window_closed({
        let kept = kept.clone();
        move |cx, closed| {
            if closed == id {
                write(cx);
                // They hold the entity, which holds them.
                kept.update(cx, |kept, _| kept.subscriptions.clear());
            }
        }
    });
    kept.update(cx, |kept, cx| {
        let changed = cx.observe_window_bounds(window, |kept, window, cx| {
            if window.is_visible() {
                kept.placement.update(Placement::of(window, cx));
            }
            Kept::note(window, cx);
        });
        kept.subscriptions = vec![quit, closed, changed];
        Kept::note(window, cx);
    });
}

struct Kept {
    placement: Placement,
    /// Dropped when the window has closed.
    subscriptions: Vec<Subscription>,
}

impl Kept {
    /// Notes the place on the next frame, also that it isn't maximized any more. A window that's being
    /// minimized says so too, but it draws no frame until it's back.
    fn note(window: &Window, cx: &Context<Self>) {
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            if window.is_visible() {
                let placement = Placement::of(window, cx);
                let _ = this.update(cx, |kept, _| kept.placement = placement);
            }
        });
    }
}

impl Placement {
    /// Takes `now`, for a window that closes before its next frame. Not that it isn't maximized any more: it
    /// may only be on its way to being minimized (see `Kept::note`).
    fn update(&mut self, now: Placement) {
        let maximized = self.maximized || now.maximized;
        // Without a place the monitor says nothing either: it is the one that Windows parks a minimized window on.
        let (bounds, display) = match now.bounds {
            Some(_) => (now.bounds, now.display),
            None => (self.bounds, self.display.take()),
        };
        *self = Placement {
            bounds,
            maximized,
            display,
        };
    }

    fn of(window: &Window, cx: &App) -> Self {
        // Without the shadow that the window draws around itself on Wayland: it is added again after opening,
        // so the window would grow by it each time.
        let (bounds, maximized) = match window.inner_window_bounds() {
            WindowBounds::Maximized(b) => (Some(b), true),
            WindowBounds::Windowed(b) => {
                let (shown, scale) = (window.bounds(), window.scale_factor());
                (windowed(cfg!(windows), b, shown, scale), false)
            }
            WindowBounds::Fullscreen(b) => (Some(b), false),
        };
        Placement {
            bounds: bounds.map(|Bounds { origin, size }| {
                [origin.x, origin.y, size.width, size.height].map(f32::from)
            }),
            maximized,
            display: window
                .display(cx)
                .and_then(|d| d.uuid().ok())
                .map(|uuid| uuid.to_string()),
        }
    }
}

/// Where a window that is neither maximized nor fullscreen is: `reported` by `inner_window_bounds`, but on
/// Windows `shown`, by `Window::bounds`. GPUI reports workspace coordinates there and opens a window at screen
/// ones, so it would move by a taskbar at the top or left each time. `None` while Windows has it minimized,
/// parked at -32000.
fn windowed(
    on_windows: bool,
    reported: Bounds<Pixels>,
    shown: Bounds<Pixels>,
    scale: f32,
) -> Option<Bounds<Pixels>> {
    if !on_windows {
        return Some(reported);
    }
    (f32::from(shown.origin.x) * scale > -30000.).then_some(shown)
}

/// Everything in one JSON object.
#[derive(Serialize)]
struct Written<'a, T> {
    #[serde(flatten)]
    placement: &'a Placement,
    #[serde(flatten)]
    app: &'a T,
}

fn save(path: &Path, placement: &Placement, app: &impl Serialize) -> io::Result<()> {
    let new = serde_json::to_vec(&Written { placement, app })?;
    let fs = RealFs::new("window-state");
    // A bare file name has an empty parent, which can't be made.
    if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs.create_dir(folder, false)?;
    }
    let seen = fs.read(path)?;
    match fs.replace(path, seen.as_deref(), Some(&new), false)? {
        Replaced::Done => Ok(()),
        Replaced::Changed => Err(io::Error::other("something else just wrote the file")),
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: it would bring in GPUI's `test` macro.
    use std::cell::Cell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use gpui_kit::{
        Bounds, Pixels, Size, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
        WindowVisibility, point, px, size,
    };
    use serde::{Deserialize, Serialize};

    use super::{Placement, Saved, keep, load, save, windowed};

    #[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Extra {
        add_width: Option<f32>,
    }

    const EXTRA: Extra = Extra {
        add_width: Some(400.),
    };

    fn sized(width: f32, height: f32) -> Size<Pixels> {
        size(px(width), px(height))
    }

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("data/window.json");
        (folder, path)
    }

    fn saved_size(path: &Path) -> Option<(f32, f32)> {
        let [_, _, width, height] = load::<()>(path).placement.bounds?;
        Some((width, height))
    }

    #[test]
    fn a_file_from_pcpanel_reads() {
        let (_folder, path) = folder();
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        let text =
            r#"{"bounds":[10,20,1100,700],"maximized":true,"display":"some-uuid","add_width":400}"#;
        std::fs::write(&path, text).unwrap();
        let placement = Placement {
            bounds: Some([10., 20., 1100., 700.]),
            maximized: true,
            display: Some("some-uuid".into()),
        };
        assert_eq!(
            load(&path),
            Saved {
                placement,
                app: EXTRA
            }
        );
    }

    #[test]
    fn what_is_missing_or_broken_is_the_default() {
        let (_folder, path) = folder();
        assert_eq!(load::<Extra>(&path), Saved::default());
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "not JSON").unwrap();
        assert_eq!(load::<Extra>(&path), Saved::default());
        // Each half alone.
        std::fs::write(&path, r#"{"bounds":"wide","add_width":400}"#).unwrap();
        let read = load::<Extra>(&path);
        assert_eq!((read.placement, read.app), (Placement::default(), EXTRA));
        std::fs::write(&path, r#"{"maximized":true,"add_width":"wide"}"#).unwrap();
        let read = load::<Extra>(&path);
        assert!(read.placement.maximized);
        assert_eq!(read.app, Extra::default());
    }

    /// Windows parks it at a place that no monitor has.
    #[test]
    fn a_minimized_window_keeps_its_monitor() {
        let on = |bounds, display: Option<&str>| Placement {
            bounds,
            maximized: false,
            display: display.map(Into::into),
        };
        let bounds = Some([10., 20., 1100., 700.]);
        for parked in [None, Some("main")] {
            let mut placement = on(bounds, Some("second"));
            placement.update(on(None, parked));
            assert_eq!(placement, on(bounds, Some("second")));
        }
        let mut placement = on(bounds, Some("second"));
        placement.update(on(bounds, Some("main")));
        assert_eq!(placement, on(bounds, Some("main")));
    }

    #[gpui_kit::test]
    fn a_window_is_placed_inside_its_monitor(cx: &mut TestAppContext) {
        cx.update(|cx| {
            // The tests' monitor.
            let screen = cx.displays()[0].clone();
            assert_eq!(screen.visible_bounds().size, sized(1920., 1080.));
            let here = screen.uuid().unwrap().to_string();
            let (default, min) = (sized(1280., 760.), sized(960., 640.));
            let place = |bounds, display: &str| {
                let placement = Placement {
                    bounds,
                    maximized: false,
                    display: Some(display.into()),
                };
                let (bounds, id) = Saved { placement, app: () }.place(default, min, cx);
                let WindowBounds::Windowed(Bounds { origin, size }) = bounds else {
                    panic!("{bounds:?}")
                };
                let bounds = [origin.x, origin.y, size.width, size.height].map(f32::from);
                (bounds, id.is_some())
            };
            for (what, saved, placed) in [
                (
                    "as it was",
                    [10., 20., 1100., 700.],
                    [10., 20., 1100., 700.],
                ),
                (
                    "off the right",
                    [1900., 900., 1100., 700.],
                    [820., 380., 1100., 700.],
                ),
                (
                    "off the left",
                    [-500., -5., 1100., 700.],
                    [0., 0., 1100., 700.],
                ),
                (
                    "too large",
                    [10., 20., 4000., 3000.],
                    [0., 0., 1920., 1080.],
                ),
                ("too small", [10., 20., 300., 200.], [10., 20., 960., 640.]),
            ] {
                assert_eq!(place(Some(saved), &here), (placed, true), "{what}");
            }
            // The monitor is gone, or nothing was saved: in the middle of the main one.
            assert_eq!(
                place(Some([10., 20., 1100., 700.]), "gone"),
                ([410., 190., 1100., 700.], false)
            );
            assert_eq!(place(None, "gone"), ([320., 160., 1280., 760.], false));

            // The minimum wins over the screen.
            let min = sized(2000., 500.);
            let (bounds, _) = Saved::<()>::default().place(default, min, cx);
            assert_eq!(bounds.get_bounds().size, sized(2000., 760.));

            let placement = Placement {
                maximized: true,
                ..Placement::default()
            };
            let (bounds, _) = Saved { placement, app: () }.place(default, min, cx);
            assert!(matches!(bounds, WindowBounds::Maximized(_)));
        });
    }

    #[gpui_kit::test]
    fn options_have_the_place_and_the_app_id(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let placement = Placement {
                bounds: Some([10., 20., 300., 200.]),
                maximized: false,
                display: Some(cx.displays()[0].uuid().unwrap().to_string()),
            };
            let min = sized(960., 640.);
            let options = WindowOptions {
                window_min_size: Some(min),
                is_resizable: false,
                ..WindowOptions::default()
            };
            let saved = Saved { placement, app: () };
            let options = saved.options("tavo", sized(1280., 760.), options, cx);
            let at = Bounds::new(point(px(10.), px(20.)), min);
            assert_eq!(options.window_bounds, Some(WindowBounds::Windowed(at)));
            assert_eq!(options.app_id.as_deref(), Some("tavo"));
            assert!(options.display_id.is_some());
            // The app's own stay.
            assert_eq!(options.window_min_size, Some(min));
            assert!(!options.is_resizable);
        });
    }

    fn kept_window<'a>(path: &Path, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
        let cx = cx.add_empty_window();
        let path = path.to_owned();
        cx.update(|window, cx| keep(path, window, cx, |_| EXTRA));
        cx
    }

    fn resize(cx: &mut VisualTestContext, width: f32, height: f32) {
        cx.simulate_resize(sized(width, height));
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }

    #[gpui_kit::test]
    fn a_closed_window_is_saved(cx: &mut TestAppContext) {
        let (_folder, path) = folder();
        let cx = kept_window(&path, cx);
        resize(cx, 1000., 600.);
        assert!(!path.exists());
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(saved_size(&path), Some((1000., 600.)));
        let saved = load::<Extra>(&path);
        assert_eq!(saved.app, EXTRA);
        assert!(saved.placement.display.is_some());
    }

    #[gpui_kit::test]
    fn a_change_just_before_closing_is_saved(cx: &mut TestAppContext) {
        let (_folder, path) = folder();
        let cx = kept_window(&path, cx);
        // No frame after it.
        cx.simulate_resize(sized(1000., 600.));
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(saved_size(&path), Some((1000., 600.)));
    }

    #[test]
    fn only_a_frame_shows_that_it_is_not_maximized() {
        let at = |x, maximized| Placement {
            bounds: Some([x, 20., 1100., 700.]),
            maximized,
            display: None,
        };
        let mut placement = at(10., false);
        placement.update(at(10., true));
        assert_eq!(placement, at(10., true));
        // Minimized, or restored: not known yet.
        placement.update(at(30., false));
        assert_eq!(placement, at(30., true));
    }

    #[test]
    fn on_windows_a_window_is_noted_where_it_shows() {
        let at = |x: f32| Bounds::new(point(px(x), px(20.)), sized(1100., 700.));
        // A taskbar of 60 on the left: what's reported is that much off.
        assert_eq!(windowed(true, at(40.), at(100.), 1.), Some(at(100.)));
        assert_eq!(windowed(false, at(40.), at(100.), 1.), Some(at(40.)));
        // Minimized, which leaves the last place.
        assert_eq!(windowed(true, at(40.), at(-32000. / 1.5), 1.5), None);
        let mut placement = Placement {
            bounds: Some([100., 20., 1100., 700.]),
            ..Placement::default()
        };
        placement.update(Placement::default());
        assert_eq!(placement.bounds, Some([100., 20., 1100., 700.]));
    }

    #[test]
    fn a_bare_file_name_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let before = std::env::current_dir().unwrap();
        // No other test here uses a relative path.
        std::env::set_current_dir(folder.path()).unwrap();
        let saved = save(Path::new("window.json"), &Placement::default(), &EXTRA);
        std::env::set_current_dir(before).unwrap();
        saved.unwrap();
        assert!(folder.path().join("window.json").exists());
    }

    #[gpui_kit::test]
    fn the_app_still_decides_whether_it_closes(cx: &mut TestAppContext) {
        let (_folder, path) = folder();
        let cx = kept_window(&path, cx);
        let asked = Rc::new(Cell::new(0));
        cx.update(|window, cx| {
            let asked = asked.clone();
            window.on_window_should_close(cx, move |_, _| {
                asked.set(asked.get() + 1);
                false
            });
        });
        assert!(!cx.simulate_close());
        assert_eq!(asked.get(), 1);
        assert!(!path.exists());
    }

    #[gpui_kit::test]
    fn a_window_open_at_the_end_is_saved(cx: &mut TestAppContext) {
        let (_folder, path) = folder();
        let cx = kept_window(&path, cx);
        resize(cx, 1000., 600.);
        cx.quit();
        assert_eq!(saved_size(&path), Some((1000., 600.)));
    }

    #[gpui_kit::test]
    fn what_changes_while_it_is_hidden_is_not_noted(cx: &mut TestAppContext) {
        let (_folder, path) = folder();
        let cx = kept_window(&path, cx);
        resize(cx, 1000., 600.);
        cx.simulate_visibility_change(WindowVisibility::Hidden);
        resize(cx, 200., 50.);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(saved_size(&path), Some((1000., 600.)));
    }

    #[gpui_kit::test]
    fn an_app_without_values_of_its_own_saves_too(cx: &mut TestAppContext) {
        let (_folder, path) = folder();
        let cx = cx.add_empty_window();
        let to = path.clone();
        cx.update(|window, cx| {
            keep(to, window, cx, |_| ());
            window.remove_window();
        });
        cx.run_until_parked();
        assert_eq!(saved_size(&path), Some((1920., 1080.)));
    }

    #[gpui_kit::test]
    fn a_failed_save_is_no_panic(cx: &mut TestAppContext) {
        let (_folder, path) = folder();
        // A file where the folder should be.
        std::fs::write(path.parent().unwrap(), "").unwrap();
        let cx = kept_window(&path, cx);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(saved_size(&path), None);
    }
}
