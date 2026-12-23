# beals-gui slice 3: beals-window-state, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-window-state.md`. Spec:
[beals-window-state](../specs/2026-12-22-beals-window-state-design.md). Limits as in slice 1's plan. The code below was not compiled.

## Task 1: the crate **[self]**

- [ ] Root `Cargo.toml`: `gpui-kit`'s shared features become `["gpui-fast"]` only, and `beals-gui` adds `"assets", "component"` in its own
  `Cargo.toml`, so this crate doesn't build the component library.
- [ ] `crates/beals-window-state/Cargo.toml` like `beals-gui`'s (macOS gate, `publish = false`, lints): `beals-files` (path), `gpui-kit`,
  `serde`, `serde_json`, `tracing`; dev: `gpui-kit` with `test-support`, `tempfile`. Description: "Reopens a GPUI window where it was:
  size, position, maximized, monitor".
- [ ] `src/lib.rs`:

```rust
#![doc = include_str!("../README.md")]
// Empty on macOS: CI builds the macOS tests on Linux, which can't link GPUI there.
#![cfg(not(target_os = "macos"))]

use std::io;
use std::path::{Path, PathBuf};

use beals_files::{Fs, RealFs};
use gpui_kit::{
    App, AppContext, Bounds, DisplayId, Pixels, Size, Subscription, Window, WindowBounds, point, px,
    size,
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

/// Reads `path`. A missing or broken file gives the defaults, and so does a broken half of it: the placement and
/// the app's values are read apart.
#[must_use]
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> Saved<T> {
    let bytes = std::fs::read(path).unwrap_or_default();
    Saved {
        placement: serde_json::from_slice(&bytes).unwrap_or_default(),
        app: serde_json::from_slice(&bytes).unwrap_or_default(),
    }
}

impl<T> Saved<T> {
    /// Where to open the window: `window_bounds` and `display_id` of its `WindowOptions`.
    ///
    /// It goes back to its monitor, moved and shrunk to fit if the monitor's size or scale changed. Without that
    /// monitor, or a saved place, it is centred on the main one. It is never smaller than `min`, the window's
    /// `window_min_size`.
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
        let screen = display.clone().or_else(|| cx.primary_display());
        let screen = screen.map(|d| d.visible_bounds());
        let fits = screen.map_or(wanted, |s| wanted.min(&s.size)).max(&min);
        let placed = match (bounds, &display, screen) {
            (Some([x, y, ..]), Some(_), Some(screen)) => {
                let last = screen.bottom_right() - point(fits.width, fits.height);
                let origin = point(px(*x), px(*y)).min(&last).max(&screen.origin);
                Bounds::new(origin, fits)
            }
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

/// Saves the window's place to `path`, with the values `app` gives, when it closes or the app quits. Call it once,
/// when the window is open. A failed save is a warning in the log.
///
/// It leaves `on_window_should_close` to the app.
pub fn keep<T: Serialize + 'static>(
    path: PathBuf,
    window: &mut Window,
    cx: &mut App,
    app: impl Fn(&App) -> T + 'static,
) {
    let id = window.window_handle().window_id();
    let kept = cx.new(|_| Kept {
        placement: Placement::of(window, cx),
        subscriptions: Vec::new(),
    });
    let save = {
        let kept = kept.clone();
        std::rc::Rc::new(move |cx: &App| {
            if let Err(error) = save(&path, &kept.read(cx).placement, &app(cx)) {
                tracing::warn!(%error, "couldn't save the window's placement");
            }
        })
    };
    let quit = cx.on_app_quit({
        let save = save.clone();
        move |cx| {
            save(cx);
            async {}
        }
    });
    let closed = cx.on_window_closed({
        let kept = kept.clone();
        move |cx, closed| {
            if closed == id {
                save(cx);
                kept.update(cx, |kept, _| kept.subscriptions.clear());
            }
        }
    });
    kept.update(cx, |kept, cx| {
        let moved = cx.observe_window_bounds(window, |_, window, cx| Kept::note(window, cx));
        kept.subscriptions = vec![quit, closed, moved];
        Kept::note(window, cx);
    });
}

struct Kept {
    placement: Placement,
    /// Dropped when the window has closed; they hold this entity.
    subscriptions: Vec<Subscription>,
}

impl Kept {
    /// Notes the place after the next frame. A window being minimized says it isn't maximized, but it draws no
    /// frame until it is back.
    fn note(window: &Window, cx: &mut Context<Self>) {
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
    fn of(window: &Window, cx: &App) -> Self { /* as PCPanel-rs's `capture`, without add_width */ }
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
    // create_dir(parent), read, then RealFs::new("window-state").replace(path, seen, new, false);
    // Replaced::Changed is an error too: somebody wrote it in between.
}
```

  Check when building: `keep` borrows `cx` inside `cx.new` (capture the placement before it), and that flattening `()` serializes
  (if not, `app` gives `Option`-free structs and the README shows an empty struct).

## Task 2: tests **[self]**

Headless, each proves one thing:

- [ ] PCPanel-rs's file (`{"bounds":[10,20,1100,700],"maximized":true,"display":"<uuid>","add_width":400}`) reads: placement and `add_width`.
- [ ] A broken `bounds` keeps `add_width`; no file and a file of rubbish give the defaults.
- [ ] `place`: same monitor gives the same bounds and its id; off the edge comes back inside; larger than the screen is shrunk; under
  the minimum grows; an unknown monitor centres with the size kept and no id.
- [ ] `keep`: resize, close with `remove_window`, and the file has the new size and the app's value, while the app's own
  `on_window_should_close` is still the one called by `simulate_close`.
- [ ] Quitting with the window open saves too (`cx.quit()` or `shutdown`, whichever the test context runs quit handlers for).
- [ ] A size change while hidden (`simulate_visibility_change`) isn't noted. If frames don't run by themselves in tests, use the test
  window's scheduled frame.
- [ ] A save that fails (the parent is a file) doesn't panic.

## Task 3: README and registration **[self]**

- [ ] `README.md`: what it does, the three calls above as a `no_run` example, the table's rules in short, what isn't checked.
- [ ] As in slice 2: `CLAUDE.md` crate list, the `features` task (`cargo check -q -p beals-window-state --lib`), `docs/candidates.md`.
- [ ] Follow-ups file: the "Can't be checked here" list.
- [ ] Commit: `feat(beals-window-state): reopen a window where it was`.
