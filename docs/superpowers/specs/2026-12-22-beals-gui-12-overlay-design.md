# beals-gui slice 12: overlay windows

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-12-overlay-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slice 2.

alt-tab's switcher and PCPanel-rs's volume overlay both open a window that floats over everything without taking the focus. The shared part:

| Item | Does |
|---|---|
| `overlay_options(bounds, display) -> WindowOptions` | a popup without title bar, not focused, not movable or resizable, transparent, drawn at full rate though it is never active (`inactive_frame_interval: None`) |
| `remove_frame(window) -> Result<(), String>` | Windows: no border and shadow of the system's around it |
| `click_through(window) -> Result<(), String>` | Windows: clicks go to what is under it |

- From `../alt-tab/crates/alt-tab/src/overlay.rs:45-62`, `../PCPanel-rs/crates/pcpanel-overlay/src/window.rs:248-292` and `win32.rs:37-94`. Where the two apps' options differ, the function takes what both have and the app sets the rest on the result.
- The calls exist on every OS and do nothing on Linux, where the compositor decides (Wayland layer shell is GPUI's `WindowKind`, the app's choice). **Clicks go through only on Windows.** The doc comments say so.
- The two Windows functions need `unsafe`: one module, `src/overlay/windows.rs`, with a `SAFETY` comment on each call, as the original has.
- **Not checked for Windows:** neither compiled nor run here. The follow-ups say so, with a look by eye: no frame, clicks pass, the game or window under it keeps the focus.

Left out: alt-tab's own surface code (rounded corners, no-activate, its focus catcher), the display under the mouse and its name (PCPanel-rs only), showing and hiding.
