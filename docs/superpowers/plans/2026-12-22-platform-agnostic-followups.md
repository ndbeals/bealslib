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
  The next push to `main` is the first real run. New there: the macOS launch agent's test, the junction test, and
  `a_missing_task_has_a_code_of_its_own`.
- **`a_missing_task_has_a_code_of_its_own` may fail**, and then says which code `schtasks` really gives: put that in
  `task_found` (`beals-daemon/src/platform/windows_entry.rs`). If it passes, the plain 1 there can go.

## Needs a person

- **An elevated `Autostart` entry on Windows:** `BEALS_LIVE_AUTOSTART=1` and
  `live_each_kind_of_entry_replaces_the_other`, from a normal and from an elevated prompt. Then check by hand that an
  elevated entry starts at sign-in, and that `start` runs it from a process that isn't elevated.
- **`run_elevated` on Windows (2026-12-24):** never compiled or run there yet: it was written on Linux, against the source of
  the `windows` crate. CI compiles it; no test can answer the prompt. By hand, from a process that isn't elevated: accept the
  prompt (the program's exit code comes back) and refuse it (`PermissionDenied`).
- **A plain entry at a real sign-in**, on a Mac and on a Linux desktop. The tests only look at the file.
- **A paste with line breaks into the TUI, on a real Windows console.** Keys that come within 5 ms of each other count as
  a paste, and their Enters are dropped (`burst_keys`). If a paste still confirms the form, `BURST` is too short.
- **Colour codes in an old Windows console** (`stderr_takes_colour`).
- **A config save on a macOS network volume.** `sync_file` falls back to `fsync` for the errors such a volume is said to
  give; no Mac was at hand to see the real one.

## Open

- **`beals update` in a folder with a decomposed accent (macOS)** may say "commit first" although it is committed: git
  stores the composed spelling. Never seen; a folder whose name isn't UTF-8 works now.
- **On Linux, `beals-platform` has everything but other processes and priority**, on Wayland only (wlroots compositors
  and KDE; attention on KDE alone). **On macOS it has no backend at all**, except for the few calls its README names.
  Each neutral call has one function to fill in, in `beals-platform/src/platform/unsupported.rs`.

## Decided

- **`register` doesn't check who can write to an elevated entry's program.** The docs say where it must be. Refusing
  would stop the owner's own builds from being registered.
- **Program icons, activating and closing windows, and the tray** get a neutral call when an app needs one on a second
  OS, not before.
