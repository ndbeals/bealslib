# Platform review: follow-ups

A review of every crate, template, script and CI step for code that is right on one OS only
(2026-12-22). What it fixed is in the commits. This lists what it left.

## Checked in CI

v0.2.0 (`ec7c65f`) passed on Windows, Linux and macOS. So these are no longer open:

- The tests with a scratch registry key and the query for a missing task passed on Windows.
- macOS: `force_stop` on a daemon whose file was deleted works as assumed.

The macOS jobs of `d6fd774` and `c60b7f1` were cancelled after exactly 15 minutes without a log line. That looks like no
runner being free, not a failing test. So `c60b7f1` itself never ran on macOS.

## Not run

- What was done after that (the second half of 2026-12-22) ran on Linux only. Windows and macOS were linted from Linux,
  FreeBSD the libraries alone, all without `beals-telemetry`'s `delivery` (its C dependency doesn't cross-compile).
  The next push to `main` is the first real run. New there: the macOS launch agent's test
  and the junction test.

## Needs a person

- **`run_elevated` on Windows (2026-12-24):** never compiled or run there yet: it was written on Linux, against the source of
  the `windows` crate. CI compiles it; no test can answer the prompt. By hand, from a process that isn't elevated: accept the
  prompt (the program's exit code comes back) and refuse it (`PermissionDenied`).
- **A plain entry at a real sign-in**, on a Mac and on a Linux desktop. The tests only look at the file.
- **A config save on a macOS network volume.** `sync_file` falls back to `fsync` for the errors such a volume is said to
  give; no Mac was at hand to see the real one.

## Windows 11, in a VM (2026-12-23)

`mise run test-windows-vm` (`scripts/windows-vm/`) now does the checks that needed a real Windows desktop: the test suite, the
`live_*` tests, restarts of Explorer, virtual desktops, a real lock, sign-in with autostart entries, log-off and
shutdown. By hand, pasted line breaks never confirmed the TUI's form, and `stderr_takes_colour` was right in the old console. What they left:

- [ ] **Windows doesn't always wait for a `Sleeping` hold.** In 4 of 6 real sleeps (S3) the app's log stops 0.25 to 0.6 s after
  `Sleeping`, with the hold still there; `SLEEP_HOLD_LIMIT` promises 1.5 s. In 2 it waited. After 3 of the 4 the VM was reset, so
  lost writes aren't ruled out there; in the other the app went on after waking. Only seen in the VM: try it on a PC first. The `sleep` check shows it.
- [ ] **`task_found` can lose its plain 1** (`beals-daemon/src/platform/windows_entry.rs`):
  `a_missing_task_has_a_code_of_its_own` passes on Windows 11 and on CI. Windows 10 wasn't tried.
- **Waking up:** `Woke`, the lock state and the display came as they should the times the VM woke. Often it didn't, or took minutes;
  the cause wasn't found. After hibernation it started afresh.
- **Not tried:** Windows 10, several screens.

## Open

- **`beals update` in a folder with a decomposed accent (macOS)** may say "commit first" although it is committed: git
  stores the composed spelling. Never seen; a folder whose name isn't UTF-8 works now.
- **On Linux, `beals-platform` has everything but other processes and priority**, on Wayland only (wlroots compositors
  and KDE; attention on KDE alone). **On macOS it has no backend at all**, except for the few calls its README names.
  Each neutral call has one function to fill in, in `beals-platform/src/platform/unsupported.rs`.

## Decided

- **`beals`' screens don't work in the old Windows console** ("legacy console mode", an optional feature on Windows 11): it ends
  with "SetUnderlineColor not supported by winapi" before it writes anything. Not worth fixing; `--no-tui` works.
- **`register` doesn't check who can write to an elevated entry's program.** The docs say where it must be. Refusing
  would stop the owner's own builds from being registered.
- **Program icons, activating and closing windows, and the tray** get a neutral call when an app needs one on a second
  OS, not before.
