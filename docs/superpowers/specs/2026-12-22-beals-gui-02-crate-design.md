# beals-gui slice 2: the crate, its dependencies and CI

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-02-crate-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md).

## Intent

A crate on gpui-kit 1.1 that builds, tests and lints here and in CI, with the three smallest pieces the apps duplicate. Later
slices only add modules.

## What it has

| Item | Replaces |
|---|---|
| `contrast(a, b)`, `readable(preferred, background, fallback)` | `../alt-tab/crates/alt-tab-ui/src/theme.rs:142-175`, PCPanel-rs's test helpers in `../PCPanel-rs/crates/pcpanel-gui/src/theme/palette.rs` |
| `Embedded::<Files, _>::before(rest)`: the app's embedded files, then another source's | `AppAssets` in `../tavo/crates/tavo-gui/src/assets.rs` and `../PCPanel-rs/crates/pcpanel-gui/src/assets.rs` |
| `load_fonts::<Files>(cx)` | `load_fonts` in the same tavo file, `../PCPanel-rs/crates/pcpanel-gui/src/theme/fonts.rs` |
| `icon_image(icon)`, feature `icons` | `to_image` in `../alt-tab/crates/alt-tab/src/icons.rs`; with `beals_platform::exe_icon`, 105 lines of Win32 in `../PCPanel-rs/crates/pcpanel-overlay/src/win32.rs:133-237` |

- tavo has a third source between its own files and the kit's: `Embedded::before` takes any `AssetSource`, so its few lines for
  `Picked` stay in the app.
- `load_fonts` returns the error, where the apps log it: the crate has no logger.

## GPUI version, on the facts

- The brief said tavo is on gpui-kit 0.13.0. That was so at `eaf1698`; `1a78e41` after it moved to 1.1.0 / gpui-fast 0.1.24.
- tavo's follow-ups said of the move to 1.0: wait for a gpui-fast release with the fix, then "verify clicks redraw without moving
  the window". `1a78e41` says 0.1.24 has the fix and removes that note. **Nothing records that anyone looked at the window
  afterwards**, so 1.1 is known good from its author's word and from tests, not by eye.
- At the time of writing 1.1.0 and 0.1.24 are the newest on crates.io.

## Cost, and other systems

- **Linux:** building needs fontconfig's development files (`libfontconfig-dev` on Debian and Ubuntu): without them
  `yeslogic-fontconfig-sys`'s build script panics. They were installed here; GitHub's Ubuntu image doesn't list them, so CI
  installs them. The tests link no system library beyond libc's. A cold build took about 3 minutes here on 12 jobs, and the
  lock file gets 540 more packages, those of the other systems included. Every workspace-wide build, lint and test now includes GPUI.
- **Windows:** gpui-fast compiles a resource script when it is built. That needs `llvm-rc`, which isn't there on a plain Linux.
  `.github/cross/zigrc.sh` uses zig's resource compiler, already pinned in `mise.toml`. Clippy for Windows passes from Linux with
  it. **Linking and running there were not tried:** that needs Microsoft's SDK, so CI does it first, after a push.
- **macOS:** the crate is empty (overview, decision 5).

## What CI does after a push

- **Downloads that are new:** the `libfontconfig-dev` package with `apt-get` in `test.yml`'s Linux job, and the 540 more crates from
  crates.io, in every job that builds.
- **Not new:** the Windows job already downloads Microsoft's CRT and SDK with `cargo-xwin`, **which accepts their licence**, and zig
  is already pinned in `mise.toml` and installed there. The zig wrapper downloads nothing and accepts nothing.
- So this slice adds no licence to accept. Locally nothing changes either: only `env.sh` downloads the SDK, and agents don't
  source it.
- The caches of the jobs grow, and the first run after the push has none of GPUI in them.

## Left out

alt-tab's `status_text` (one line over `readable`), an icon cache (alt-tab evicts, PCPanel-rs doesn't), re-exporting gpui-kit (an app
has it anyway, and cargo keeps them one version).
