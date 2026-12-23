# beals-window-state

Reopens a [gpui-kit](https://gpui-kit.com) 1.1 (`gpui-fast`) window as it was left: size, position, maximized, monitor. Each window
has one JSON file, which can hold values of the app's own too.

```rust,no_run
use std::path::PathBuf;

use gpui_kit::{App, AppContext, Empty, TaskExt, WindowOptions, px, size};
use serde::{Deserialize, Serialize};

/// The app's own values. An app without any uses `()`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Extra {
    sidebar: Option<f32>,
}

fn open(path: PathBuf, cx: &mut App) {
    let saved = beals_window_state::load::<Extra>(&path);
    let sidebar = saved.app.sidebar;
    let options = WindowOptions {
        window_min_size: Some(size(px(960.), px(640.))),
        ..WindowOptions::default()
    };
    // The app id is the `name` in the app's `beals_instance::App`.
    let options = saved.options("my-app", size(px(1280.), px(760.)), options, cx);
    cx.open_window(options, move |window, cx| {
        beals_window_state::keep(path, window, cx, move |_| Extra { sidebar });
        cx.new(|_| Empty)
    })
    .detach_and_log_err(cx);
}
```

- **A missing or broken file gives the defaults.** The placement and the app's values are read apart, so a broken half doesn't
  lose the other.
- **On its monitor**, the window is moved and shrunk to be wholly inside the visible area. **Without that monitor** it is
  centred on the main one, shrunk if it doesn't fit there. It is never smaller than the minimum, even on a smaller screen.
- **On Wayland** the size and maximized come back, also if the monitor is smaller now, but an app can't know or set where its
  window is. The compositor can: `Saved::options` gives the window the app's id, and a rule for that id remembers the position.
  In KDE, once per app: System Settings, Window Rules, a rule for the window class with Position set to "Remember". In Sway a
  rule sets a fixed place: `for_window [app_id="my-app"] floating enable, move position 100 100`.
  `Saved::place` is for an app that sets the options itself.
- **A fullscreen window** reopens as a normal one.
- **It saves when the window has closed, and when the app quits with it open.** A killed process keeps the older file. A failed
  save is a warning through `tracing`.
- `on_window_should_close` stays the app's: GPUI holds only one callback for it.
- The app's values share one JSON object with `bounds`, `maximized` and `display`, so they are a struct with other names.
- Several windows: a file and a `keep` for each.

Not checked on real monitors, on Windows (minimizing, signing out), or on Wayland, where the compositor places windows and only the
size and maximized matter. The crate is empty on macOS, as CI can't link GPUI for it from Linux.
