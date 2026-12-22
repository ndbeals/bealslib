# Platform review: follow-ups

A review of every crate, template, script and CI step for code that is right on one OS only
(2026-12-22). What it fixed is in the commits. This lists what it left.

## Not run

- Tests ran on Linux. Windows and macOS were type-checked and linted from Linux, except
  `beals-telemetry`'s `delivery` (its C dependency doesn't cross-compile). FreeBSD was only
  type-checked, the libraries alone. CI is the first real run of the rest.
- macOS: `force_stop` on a daemon whose file was replaced falls back to the process's name.
  `force_stop_kills_a_daemon_whose_file_was_deleted` shows in CI whether macOS works as assumed.
- The last fixes before v0.2.0 (`be46201`) were linted for Linux, Windows and macOS, not for FreeBSD.
- Nobody looked at the CI results of the platform pass (`d6fd774`) or of v0.2.0 (`ec7c65f`).

## Open

- **`Autostart` has a Windows backend only.** For another OS, fill in `register_entry`,
  `unregister_entry`, `entry_registered` and `start_entry` in `beals-daemon/src/platform/unix.rs`.
- **`Autostart` on Windows never ran.** CI runs the tests that use a scratch registry key and ask
  Task Scheduler for a task that isn't there. Creating a task needs a person:
  `BEALS_LIVE_AUTOSTART=1` and `live_each_kind_of_entry_replaces_the_other`, from a normal and from an
  elevated prompt. Then check by hand that an elevated entry starts at sign-in, and that `start` runs it
  from a process that isn't elevated.
- **Windows, a paste in the TUI:** crossterm reports none there, so a pasted line break is an Enter and
  can confirm the form. Documented in `tui/terminal.rs`. Dropping an Enter that arrives together with
  characters might do, but needs trying on a real console.
- **macOS, network volumes:** std's `sync_all` is `F_FULLFSYNC` alone, which some of them are said to
  refuse. A config save (`beals-files`) and the telemetry spool would then fail. Falling back to
  `fsync` is the usual answer; check on a Mac which error comes back.
- **macOS and BSD, a full listen queue** refuses the connection, so a live but stuck daemon looks like
  one that isn't running (documented on `beals_ipc::connect`). `stop_daemon` could ask the lock first.
- **`beals update` in a subfolder whose name isn't UTF-8** (Linux), or perhaps one with a decomposed
  accent (macOS), says "commit first" although it is committed: `git::relative_to` is lossy.
- **Windows, no test** that deleting old telemetry runs leaves a junction alone (the Unix twin is
  `links_are_never_followed`).
- **Windows, old consoles:** colour codes on stderr can show as text; nothing turns on their
  processing.
- `beals-platform` still has backends for Windows only. For another OS, each neutral call has one
  function to fill in, in `beals-platform/src/platform/unsupported.rs`; telemetry's process gauges follow from
  `process_stats` there.
- **What `schtasks /query /hresult` returns for a missing task is a guess.** No source confirmed it, so
  `task_found` (`beals-daemon/src/platform/windows_entry.rs`) reads "not found", "path not found" and a
  plain 1 as "no task". On a Windows that ignores `/hresult`, any other failure then also reads as "no
  task". Note the real code on a PC and narrow it.
- **An elevated autostart entry's program isn't checked.** If a normal user can write to that file, they
  can run code as administrator. Only the docs of `Autostart` say so; `register` could refuse it.
- **Telemetry takes 8 process snapshots per metrics collection**, one per gauge, where it took 1 before
  (`beals-telemetry/src/process_gauges.rs`). Left because collections are rare; share one if it shows up.
- **Not behind a neutral call yet:** program icons, activating and closing windows, the tray. Left out of
  v0.2.0 on purpose; add each when an app needs it on a second OS.
