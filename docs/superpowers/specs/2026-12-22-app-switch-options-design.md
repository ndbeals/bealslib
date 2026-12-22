# Options that let an app switch without losing behaviour

Approved by the owner on 2026-12-22. The reference is `../alt-tab` (read at `bcb8c42`). Plan:
[the plan](../plans/2026-12-22-app-switch-options.md).

**Rule for all of it:** defaults keep today's behaviour exactly. An app that sets nothing sees the same
files, names, messages and defaults. Constructors keep their signatures; a new public field breaks only
full struct literals, and the upgrade notes list those.

## 1. beals-instance: `App::windows_layout`

`WindowsLayout::Split` (default) is `%APPDATA%\<name>\config` and `%LOCALAPPDATA%\<name>\data`.
`WindowsLayout::Flat` is `%APPDATA%\<name>` and `%LOCALAPPDATA%\<name>`. It does nothing elsewhere.

Checked against the shorter paths:

- The two folders differ because their bases do. The `--config-dir` guard compares whole folders, so it
  needs no change: the real folder, its protected sub-folders and a flag whose own protected sub-folder
  is the real one (`%APPDATA%` when a protected name equals the app's) are refused.
- `%APPDATA%\<name>\config` (the `Split` folder) becomes a plain folder inside the real one: allowed.
- `Home::at` uses `<base>/config` and `<base>/data` whatever the layout, so they never coincide.

This reverses "the crate gets no folder override" of 2026-12-17.

## 2. beals-files: `Timing`, `watch_files`, `file_changes`

- `Timing { quiet, longest: Option<Duration> }`, `Default` = `QUIET` and `Some(LONGEST)`;
  `Quiet::new(timing)`.
- `watch_files(places, timing, on_change) -> io::Result<FileWatch>`: a thread owns `Watching`, `Quiet` and
  the timers. All decisions are in a struct that is told the time, so 30 s and 10 s waits are tested
  without waiting. The thread sleeps on a condition variable that `Hints` also signals.
- A file's stamp is its size and modified time. The first set is taken on the caller's thread. After
  each `refresh` the files are compared again, so nothing is missed between two sets of watches.
  A read error other than "not found" keeps the last stamp: a file that is locked for a moment didn't go.
- `FileWatch`'s drop sets a flag, wakes the thread and joins it, except on the watch's own thread.
- `file_changes(places, timing) -> io::Result<FileChanges>`, `changed().await -> Option<()>`: a
  `tokio::sync::mpsc` channel of one. Full means "already kept"; closed means the thread ended.

## 3. beals-platform: `windows::FactsReader`

`new()` and `facts(&mut self, WindowId) -> Facts`. It joins the thread's apartment (multithreaded, or
single-threaded where the thread is that already), keeps that initialisation until after the interface is
released, and is `!Send` and `!Sync`. What to do about a failed call is in `kept.rs`, which has no Windows
code and is tested everywhere:

- an error that means "the server is gone": make the object again and ask once more;
- any other error (a closed window): `None`, and the object stays;
- no object could be made: `None`, and try again after 2 s, not on each call.

## 4. beals-telemetry

- `Options::files: Files` (`Daily` or `PerRun`). A run folder is `<log_dir>/<YYYY-MM-DD>_<HH-MM-SS>_<pid>`,
  made with a call that fails if it exists, when the first file needs it; one per process.
  `Telemetry::run_dir()` gives it. The readable log is `<stem>-<day>.log`, the stem being `file_prefix`
  without a final `.log`. `tracing-appender` rotates at midnight UTC, so `PerRun` uses the crate's
  `Daily` writer.
- `Options::keep_days: Option<u32>`, default 14. In `PerRun`, folders that match the pattern exactly are
  deleted by the newest file inside, never through links, never this run's.
- `Delivery::keep_rejected: Option<Duration>`, default 14 days.
- `Readable::level_var: &'static str`, default `RUST_LOG`.
- `Delivery::keep_unsent: bool`, default `false`: an unusable endpoint then leaves the spool alone.
  `delivery: None` and `<ENV_PREFIX>_TELEMETRY=off` always purge.
- `Readable::file: bool`, default `true`.

## 5. beals-config: `tag_after`

`#[file(tag = "action", tag_after = "keys")]`, or `TableShape::tag_after("keys")` on a hand-written variant.
The place of the tag is its place among the variant's shape fields. New text puts the tag after the last
written field that comes before it in the shape; patching already adds fields in shape order. A key the
derive can see is missing is a compile error; one inside a flattened or held type panics when the shape
is made. A new key goes after the nearest earlier field *in the new order*, as every field does.

## Not included

A generic undo for snapshots, a crash-restart supervisor, request/response framing in `beals-ipc`.
