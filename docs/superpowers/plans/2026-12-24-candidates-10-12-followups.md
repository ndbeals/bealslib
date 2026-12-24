# Elevated autostart, tray supervision, MSI template: follow-ups

What the last three patterns of `docs/candidates.md` leave open (2026-12-24). There is no plan or spec: the code came
from the apps.

## Not run on Windows

Built, linted and tested on Linux only. The next push to `main` is the first real run of:

- `beals-platform`'s `windows::MessageLoop` and its tests (`platform/windows/main_loop.rs`), and `beals-daemon`'s
  `is_crash` for Windows. Neither was compiled.
- `scripts/msi-info.ps1` of the `msi` template: tavo's, without the parts about dialogs.

## The `msi` template

- **Tried in a container** with WiX 3.11 on Wine 10: both versions of a sample app built, installed to a folder of their own,
  upgraded there, refused a downgrade and uninstalled. That took `mszip` compression and no ICE validation, as Wine
  can do neither the real ones. **Not tried:** `cargo packager` itself (it builds MSIs on Windows only), and what the actions
  do to a running app, a scheduled task or a `Run` value.
- [ ] Before an app ships one, by hand on a Windows PC or VM: upgrade with the app running and autostart on (the
  entry must stay), then uninstall (it must go). Wine doesn't set `UPGRADINGPRODUCTCODE`, so there an upgrade removes
  the entry too. tavo's `scripts/test-install.ps1` does this for tavo and is a start for others.
- An uninstall removes a `Run` value only for the user who uninstalls.
- **Not in it:** tavo's start page and "Launch" box, alt-tab's tasks that the installer itself registers, a CI job that builds the
  MSI (tavo's `package.yml`), signing, ARM64.
- After `beals template upgrade-deps` moves `cargo-packager`, compare its `main.wxs` with the template's.

## Tray supervision

- **The apps still have their own.** PCPanel-rs's `status.rs` and most of `link.rs`, alt-tab's `restart.rs`, and the message
  loops of tavo and PCPanel-rs can go when they switch.
- **Not in it:** a daemon that starts its tray, through Explorer when it is elevated (tavo's `tray.rs`). Only tavo does that.
- A panic that unwinds (exit code 101) isn't a crash for `run_restarting`, as in alt-tab.
