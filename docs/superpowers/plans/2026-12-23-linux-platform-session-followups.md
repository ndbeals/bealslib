# Linux parts of beals-platform: session follow-ups

What the session of 2026-12-23 left: session events, idle time, icons, KDE desktops and attention (merged in `f3d48ec`,
not pushed by that session). What each part leaves out, and what was tried by hand, is in
[the crate's follow-ups](2026-12-15-beals-platform-followups.md) under "Linux scope". This has the rest.

## Worth fixing

- [ ] **KWin: `app_windows` can give the old order right after a focus change,** and no event follows. This matters for
  alt-tab. The live test waits for the order, so it no longer shows it. One way: hold back the `Focused` event until the
  new stacking order is there.
- [ ] **An app can't tell that locks never come.** With swaylock or hyprlock no `Locked` is sent, yet `missing()` doesn't
  name `Lock`: logind has the property, only nobody sets it. The README says so; the code doesn't.
- [ ] **An app can't tell that a hold keeps nothing waiting.** If logind refuses the delay lock, or before it has given it
  (a moment after `watch_session` returns), `Sleeping` and `Ending` come as usual.
- [ ] **`CLAUDE.md` still says `beals-platform` is "mostly Windows only so far".** The spec's feature table also predates
  `session` turning on `windows-list`.

## Shortcuts and limits in the code

- A lock and unlock that both happen while the app's callback runs are not told: zbus keeps only the last value.
- `idle_time` uses the first seat only (`shortcut:` in `wayland/idle.rs`).
- Icons: each call reads the theme's index again, and an `exe_icon` reads every `.desktop` file. The time was not measured.
  A picture's size isn't limited before it is decoded.
- `exe_icon` compares file names only, so two programs of the same name can get each other's icon.
- `icons` and `session` added 46 packages to `Cargo.lock` (`resvg`, `zbus` and what they need; a few are for
  Windows only and aren't built on Linux). Build time and binary size were not measured.

## Checked less than it may look

- **Windows and macOS were only linted,** from Linux. The Windows code is unchanged, but `session` now builds with
  `windows-list` there. Built and tested alone on Windows 11 on 2026-12-23.
- **The run with zbus's `tokio` feature, and the one with KDE's real lock screen, came before the fix for polkit**
  (`DelayLock` in `logind.rs`). Neither was repeated after it. The real logind in the emulated PC was.
- **The idle inhibitor was tried on Sway only.** What the docs say of KDE 6.3 follows from its protocol version.
- **The final merge into `main` got `cargo check` only.** All tests ran on the branch with `main` merged in, one commit
  earlier (that commit changed `mise.toml` and `beals.lock`).
- **`live_*` tests pass without doing anything outside their container:** they return at once if its variable isn't set.
- `test-wayland` isn't in CI, and its images take whatever versions Debian has when they are built.

## Doing the trials again

None of this is in the repo; the images were deleted.

- **Newer compositors:** `archlinux:latest` with `kwin` and `sway`, `setcap -r` on both programs, and the repo's
  `each-test.sh`, `tests.desktop` and `applications.menu`.
- **A real logind:** QEMU without KVM in a Docker container without network, with Debian 13's `nocloud` image. It boots in
  about 20 s. A test unit goes in through `-smbios type=11,value=io.systemd.credential.binary:systemd.extra-unit.NAME=…`
  and a drop-in for `multi-user.target`; `systemd-firstboot` needs a drop-in too, or it waits for a key. The program goes
  on a second disk (`mke2fs -d`), and the output to a second serial port, because the login prompt hangs up the first.
  `wakealarm` of the PC's clock ends the suspend. Never suspend from a container without the VM: it would be the host.

## Left lying around

- The worktree `.claude/worktrees/wayland-kde` and its branch `worktree-wayland-kde`: merged, so both can go.
- The Docker images `beals-sway`, `beals-kwin` and `beals-logind`: `test-wayland` uses them.
