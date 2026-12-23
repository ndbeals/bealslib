# beals-gui slice 12: overlay windows, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-12-overlay.md`. Spec:
[slice 12](../specs/2026-12-22-beals-gui-12-overlay-design.md). Limits as in slice 1's plan. Not compiled.

## Task 1: `src/overlay.rs` and `src/overlay/windows.rs` **[self]** (`unsafe`, and it can't be built here)

- [ ] `overlay_options` from the two sources; `#[cfg(windows)]` for the module, `Ok(())` on other systems.
- [ ] `remove_frame` and `enable_click_through` moved as they are from `win32.rs:37-94`, with `hwnd` and their comments; keep the check of the last error.
- [ ] `Cargo.toml`, Windows only: `raw-window-handle` (0.6, as GPUI has), `windows` from the workspace with `Win32_Foundation`, `Win32_Graphics_Dwm`, `Win32_UI_WindowsAndMessaging`. **Compare the workspace's `windows` version with what the code was written
  for** and adapt the calls by reading its source.
- [ ] `#![allow(unsafe_code)]` in that file only, with the reason, as other crates here do it. Then the `rust-unsafe-review` skill on the file.

## Task 2: tests and docs **[self]**

Headless: a window opens with `overlay_options`, isn't active, and both calls give `Ok` on Linux. README section, `CLAUDE.md`'s line, follow-ups "not checked for Windows".

Commit: `feat(beals-gui): options for an overlay window`.
