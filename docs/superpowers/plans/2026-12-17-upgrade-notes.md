# Moving an app to these crates, or past v0.1.9

What an app notices, collected at the end of the debt cleanup of 2026-12-17. The API breaks, so the next
release is 0.2.0. Most of this comes from reading the code; no app was built against it.

## Every app

Windows and sessions (`beals-platform`):

- **Each thread needs COM of its own** for app ids and desktops in `app_windows` and `facts`. Borrowing
  another thread's multithreaded apartment no longer works.
- **A focus callback can't start single-threaded COM** on its thread.
- **`Woke` comes once per wake.** Look for code that counted on the repeats.
- **A watch ends when its callback panics**, and only `Watch::is_running()` tells.
- **Dropping a watch waits for its callback**, so the callback must return.

Daemon and IPC:

- `start_via_task(name)` (Windows only) is now `Autostart::new(name).start()`, on every OS (2026-12-22).
- `StartOptions::new` takes only the `ExeSpec`.
- `Daemon` has `type Info`, `info` and `protocol_of` instead of `protocol`, and `ensure_compatible` gives
  back the daemon's whole info.
- `RpcDaemon::shutdown` succeeds when the daemon hangs up before it answers.
- `Hooks::connections` runs under a lock: it must not block or panic.
- The members closure of a client also runs for notifications and unsubscribe lines, on jsonrpsee's task.
- Unix: `connect` refuses a server that is neither the endpoint's user nor root.
- `force_stop` refuses when the program's path changed between the check and the kill. On macOS it
  refuses a daemon that runs as root.

Files and settings:

- A missing final newline in a TOML file stays missing.
- Root acting for a user refuses a lock file that isn't theirs, and a config file that isn't theirs
  unless everybody may read it. Before an app uses `ActFor::Invoker`, fix the two open limits in
  [the instance and daemon follow-ups](2026-12-15-beals-instance-daemon-followups.md).
- The `FileType` derive refuses attributes that had no effect or only failed at run time: `rename_all`
  on a newtype, `default` on a struct's `flatten` field, and list, map or choice options on a field
  that is none of these.
- A committed JSON Schema can change: a map with `exactly_one` has `minProperties` and `maxProperties`,
  and a second type of the same name is `Name_2`.

Telemetry: process gauges have gaps instead of zeros when a read fails. Look at dashboards and alerts.

The `rust` template denies undocumented `unsafe` blocks and more than one operation per block. alt-tab,
PCPanel-rs and lghub-rs have about 460 `unsafe` blocks, and nobody counted how many break that. Plan it
with the move, or start with the lints at `warn`.

## alt-tab

Its folders (`%APPDATA%\alt-tab`, `%LOCALAPPDATA%\alt-tab`) are not laid out as `beals-instance` does it
(`...\alt-tab\config`, `...\data`) by default. alt-tab keeps its folders with
`windows_layout: WindowsLayout::Flat` and moves nothing. (This replaces the choice of 2026-12-17, to move the
files once and give the crate no override.) Its other settings are in the next section.

## Options added on 2026-12-22

Design: [the options an app needs to switch](../specs/2026-12-22-app-switch-options-design.md). An app that
sets none of them sees no change.

**Stops compiling:** only a struct literal that lists every field. Add the field, or end the literal with
`..X::new(..)`:

| struct | new fields | as before |
|---|---|---|
| `beals_instance::App` | `windows_layout` | `WindowsLayout::Split` |
| `beals_telemetry::Options` | `files`, `keep_days` | `Files::Daily`, `Some(14)` |
| `beals_telemetry::Delivery` | `keep_rejected`, `keep_unsent` | `Some(Duration::from_hours(336))`, `false` |
| `beals_telemetry::Readable` | `file`, `level_var` | `true`, `"RUST_LOG"` |

**New calls:**

- `beals-files`: `Timing`, `Quiet::new`, `watch_files` (a thread and a callback) and `file_changes`
  (`changed().await` on any engine).
- `beals-platform`: `windows::FactsReader`, for a thread that reads many windows.
- `beals-telemetry`: `Telemetry::run_dir`.
- `beals-config`: `#[file(tag_after = "..")]` and `TableShape::tag_after`.

What alt-tab sets, and what to look at when it does:

- **Folders:** `WindowsLayout::Flat`. One lock per session: put the session ID in the lock's stem.
- **Config watch:** `Timing { quiet: Duration::from_millis(200), longest: None }`.
- **Telemetry:** `Files::PerRun`, `level_var: "ALT_TAB_LOG"`, `keep_unsent: true`; in the distributed build
  `local_files: false` and `Readable { file: false, .. }`.
- **`Files::PerRun` deletes old run folders**, those alt-tab made before the switch too, since their names are
  the same. It never deleted any: `keep_days: None` keeps that.
- **`ALT_TAB_LOG=alt_tab=debug`** shows only alt-tab's own messages here. alt-tab adds `info` for everything
  else: `level_adds: true` does that (past v0.2.0, as is skipping only the directives that aren't valid).
- **Turning telemetry off deletes the spool** (`delivery: None`). alt-tab keeps it, unsent, until telemetry is
  on again.
- **Shortcuts:** `#[file(tag = "action", tag_after = "keys")]` on the type, and past v0.2.0
  `#[file(rename = "shortcut", blocks, match_by = "keys")]` on the list: the first item is a `[[shortcut]]` block, and
  a shortcut whose action changes keeps its block.
- **Requests to the running app** (past v0.2.0): `ask_at`, `send` and `receive` become `beals_ipc::ask`, and the server's
  `answer` becomes `beals_ipc::answer`, with the same bytes on the pipe. The app keeps its accept loop.

## Past v0.1.14: five additions for a switch

Design and plan: [five additions an app needs to switch](2026-12-22-app-switch-additions.md).

**Stops compiling:**

| what | where | fix |
|---|---|---|
| a `MapOptions` literal with every field | `beals-config` | `all_keys: None`, or end it with `..MapOptions::default()` (not in a `const`) |
| a `Shape::List` literal, or a pattern without `..` | `beals-config` | `shipped: None` |
| a `match` on `ExeError` without a `_` arm | `beals-daemon` | an arm for `NotAtVariable { var, path }` |

`KeyRule` is as it was.

**Behaves differently, with nothing to change:**

- **A daemon variable that names a missing file** (`MYAPP_DAEMON_PATH`) is an error. It used to start the
  daemon next to the client, or one on `PATH`. Look for a stale value in service files and dev shells.
- **`install_panic_hook` no longer ends telemetry.** It writes what is pending and goes on, so a process that
  catches a panic keeps recording and needs its final `flush`, which reports `Flushed`. Each panic now waits for
  the exporters, up to the limit (only the first did): a loop that panics often is slowed by that.
- **A whole file that is a `Shape::Tagged` and has a `VERSION`** has `version` in each variant of its schema, and
  can be written as a new file (that was `PatchError::Mismatch`).

**New:** `until` in `stop_plan!`, `beals_telemetry::withhold_panic_messages`, `MapOptions::all_keys` and
`#[file(all_keys = path)]`, `Shape::List`'s `shipped`.

What PCPanel-rs can drop or use:

- `quiet_panics`: `withhold_panic_messages`. Inside `spawn_blocking`'s closure, as now.
- the hand-kept shared deadline of its shutdown: `until secs(2)` on HID, overlay and audio.
- `with_built_ins`: `shipped` in the `describe` of the curves' field kind. Its file type needs
  `ConfigFile::values_to_patch` for a built-in that a user lists unchanged.
- the model as a parameter of its reader: a marker for each model, as in `crates/beals-config/tests/file_key.rs`.
  When `rebase` gives a note with an empty path, the model was changed by hand: refuse the save.

tavo wasn't on the PC this was written on, so only what the task said about it is known: its `KeyRule` literals
still compile. If it builds a `MapOptions` or `Shape::List` by hand, the table applies; search it for
`exactly_one:` and `kind_key:`.

## Past v0.1.16: one API on every OS

These had a Windows-only name. They now have the same name on every OS, so an app needs no `cfg` for them.
Without a backend they return `Unsupported`, unless the table says otherwise.

**Stops compiling:**

| old | new |
|---|---|
| `beals_platform::windows::watch_flash(on)` | `beals_platform::watch_attention(on)`, same feature (`session`) |
| `beals_platform::EventKind::Flash` | `EventKind::Attention` |
| `beals_platform::windows::attach_parent_console()` | `beals_platform::attach_parent_console()`; does nothing off Windows |
| `beals_instance::user_sid()` | `beals_platform::user_id()`, or `Home::user_id` where there is a `Home` |

**Behaves differently:**

- **`Autostart::start`** fails with `NotFound` when there is no elevated entry (it was `Other`), and only then,
  so a hook needs no check of its own first. A plain entry (a `Run` value) counts as none.
- **An `Autostart` name must be a file name** (no `\`, `/` or `*`), so a task in a Task Scheduler folder can't be
  named.

**New calls:**

- `Autostart::register`, `unregister` and `is_registered` replace an app's own: PCPanel-rs's
  `autostart.rs` (`elevated: false`), and lghub-rs's and alt-tab's logon task (`elevated: true`). Keep the entry's
  name, and the first `register` replaces the old entry, of either kind. alt-tab's task is for every user, at
  High priority; this one is for the user who registers it (so not from an installer that runs as the system),
  at normal priority (`raise_process` sets its own). Its second task, which has no trigger, has no counterpart here.
- `beals_platform::process_stats()` (feature `processes`) can replace alt-tab's `process_sample` and
  `thread_count`. Numbers are `None` when they can't be read, and CPU times are `Duration`s.

`beals-telemetry` reads its process gauges from there: names, units and values are the same, and an app needs
to change nothing.

## Past v0.2.0: fixes from the first switch

Design: [fixes found by the first switch](../specs/2026-12-22-app-switch-fixes-design.md).

**Stops compiling:** only a struct literal that lists every field. Add the field, or end the literal with
`..X::new(..)`:

| struct | new field | as before |
|---|---|---|
| `beals_telemetry::Readable` | `level_adds` | `false` |
| `beals_config::Shape::List` (a pattern without `..` too) | `variants` | `None` |

Also a `match` on `beals_config::Layout` without a `_` arm: it has a new variant, `Blocks`.

**Behaves differently, with nothing to change:**

- **`<PREFIX>_TELEMETRY=off` leaves the spool alone when `Delivery::keep_unsent` is on.** It used to delete it. An app
  that wants a user's opt-out to delete what is unsent passes `delivery: None`, as before.
- **An empty `Options::data_dir` means no data folder.** Nothing is purged, spooled or sent, and `install_id` fails for
  it. It used to be the current folder.
- **`start` no longer reads the spool.** What it holds is counted, and old `.tmp` files are deleted, when the first
  batch is written, on an export thread. `spool.bytes` has no value before that.
- **Batches the server refused are deleted when a new one needs their space**, the oldest first. They could fill the
  spool, and then every new batch was turned away. `keep_rejected: None` now means "until the space is needed".
- **A panic's location says which crate it was in** (`PanicMessages::LocationOnly`): `foo-1.0/src/lib.rs` for a
  dependency, `foo/src/a.rs` for a crate in `crates/`. It was `src/lib.rs`. Look for alerts that match the text.
- **`start` no longer fails for an unusable log folder when it can send.** It goes on without the OTLP files, and says
  so on stderr. An app that called `start` again with `local_files: false` can drop that.
- **One invalid directive in the level's variable no longer throws away the rest.** The valid ones count, and the
  invalid ones are named once on stderr. Spaces around a directive are fine now.
- **The last `[[block]]` of a list can go where an empty list isn't the same as none** (an `Option<Vec<..>>`): the
  file gets `name = []`. That save used to fail with `PatchError::Mismatch`.
- **`beals_instance::acquire` says `AlreadyRunning` for a held lock whose file this user may only read**, as an elevated
  process can leave one. It used to be `LockError::Io` with `PermissionDenied`. Still don't start on any error.

**New:**

- `beals-ipc`: `ask(&endpoint, request, max_answer, timeout)`, `answer(stream, max_request, timeout, reply)` and
  `AskError`: one length-prefixed message each way, with one time limit for the client, no tokio and no extra thread.
- `beals-config`: `#[file(edit_variants)]` and `#[file(match_by = "key")]` on a list, `VariantMatch` and `Shape::List`'s
  `variants`: an item that becomes another variant is edited in its block, and keeps its comments.
- `beals-config`: `#[file(blocks)]` on a list and `Layout::Blocks`: a list that the file doesn't have yet is written as
  `[[name]]` blocks.
- `Readable::level_adds`: the variable's directives are added to `default_level`.
- `Telemetry::lost_files() -> Option<&io::Error>`: why there are no OTLP files.
- `beals-telemetry` metrics `spool.rejected` and `spool.auth_failures`: what the server refuses. `spool.refused` is
  still what this PC turned away because the spool was full.
- `spool.bytes` has the unit `By`. A backend that puts units in names (Prometheus) renames it.

### Platform follow-ups (2026-12-22)

Nothing stops compiling.

**Behaves differently:**

- **`Autostart` works on macOS and Linux** for a plain entry (`elevated: false`): a launchd agent, or a file in the
  XDG `autostart` folder. An elevated one is still `Unsupported` there. An app that took `Unsupported` for "not on
  Windows" now makes a real entry.
- **`stop_daemon` no longer calls a daemon that holds its lock "not running".** One that can't be reached (starting,
  on its way out, or stuck) is tried again until `StopOptions::timeout`, and then gives `StopError::Timeout`.
  The timeout is for reaching it and for its exit together.
- **`process_stats()` works on Linux**, so an app with `process_gauges` on records those metrics there too.

**New calls:** `beals_platform::sync_file` and `stderr_takes_colour`, which the library crates now use themselves.

## In v0.2.2 and v0.3.0: the CLI's TOML merge on beals-config

Nothing stops compiling. Most of it is about `Shape::Any`: values without a shape of their own. No app was built
against it.

**Behaves differently:**

| what | since |
|---|---|
| `patch`, `patch_from`, `Shape::Any`: a table or `[[…]]` list that becomes another kind of value is replaced (it was `PatchError::Layout`) | v0.2.2 |
| the same: a new or longer `{ }` stays on one line, however long | v0.2.2 |
| `patch_from`, `Shape::Any`: a new key that `new_text` has in a line is written in a line | v0.2.2 |
| `patch_from`, any shape: a comment a blank line above a copied key or table comes along, unless the file has it | v0.2.2 |
| `patch_from`, any shape: an added table is copied with its comments even if its sections are apart in `new_text` | v0.3.0 |
| a NaN `Value` equals itself, so a file with one no longer always counts as changed | v0.3.0 |

Only v0.2.2 had this: `patch_from` with `Shape::Any` took `new_text`'s text for a line that it couldn't edit (dotted
keys in a `{ }`, say). Since v0.3.0 that is `PatchError::Layout` again, and `patch_from_template` does it.

**New calls** (see the README of `beals-config`):

- `keep_endings` (v0.2.2): gives an edited text the original's line endings. It could replace alt-tab's own code in
  `../alt-tab/crates/alt-tab-core/src/config/document.rs`, where one CRLF makes the whole file CRLF.
- `patch_from_template` (v0.3.0): merges a template into any TOML file. The caller must read the result back.

## Past v0.3.0

**Stops compiling:** a `beals_telemetry::Options` literal that lists every field: `extra_targets: Vec::new()` is as
before.

**Stops compiling:** in `beals_platform`, `App`, `Window`, `Focused`, `Backends`, `EventKind`, `WindowEvent` and
`SessionEvent` are `#[non_exhaustive]`: a `match` on an event needs a `_` arm, a pattern for a struct needs `..`, and an
app can't build the structs itself. Of the apps only PCPanel-rs has such a `match`, two of them:
`crates/pcpanel-daemon/src/system_win.rs` (`SessionEvent`) and `crates/alt-tab-windows/src/list/thread.rs` (`WindowEvent`).

**New:** `beals_platform`'s `focused`, `watch_focus`, `app_windows` and `watch_windows` work on Wayland: on
compositors of the wlroots kind and on KDE Plasma 6 (its README says what differs).

**New:** `beals_platform::watch_session` works on Linux, from logind: lock (KDE), sleep, wake and shutdown, with holds.
Never `DisplayOn`. The `session` feature builds `zbus` there, and turns on `windows-list` on every OS.

**New:** `beals_platform::idle_time` works on Wayland, to the second. It counts from the first call, so call it once at the
start.

**New:** `beals_platform`'s `app_icon`, `exe_icon` and `default_icon` work on Linux, from `.desktop` files and the icon
theme. `window_icon` gives `None` there instead of an error. The `icons` feature builds `resvg` on Linux.

**New:** on KDE Plasma, `Window::on_current_desktop` is known, a switch of the virtual desktop comes as `Appeared`, and
`beals_platform::watch_attention` works. Other Wayland compositors tell of neither.

**New:** `beals_telemetry::Options::extra_targets`: more target prefixes that telemetry takes, such as `beals_` for
the shared crates' warnings.

**New call:** `beals_files::refuse_read_only(path)`, the check `RealFs` makes before it replaces or deletes a file,
for a program that checks several files before it writes the first.

## Past v0.3.5: projects that use the templates

Nothing to change in code. Install the new `beals`, run `beals update` with nothing uncommitted, and commit the result.

- **The `beals` pin in `mise.toml` follows the `beals` that runs.** `apply` and `update`, of any template, raise
  `"github:ndbeals/bealslib" = "x.y.z"` if it is older, also one edited by hand (alt-tab's 0.3.4). So the pin no
  longer needs moving by hand. A newer pin, or one that isn't a full version (`latest`), stays, and the rust template's
  update reports a conflict for it.
- **Right after a release, `mise install` can answer 404** until the binaries are up (about 15 minutes), or longer from
  mise's own cache: `MISE_USE_VERSIONS_HOST=0 mise install` asks GitHub. A `beals` built from `main` pins its own
  version too, which may have no release yet: update projects with a released one.
- **Variables that are hidden leave `.config/beals.lock`.** With `license = false` that is `holder`, git's user name.
  The next `beals update` removes it from the file, not from git's history. A value set by hand goes too (alt-tab's
  "the alt-tab authors"): with `license` turned on later, pass `--set holder=NAME` or get git's user name.

## Past v0.3.6: projects that use the templates

- **The `beals` pin in `mise.toml` is now a table with `minimum_release_age = "0s"`,** so mise offers a new release at
  once. `beals update` rewrites the old form. By hand, only
  `"github:ndbeals/bealslib" = { version = "x.y.z", … }` on one line is still raised.

## In v0.3.10: beals-config reads Pkl

**Stops compiling:** a `match` on `beals_config::SaveError` without `_`: `ReadOnly` is new, for a `.pkl` file.

**New:** with the feature `pkl`, `beals_config::read_pkl(path, &mode)` reads a config written in Pkl as the same type, with the
same keys and checks, and `load` does so for a path that ends in `.pkl`. Only people edit such a file.

## Past v0.3.10: beals-timer

**New:** the crate `beals-timer`, moved from tavo: async waits finer than Tokio's, with the same API as there. A
`Timer` ignores Tokio's paused clock; its README says what tests do instead.

tavo from v0.1.15, type-checked for Windows on 2026-12-22 without `tavo-gui` (it needs a resource compiler). Besides
the tags, and `crates/beals-timer` that goes:

- `tavo-ipc`: `start_via_task(TASK_NAME)` is `Autostart::new(TASK_NAME).start()`. Drop the unused re-exports of
  `user_sid` (`instance.rs`, `lib.rs`).
- `tavo-daemon`: `attach_parent_console` without `windows::`, and a `_` arm for `SessionEvent` in `desktop.rs`.

## Past v0.3.16: beals-config's files

None of the apps uses these yet.

**Stops compiling:** `beals_config::save` and `save_over` are gone. `OpenFile::open(fs, path, mode)` keeps what they were
given on each call, and has the only loop that reads, merges, writes and tries again:

- `save(&fs, &path, &base, &draft, seen, &mode, private)` is `file.save(&base, &draft)`, with `.private()` after `open` for a
  private file. `seen` goes: a save reads the file first.
- `save_over` was for a merge by other rules. That is `.rules(MergeRules { .. })` after `open`, and `file.save_value` for a draft that
  is a `Value`.
- `SaveError::ReadOnly` (a `.pkl` file) now says why, `SaveError::Unmergeable` has the diagnostics, and
  `SaveError::Invalid` is new.
- The mode is a `Mode<'static>`, so an `on_problem` can't borrow from a function.
- `Mode::Lenient`'s `on_problem` has to be `Sync`, also for `read_with` and `load`: no `Cell` or `RefCell` in it, but a `Mutex`. So
  an `OpenFile` can go to another thread, such as with `spawn_blocking`.

**A missing folder** is an error of a save, as before. With `.make_folder()` after `open` a save makes it, with those above it:
not for a folder that the user chose. As root for a user, give `RealFs` the owner, or they are root's. `FileStore` sets it.

**Differs:** `base` has to be what the file held. Before, a `draft` was written whole if the file still had the bytes `seen`, whatever
`base` was. Now only what differs between the two is. So a value that was migrated after reading goes in `draft`, with the
value as it was read as `base`: then it also stays beside a hand edit. tavo and PCPanel-rs don't migrate values today.

`load` stays, for a program that only reads. `beals_gui::settings::OpenError` is now `beals_config::OpenError`, with the same
name and variants.

## In v0.4.0: the widgets and settings pages

No app uses these two crates yet, so nothing breaks today. For the moves in
[beals-gui-migration](2026-12-22-beals-gui-migration.md) and the `beals-widgets-migration` plans:

**New:** *pending input*, what a user typed or picked that the app doesn't have yet (`GLOSSARY.md`).

- `beals_widgets::PendingInput`, passed to `RuleEditor` and `ColourPicker` with `.pending(&pending)`: `on_change` tells of it,
  `finish` gives it to the widget's handlers, `give_up` forgets it. An app that saves while a user types needs it.
- `RuleEditor::on_edit_at_close`, for what was typed when the window closed: the usual handler needs a window.
- `SettingField::text_input`, `text_area`, `pending` and `pending_widget`: an app's own control on a settings page takes part in
  saving and in a reset. Each takes a name for its part first.

**Differs, widgets:**

- `ColourPicker` takes a short code such as `#0f0` when its field is left or the panel closes, not only at Enter.
- Another window coming to the front no longer finishes what is half typed in `ColourPicker` and `RuleEditor`.
- `RuleEditor` with a `PendingInput` also gives its waiting text when it isn't drawn any more. Before an app cancels, or removes the
  rule, it calls `give_up`.
- `RuleEditor` leaves the focus where it is after an edit by keyboard, so Tab goes on from there.
- The checkboxes in a `Picker` for several are no Tab stops.

**Differs, settings pages:**

- `Form::is_dirty` counts pending input, so an app that asks before it closes asks more often.
- A refused map key holds up a save, as a refused number does. Before, `Form::save_and_wait` said that all was saved without it.
- Adding, moving, renaming or removing an item keeps what was refused in the others.

## In v0.4.0: projects that use the templates

Run `beals update` with nothing uncommitted, and commit the result. Then run `mise run hooks` once per clone.

- **The `pre-push` hook refuses a `main` into which `git pull` merged,** and `mise run hooks` now makes pulls rebase. Merging a branch
  into `main` is still fine.
- **A release stops if `origin`'s `main` has commits that yours lacks,** before anything is changed, and `main` and the tag are pushed
  together or not at all.
- **A file that moved from one template to another is updated again.** If it moved to an earlier one, `beals update` used to skip it for
  good; the next update puts that right, so it may change files that had stood still. A file that you deleted stays deleted, but not if
  the template that gives it up is updated alone, before the one that takes it over.
- **`beals update --set`** can set one name in two templates that give it different types.

## Past v0.4.0: small fixes from the apps

Nothing here needs a change in an app to build. What an app can drop or turn on:

- **`beals-config`: a broken map entry no longer blocks a good one.** A value saved under the key of an entry that the reader dropped
  replaces it, and keeps the comments above it; those inside it go. A key that the map doesn't allow stays in the file, and its
  neighbours can be edited. PCPanel-rs: rewrite the `*-broken-*` goldens.
- **`beals-daemon`: `connect_or_start` starts the daemon again** while another one that can't be reached holds the lock, until
  `StartOptions::timeout`. So a hook can be called more than once. A daemon started through a task (`Started::Elsewhere`) gets no
  second try. An app whose daemon takes longer than 5 s to stop sets a longer timeout. tavo's `start.lock` does another job (one start at a
  time) and can stay.
- **`beals-ipc`: a request over 1 MiB fails by itself** with code -32007 and a message that says so, and the connection stays. With
  members, the limit is 4 KiB less.
- **`beals-files`: `RealFs::refusing_links(is_elevated())`** for a program that runs as administrator in the user's folders, and
  `links::check_folder` before something else writes there, such as a log. Off unless an app asks for it. tavo can drop `links.rs`; its
  check at a save is part of `RealFs` then. alt-tab has none today.
- **`beals-instance`: `Home::instance_dir` is public,** the folder of an instance without making it.

Projects that use the templates, after `beals update`:

- **`rust` with `gui`:** the list of GPUI crates is for gpui-kit 1.1. On an older one, keep your list.
- **`rust-ci`: CI fails if `Cargo.lock` is out of date or missing, or if `cargo fmt` would change something.** Run both once before.
- **`rust-ci`: the new list `tools`** names the tools in `mise.toml` that the tests and clippy need. CI then installs only these and its
  own: `beals update --set tools=cmake,buf`. Without it, all are installed, as before.

## Past v0.4.0: new parts from the apps

Nothing here changes an app by itself. Each item says what an app can delete for it. Order: `StateFile` and the build script first (small),
then the store (tavo before PCPanel-rs, whose store has more of its own).

- **`beals-files`: `StateFile`,** a file that only the program writes. `serde-file` now also brings `tracing`.
  - tavo: `State` keeps its getters around a `StateFile<Data>`. `set_flash_writes` is `update`, then `flush`. The last flush goes on a
    blocking thread.
  - alt-tab: `Writer` and `start_writer` go, `edit` is `update`. Its lock between processes stays its own.
  - PCPanel-rs: `update`, and `update_within` of 2 s for positions. The type needs serde's derives and keeps its `version` key.
- **`beals-store`: the config store of a daemon.** Design: `docs/superpowers/specs/2026-12-24-config-store-design.md`.
  - tavo: `core.rs`, `transaction.rs`, `edit.rs` and most of `mod.rs` go; a wrapper of about 170 lines stays. `by` is `Edit::target`,
    and `last_mode` counts until `FileStatus::is_loaded`.
  - PCPanel-rs: its `Core` implements `beals_store::Core`, and a new panel's file is made with `create`. Its users would notice: a `model`
    changed by hand can be undone; a Discord login edited by hand is an undo step; after a hand edit during a drag, undo takes back the drag
    first; a server deleted by hand while a window changes its token stays deleted, and its token is left over; a power cut during a save
    can leave a server without its token.
  - Both: a hand edit just before a restore is a step of its own, a refused link reads as "couldn't save", and an edit that would make a
    file over 1 MiB is refused.
- **`beals-config`, feature `testing`: `check_round_trip`** with `RandomFiles`, made from the `Shape`. tavo and PCPanel-rs delete their
  own `Make`.
- **`beals-build`: version info, icon and manifest.** Replaces `embed-resource`, the `.rc` files and `version()`. Trays add
  `.per_monitor_dpi()` and delete `app.manifest`. tavo-daemon keeps its own `rerun-if-changed` lines. The product's name is also the company's.
- **`beals-ipc`: `claim_window`,** one window per instance. It passes the right to the foreground on, and waits for a first one that is starting or closing.
  - tavo: `process.rs` is a call of it with a channel, its `raise_on_show` and the log line. It still skips the claim when elevated. A new tavo-gui
    beside an open old one gives up after 2 s.
  - alt-tab: Settings calls it before GPUI starts; `bring_forward` and the search by title go. `AllowSetForegroundWindow` in `open` stays.
  - PCPanel-rs: the GUI claims at its start, and `LastGui` can go.
- **`beals-ipc`: `rpc::send_events`,** the shared codes in `rpc::codes`, and `RpcDaemon::with_info` and `connect_hint`. Each daemon puts its receivers in a
  struct with `EventSource`, and its two loops go. PCPanel-rs sends its `stopping` event on `EventsEnded::ShuttingDown`. `RpcDaemon` can replace `Tavod`
  and `Pcpaneld`; parts of the "access denied" and "busy" texts are then bealslib's. **Changed:** `RpcDaemonError::Connect(e)` is `Connect { error, hint }`.
- **`beals-ipc`: `link::Link`,** a window's connection that comes back. Design: `docs/superpowers/specs/2026-12-24-beals-ipc-link-design.md`. **Never await a
  call in the loop that calls `updates.next()`:** its answer would not come. Trays keep `Supervisor` and take `link::Events`.
  - PCPanel-rs first: `order.rs`, `run`, `serve` and the pending map go, `CHANGE_LIMIT` is 5 s, and quitting awaits `close()`. An event that can't be read no
    longer ends the connection.
  - tavo: a rewrite of about 400 lines. `Mirror` moves to the window's side, and a change's closure reads the state again before it answers. An
    incompatible daemon is looked at again every second, quietly.
- **`beals-platform`: `activate`, `close_window`** (feature `focus`, which now turns on `input`), **`monitors`** (a feature of its own), **`send_input`** (feature `input`) and **`start_unelevated`**.
  - alt-tab: `activate` with `tap_alt: false`, and its own mask key stays, since input sent from here has no mark for its hook. The poll count and the
    "restored" flag are lost to its metrics. Settings start with `start_unelevated`, then `AllowSetForegroundWindow(pid)` as today (not tried together).
  - PCPanel-rs: `focus_app` is `activate` with `restore` and `tap_alt`. The overlay takes `monitor_under_mouse()`, with `hmonitor` as GPUI's `DisplayId`,
    and strips `\\.\` from the name. Turning displays off stays in the app.
  - tavo: `start_unelevated` in place of `explorer.exe <exe>`, again on `NotConnected`. Arguments work, so other instances can have a tray.
  - tavo and PCPanel-rs: their input types map to `Input`, and their unsafe code goes. Key names, the order of releases and threads stay.
- **`beals-gui`, feature `testing`: `TestWindow`** for tests, and **`Picture`**, a view as a PNG without a desktop. The apps' own open, click and press helpers go
  (`TestWindow::from(handle)` for a window that the app opened). tavo's `Screen` table can feed `Picture`, in place of the capture part of `scripts/gui-screens.ps1`.
- **`beals-gui`: `theme::start`** with a `Palette`, a `Choice` and the global `Status`; `select`, `preview`, `follow`, `watch`, `themes`. Messages stay in the app.
  - tavo: `readable_muted` goes in `adjust`; `start` with its Tokyo Night, `KIT_THEMES` and `Choice::only(name)`, then `watch`.
  - PCPanel-rs: its two names in a file of its own without `colors`, `follow`, `preview`, and toasts from `Status`, compared with the last one.
  - alt-tab: a `Palette` without fields, whose `apply` sets radius and fonts. Its own themes are `tokyonight.json` and `vscode.json`.
- **Feature `themes`: `KIT_THEMES`.** tavo and alt-tab drop their copies and ship `KIT_THEMES_LICENSE` (Apache-2.0). Four of alt-tab's get newer selection colours.
- **Feature `icons`: `IconCache`.** alt-tab: `retire` replaces `take_evicted` and `is_cached`. PCPanel-rs: it replaces the `Icons` map, with `insert(key, None)` for a failure.
- **`beals-widgets`: `KeyRecorder`.** Escape with a modifier is recorded (PCPanel-rs cancels). PCPanel-rs: `.keys([key]).hint("SET")`, and its modifier toggles and list of keys stay.
  alt-tab: `.accepts(|k| chord_from(k).is_some())`, with a button's look in `RecorderLook::field`.
- **Lists in settings pages can be dragged.** Nothing to do.

Projects that use the templates:

- **`beals apply release`** needs the `test.yml` of `rust-ci`. tavo first deletes `release.yml`, `package.yml`, `cliff.toml` and
  `prepare-release`; it loses `--prerelease`, `CHANGELOG.md` and the version in the zip's name. With `msi`, the installer and a zip are
  published.
- **`beals apply telemetry`** replaces `diagnostics.sql` and the importers. A report of the app's own goes to
  `scripts/telemetry-report.sql`. PCPanel-rs: `instance` is `resource['pcpanel.instance']`, `--day X` is `-- X`, `--dir` is
  `TELEMETRY_DIR`, and an import takes all instances. alt-tab: `mode` is `resource['alt_tab.mode']`, and `-Run X` is `-- X`.
- **`rust` with `gui`: `mise run icon`** makes the app's icon files.

## Past v0.4.1

- **`beals-ipc`: the server answers a line over 1 MiB** with error -32007 and a null id, and keeps the connection. It used to
  close it. Only programs with a client of their own notice: ours refuses to send such a line.

## Past v0.4.2: fixes from the second architecture review

What was wrong and why: [2026-12-24-architecture-review-2.md](2026-12-24-architecture-review-2.md).

**`beals-daemon`**

- **Stops compiling:** a `match` that lists every `CompatError` or `Down` of this crate. Both have a new `NotAnswering`: the daemon takes
  connections and says nothing. `ensure_compatible` never gives it; the new `compatible_within` does, after its limit.
- **`force_stop` and `stop_daemon` are about the daemon that was there.** `Stopped` can mean that a new one has the lock already. Code that
  needs the lock or the daemon's file free, such as an update, calls `wait_stopped` next, which waits until nothing holds the lock, as before.
- **`stop_daemon` limits the shutdown request to `StopOptions::timeout`,** so a stop takes at most twice that, plus the tray's wait. A request
  that fails gives its error only if the daemon is still there at the end of the timeout, so a refusal is reported later than before.
- **`Supervisor` waits 5 s or 20 s before it tries a failed start again,** and gives up after 25 to 40 s with the default timeout.
- **`Supervisor::ended` takes a daemon that is still or already there,** and gives one that is dying 10 s. If it is silent to the end, that is
  `Down::NotAnswering`; if it goes later, `wait` says `Down::GaveUp`.
- **`Supervisor::restart` kills a daemon that answers neither a look, nor the shutdown request within 10 s, nor a second look,** even if it is
  saving without having said so. One that said yes to the request is never killed.
- **A `Supervisor` step that is dropped and called again goes on with the same start or pause.** The wait for a daemon's answer, and `wait`'s
  5 s until the next look, begin anew, so don't drop a step every second or so. After a dropped `restart`, call `start`.
- **`Autostart::register` refuses a program whose path has a control character.**

**`beals-ipc`** (no signature changed; the feature `tokio` now turns on `tokio/time`)

- **`link`: `Down::Lost` also comes when a ping gets no answer after a change was given up** (`CHANGE_LIMIT`). The next attempt follows after a
  second and says whether the daemon hangs.
- **`link`: a window is told `NotRunning` after a failed attempt.** Only the reason of a failed start stays.
- **`link`: a renewed subscription has a limit of 5 s,** then the window is told `NotAnswering`. If the daemon refuses it, the window is told
  `Failed` with the reason, not `Lost`.
- **`Events::next` gives `None` when no new subscription comes within 5 s,** and `Events::new` fails with `RequestTimeout` after 5 s. Connect
  again then.
- **When a client leaves, its calls go on for 250 ms, then they are aborted,** also when every slot was taken. Calls that hadn't begun by then are
  dropped. A client that closes only its sending side gets the answers that are ready within that time.
- **`Peer::closed` and `Hooks::connections` come when the connection is over.** The last answers may still be on their way, for 30 s at most.
- **A method that panics is answered with -32603,** and `Hooks::finished` sees `Outcome::Error(-32603)`. This doesn't cover a subscription that
  panics before `accept`.
- **`RpcDaemon::shutdown` succeeds however the connection ends before the answer,** also by a reset or a broken pipe. `stop_daemon` still waits
  for the lock.
- **On Linux, `connect` gives `Busy` after its timeout when the listener's queue is full,** where it waited on before. `connect_async` gives
  `Busy` instead of an `Io` error, and needs a runtime with time enabled.
- **A request with members may use the whole 1 MiB.** A notification keeps 4 KiB free for them.

**`beals-telemetry`** (no signature changed)

- **Old readable logs of `Files::Daily` go by the date in their name.** The first start can delete many: all those older than `keep_days`. With
  `Some(0)`, today's file now survives a restart. Files that only start with the same prefix are never deleted.
- **`flush` can take its whole limit** with `Readable::off_thread`: it waits for the log's queued lines, where it used to give up after about a
  second and say `Flushed`. The last metrics are written meanwhile. `TimedOut` means that something wasn't written in time. Check that the
  limit fits the stop plan.
- **A readable log file that can't be opened** is reported as `LogError::Dir`, no longer `LogError::File`.
- **White space around `Delivery::endpoint` and `token` is ignored,** such as the line break at the end of a CI secret. If no request can be made
  with them even so, the process that sends warns once when it starts, and the batches wait in the spool, as before.
- **An empty data folder:** `notice_pending` is false, and `mark_notice_seen` fails with `InvalidInput`. Both used the current folder before.
- **A few batches that the server keeps failing** no longer slow down the others.
- **A `target_prefix` that matches `beals_telemetry`** no longer takes this crate's own lines.

**`beals-widgets`** (no signature changed)

- **Tab closes an open select, menu or colour picker,** and `on_open_change` hears `false`. An app's own `Popover` stays open.
- **A select or colour picker that is disabled while open closes** and gives the focus back.
- **A held Enter or Space does one thing.** After it chose a row, confirmed a dialog or moved the focus, its repeats press nothing, also when the
  focus comes back. Look for code that counted on the repeats. A held Enter in a text field of a dialog without a confirm gives one `PressEnter`.
- **An interceptor of all keys (`cx.intercept_keystrokes`) can see one press of Enter or Space twice:** the first one in a window, and one that comes
  while an earlier press may still be held. Bindings get it once, and so does an interceptor that stops the key (`cx.stop_propagation`), as
  PCPanel-rs's two do.
- **A press on a switch's label gives the switch the focus,** if the style lets a press do so. `FocusRing::always` does that for buttons, switches,
  checkboxes and tags too, as its doc says.
- **Disabled controls inside `Dimmed` fade once,** so some look stronger than before.
- **A `Picker` lights one row,** the one that Enter takes: the last that the pointer or the keys lit. The first match of a search is lit, so "down"
  goes to the second.

## Past v0.4.3: projects that use the templates

The git hooks' loader, pin and task moved to a template of their own, `hk`
([design](../specs/2026-12-28-template-needs-and-hk-design.md)).

- **`beals update` asks whether to add `hk`.** Without a terminal it stops: pass `--yes`. `--template` doesn't work for this one.
- **Rename the project's own tasks called `hooks:…` first,** if they aren't about git hooks: `mise run hooks` now runs every one.
  cad-toolkit and solidcraft-scad have `hooks:install` and `hooks:check` for Claude hooks. Left as they are, `hooks:install` is
  a conflict, and with the project's own kept, hk is never installed.
- **An unedited `tasks.hooks` is replaced as a whole,** an edited one is a conflict. What the project deleted stays deleted
  (cad-toolkit uses prek), but `ai-coding` still adds `hooks:pull-rebase`: delete it once, and it stays away.
- **Run `mise run hooks` again in each clone** that has not run it since hk came (v0.3.6), and after the first hook file for a
  git hook that had none.
- **`.config/hk/` can have files for all nine git hooks that hk runs.** Others are an error, and so are two files with the same
  step, unless `prefix_clashes` in `hk.pkl` is true.

## Past v0.4.4: Pkl files

pklr goes from 7.1 to 9.0, which is closer to Apple's Pkl. The templates of this repo evaluate to the same, but look through a
`template.pkl` or a config of your own:

- **A name the file only inherits needs `module.` inside an object:** `module.tomlKey(name)`. Without it, most places give an
  error, but in `tools { default { name -> … } }` the line can be dropped without one, and the schema's value stays.
- **`default` no longer reaches `["uv"] = new Tool { … }`,** also without an error. Write `["uv"] { … }`.
- **A property that holds a function is called with `.apply()`:** `f.apply(1)`. Or make it a `local function`.

The rest is in [pklr's release notes](https://github.com/jdx/pklr/releases), 8.0.0 to 9.0.1.

## tavo

Read against its `main` at `713ebaf`. Telemetry, the CLI, Unix-only code and `Cargo.lock` were not looked
at.

Stops compiling, both in `crates/tavo-ipc/src/lifecycle.rs`:

1. `impl Daemon for Tavod` (about line 75): replace `async fn protocol` with

   ```rust,ignore
   type Info = DaemonInfo;
   async fn info(&self, client: &Client) -> Result<DaemonInfo, LinkError> {
       Ok(client.daemon_info().await?)
   }
   fn protocol_of(info: &DaemonInfo) -> &str {
       &info.protocol_version
   }
   ```

2. `StartOptions::new` (line 109): drop `, lock::DAEMON`.

One test fails: `crates/tavo-config/tests/patching.rs:251-255` expects a final newline to be added. Delete
the `if !expected.ends_with('\n')` block and its comment. The daemon's own saves still add one.

Can go or be used afterwards:

- its own `ensure_compatible` (line 122 of `lifecycle.rs`): `beals_daemon::ensure_compatible` does the same
- `name_the_product` (`files/mod.rs:19-28`): `const PROGRAM` on both files
- the fixed 2.5 s of the `rest` stage (`tavo-daemon/src/main.rs:332`): `rest_of_limit`
- its own `stopped` token: `request_holding` and `finished`
- the four hand-kept lists of `ErrorCode` (`tavo-ipc/src/types.rs`): `beals_ipc::error_codes!` makes the enum,
  `ALL`, `code`, `name` and `description` from one line per code, and `DOCS` for the OpenRPC document. Needs the
  tag that has the macro. Move `ErrorCode` into the macro and drop its own `#[derive(...)]` line (the macro derives
  `Debug, Clone, Copy, PartialEq, Eq, Hash`); keep `error(message)` in an `impl` of its own. In `schema.rs`,
  `with_api` passes `errors: ErrorCode::DOCS` instead of building a `Vec<ErrorDoc>`. `ALL` is a slice now, not
  `[ErrorCode; 9]`; every use iterates, so none changes.
- `State::load` and `save` (`tavo-daemon/src/state.rs`, about 40 lines): `beals_files::serde_file::load` and
  `save` do the same. Add the `serde-file` feature to its `beals-files` line (`tavo-daemon/Cargo.toml:25`) and drop
  its own `toml_edit` with the `serde` feature (line 33; `state.rs` is its only user there). `load::<Data>(&fs, &path)`
  returns the value and a `problem` to log (`%problem`); `save(&fs, path, data, HEADER)` keeps tavo's header. The
  five tests of `state.rs` should pass as they are. One change in behaviour: a `state.toml` that isn't UTF-8 is now
  moved to `state.toml.bad` as invalid; today it is logged as unreadable and left in place. Needs the tag that has
  `serde_file`.
- `string_type!` for `ProfileId`, and `Watch::is_running`

Seen in tavo on the way, the same with v0.1.9:

- A save by the daemon turns a config file with CRLF into LF, because it patches the normalised text
  (`config/transaction.rs:179`).
- The list of running apps leaves out windows on another virtual desktop: `rpc.rs:356` calls
  `app_windows` on a thread without COM.
