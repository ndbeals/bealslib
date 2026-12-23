# beals-gui follow-ups

## What an app notices

- `beals_config::Labels` no longer has `Eq`, because a hint's step is an `f64`. `PartialEq` stays.
- A `Labels { .. }` that names every field needs `..Labels::default()`, for the new `hints`. None of alt-tab, tavo and
  PCPanel-rs has one.

## Not checked

- Windows: `beals-gui` was only type-checked for it, from Linux. Linking its tests with the resource file that zig's
  compiler makes (`.github/cross/zigrc.sh`), and running them, happens in CI first.
- The `apt-get` step of CI's Linux job, and how long CI takes with GPUI in it (its jobs stop after 60 minutes).
- Redraws on gpui-kit 1.1. With 1.0, tavo's window stopped redrawing until it was moved. tavo's own notes say
  gpui-fast 0.1.24 has the fix and no longer ask for a look, but no look is recorded.
- `beals-window-state` on real screens, by eye: a monitor taken away or put back, a changed resolution or scale, a
  minimum larger than the screen. On Windows: a window closed while minimized from maximized (it should reopen
  maximized), and signing out with the window open. On Wayland, where the compositor places windows: size and
  maximized, over several restarts, with the kit's own window border and with a fractional scale. The window must
  neither grow nor shrink. Closing it while fullscreen may still make it larger by its shadow.
- The new crates weren't built for Windows from slice 3 on, nor for macOS (where they are empty). CI does both.
- The overlay's `remove_frame` and `click_through` were neither compiled nor run on Windows: the code comes from
  PCPanel-rs, adapted by reading from `windows` 0.62 to 0.101. To see by eye: no border or shadow around the overlay,
  clicks reach what is under it, and the window or game under it keeps the focus.
