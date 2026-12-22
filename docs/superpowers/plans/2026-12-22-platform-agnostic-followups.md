# Platform review: follow-ups

A review of every crate, template, script and CI step for code that is right on one OS only
(2026-12-22). What it fixed is in the commits. This lists what it left.

## Not run

- Tests ran on Linux. Windows and macOS were type-checked and linted from Linux, except
  `beals-telemetry`'s `delivery` (its C dependency doesn't cross-compile). FreeBSD was only
  type-checked, the libraries alone. CI is the first real run of the rest.
- macOS: `force_stop` on a daemon whose file was replaced falls back to the process's name.
  `force_stop_kills_a_daemon_whose_file_was_deleted` shows in CI whether macOS works as assumed.

## Open

- **`Autostart` has a Windows backend only**, and only runs an entry. For another OS, fill in
  `start_entry` in `beals-daemon/src/platform/unix.rs`. Registering and removing entries would be
  methods beside `start`; the apps do that themselves today.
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
- `beals-platform` still has backends for Windows only, and telemetry's process gauges too. Each is a
  feature of its own.
