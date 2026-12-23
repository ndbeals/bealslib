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
