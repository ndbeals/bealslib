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
    let min = size(px(960.), px(640.));
    let saved = beals_window_state::load::<Extra>(&path);
    let (bounds, display) = saved.place(size(px(1280.), px(760.)), min, cx);
    let sidebar = saved.app.sidebar;
    let options = WindowOptions {
        window_bounds: Some(bounds),
        display_id: display,
        window_min_size: Some(min),
        ..WindowOptions::default()
    };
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
- **On Wayland** the compositor places it, and it keeps its size even if the monitor is smaller now.
- **A fullscreen window** reopens as a normal one.
- **It saves when the window has closed, and when the app quits with it open.** A killed process keeps the older file. A failed
  save is a warning through `tracing`.
- `on_window_should_close` stays the app's: GPUI holds only one callback for it.
- The app's values share one JSON object with `bounds`, `maximized` and `display`, so they are a struct with other names.
- Several windows: a file and a `keep` for each.

Not checked on real monitors, on Windows (minimizing, signing out), or on Wayland, where the compositor places windows and only the
size and maximized matter. The crate is empty on macOS, as CI can't link GPUI for it from Linux.
