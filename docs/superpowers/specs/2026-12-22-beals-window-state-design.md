# beals-gui slice 3: beals-window-state

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-window-state-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md), but a crate of its own that doesn't depend on `beals-gui`.

## Intent

A window reopens as it was left: size, position, maximized, monitor. PCPanel-rs has this
(`../PCPanel-rs/crates/pcpanel-gui/src/window_state.rs`); tavo and alt-tab always open centred.

## The app's side

```rust,ignore
let saved = beals_window_state::load::<Extra>(&path);          // Saved<Extra>, never fails
let (bounds, display) = saved.place(default_size, min_size, cx); // for WindowOptions
// open the window, then:
beals_window_state::keep(path, window, cx, |cx| Extra { add_width: .. }); // or |_| ()
```

- The app gives the path, the default size and the minimum size. Paths, instances and "no file in fake or screenshot runs" stay in
  the app: it doesn't call `keep` then.
- `Extra` is any serde type with `Default`; its fields sit beside the placement in one JSON object, so PCPanel-rs's
  `{bounds, maximized, display, add_width}` still reads. An app with nothing to add uses `()`.

## Decisions

| Question | Rule |
|---|---|
| Missing or broken file | Defaults. The placement and the app's values are read apart, so one broken half doesn't lose the other. |
| Monitor there, but its resolution or scale changed | Shrunk to its visible area and moved to be wholly inside it. A window that was left partly off the screen comes back whole. |
| Saved size under the minimum | The minimum wins, even over a smaller screen. |
| Monitor gone | Centred on the main one, keeping the size (within the same limits). |
| Wayland | The compositor places the window. It keeps its size, not limited to the monitor: GPUI's monitor sizes are too small there with a fractional scale. The size is saved without the window's own shadow, which is added again after opening. |
| Closed before the frame after a change | Saved too, but for "not maximized any more", which only a drawn frame tells from minimizing. |
| Fullscreen | Reopens as a normal window at its restore size, as today. |
| When it saves | When the window has closed, and when the app quits with it open. A killed process keeps the older file. |
| `on_window_should_close` | Not used: GPUI holds one callback per window, so it stays the app's, and the kit's own title bar button closes with `remove_window()`, which doesn't ask it. The crate notes the place as it changes instead. |
| Closed while minimized from maximized | Meant to be fixed: the place is noted on the next drawn frame and only while the window is visible, and a minimized window draws none. **Not checked on Windows.** |
| Saving | `beals_files::RealFs` (atomic replace, folder made if missing). It brings no crate that the workspace's Windows and Unix builds lack. A failure is a warning through `tracing`. |
| Several windows | One file and one `keep` per window; nothing more. |

## Can't be checked here

Real monitors, scale changes, minimizing, session end on Windows, and Wayland, where the compositor places windows and only size and
maximized matter. The follow-ups file lists them for a look by eye.

## Migration notes (also for slice 13)

- **PCPanel-rs:** `window_state.rs` goes, but for `file()` and an `Extra { add_width: Option<f32> }`.
- **tavo:** `load`/`place` at `main.rs:116`, `keep` when the window is open; the path in its instance's data folder.
- **alt-tab:** `window_width`/`window_height` in its config are the default size, for the first start and after a reset. Once there is a
  remembered size, that wins; when the user changes the two settings, the app applies them at once and the next close remembers them.
