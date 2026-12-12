# lghub-rs extraction report

Root for all paths: `..\lghub-rs\`. In sections B, `ipc/`, `daemon/`, `gui/`, `tray/`, `config/` and `core/` mean `..\lghub-rs\crates\lghub-<name>\src\`. LOC is non-test code and approximate.

## 0. Read this first

- **Much of this code is ported, so diff the three repos before choosing a canonical copy.**
  - `34cc962`: `lghub-ipc` was copied from `pcpanel-ipc`.
  - `926fa09`: the config store was ported from `pcpaneld`.
  - `12e8010`: `lghub-config` was ported from `pcpanel-config`.
  - `tray/logging.rs` says it was copied from the daemon's logging.
  - `daemon/priority_win.rs` says it is the same set-up as alt-tab's switcher.
  - gpui-kit is used "as in PCPanel-rs".
  - The lghub copy may have moved past the origin (for example `767055d`, `1470bed`).
- **Maturity is mostly untestable from this repo alone.** It has 193 commits, all from 2026-12-02 to 2026-12-07. Low fix counts on ported files say nothing, because their history is at the origin. There are 884 test attributes and 7 `#[ignore]`. I did not run any.
- **It is Windows-only, not cross-platform.**
  - `ipc/lifecycle.rs:8` imports the `cfg(windows)` `autostart` module unconditionally.
  - `lifecycle.rs:163` uses `std::os::windows` with no cfg.
  - `transport/client.rs` `connect_within` calls `open_stream`, which exists only under `cfg(windows)`.
  - The tray's non-Windows `main` just exits with an error.
  - The only real non-Windows paths are the `platform` module in `config/fs.rs` and `FixedFocus`.
- The graphify graph is at `a3b9b1c5`, slightly behind HEAD `bed327d`.

## A. Meta patterns

### Present

| Pattern | Detail | Score |
|---|---|---|
| Workspace | `members=["crates/*"]`, resolver 3, `[workspace.package]`, every dependency in `[workspace.dependencies]`, `[lints] workspace = true` per crate | 4 |
| Toolchain | `rust-toolchain.toml`: 1.100.1, profile default. `rust-version = "1.100"`, edition 2024 | 4 |
| Lints | `rust.unsafe_code="deny"`, `clippy.all={level="warn",priority=-1}`. Modules opt in with `#![allow(unsafe_code)]` plus `// SAFETY:` per block | 5 |
| Dev profile | `debug="line-tables-only"`; dependencies `opt-level=2, debug=false`; GPUI hot crates at `opt-level=3` | 5 |
| sccache | `.cargo/config.toml` sets `rustc-wrapper`; `mise.toml` pins the tool and sets the env. One `target/` per worktree, shared compiler cache | 4 |
| mise | Pins every tool; `min_version = "2026.11.12"`; `idiomatic_version_file_enable_tools=["rust"]` so a global rust entry cannot override the toolchain file; task bodies are plain cargo | 5 |
| mise tasks | `build check test fmt lint schema run:{daemon,cli,tray,gui,gui:fake} gui:screens`. Tools: nextest 0.9.152, cmake 4.5.1, sccache 0.20.0, uv 0.9.25, graphifyy 0.9.125 | 4 |
| nextest | `.config/nextest.toml` uses a `max-threads=1` test group to serialise hardware tests | 4 |
| Generated files | A test compares committed output with fresh output; an env var rewrites it. No xtask or build.rs codegen (see pattern 18a) | 5 |
| Resources | `build.rs` + `embed-resource` (gui, tray); PerMonitorV2 manifest in `crates\lghub-tray\windows\`. The GUI ships no manifest because gpui links one | 4 |
| Agent config | `CLAUDE.md` (crate/dependency table, task table, safety rules, "agents ask first"), `.claude\CLAUDE.md` (graphify rules), `.claude\settings.json` (graphify hook-guards, `MCP_TOOL_TIMEOUT`), skills with `skills-lock.json` | 4 |
| Design workflow | `.stitch\` (DESIGN.md, prompts per round, approved PNGs, a `stitch-project` skill with privacy rules) | 2 |
| Spec and plan docs | `docs\superpowers\{specs,plans}`; a `shortcut:` comment convention tracked in `docs\shortcut-debt.md` | 3 |

### Absent

CI, packaging, release profile, linker config, `clippy.toml`, `rustfmt.toml`, `.gitattributes`, `.editorconfig`, `deny.toml`, hakari, xtask, code hot-reload or watch task, changelog tooling, README, LICENSE file, installed git hooks.

### Template bugs to avoid in bealslib

1. **sccache mismatch:** `mise.toml` sets `SCCACHE_CLIENT_SIDE="1"` and `.cargo\config.toml` sets `"0"`, although both comments say to keep them in sync.
2. **Copy-paste leftovers:** `.gitignore` still has alt-tab entries (`/exploration/`, "Windows Alt Tab replacement internals.md").
3. **Ignore rules:** `/.claude/` is ignored while files under it are tracked. `/graphify-out/` is ignored while `.claude\CLAUDE.md` speaks of a committed `graph.json`.
4. **Missing tasks:** a `mise.toml` comment mentions `graph:*` tasks, but none exist.
5. **Hooks and PATH:** the hooks call bare `graphify`, which was not on PATH in my Git Bash, so they likely fail outside a mise-activated shell.
6. **Version drift:** 0.9.125 is pinned, and 0.9.127 is also installed.
7. **License:** `license="GPL-3.0-only"` with no LICENSE file.
8. **Feature unification:** `serde_json/preserve_order` must be set on the crate that generates schemas, or `-p` and workspace builds produce different files.

## B. Code patterns

Format: **name** [origin] (score). "Crate?" means whether an existing crates.io crate makes writing our own not worth it.

### 1. TOML editing that preserves order and comments: PRESENT

**1a. Minimal-diff patcher** [PCPanel port] (5)
- **Does:** changes only what differs between the old and new value, moving comments with their entries and keeping unknown keys. It refuses (`Layout{line}`) if `toml_edit` cannot round-trip, and reads the result back to confirm it.
- **Files:** `config/patch/mod.rs:25-54`, `trivia.rs`, `layout.rs`, `list.rs:18`; `files/mod.rs:44-130`. About 2300 LOC.
- **Coupling:** MEDIUM. `patch`, `trivia`, `list`, `Value` and `Node` are generic. `shape.rs:12-15` imports `is_valid_id`, `button_key`, `is_macro_name` and `stage_number`. `KeyKind::{Stage,Button}` and `StrKind::Color` are app-specific and need to become trait or closure validators.
- **Deps:** toml_edit 0.25.21.
- **Crate?** No. toml_edit alone leaves comment placement and diffing to you.
- **Maturity:** proptest round-trip (`crates\lghub-config\tests\roundtrip.rs`), `patching.rs`, unit tests in `trivia.rs`. Fix history is at PCPanel.

**1b. Typed file schema with diagnostics** [port] (5)
- **Does:** `file_struct!`/`file_enum!` and `FileType` give reading, writing and shape from one declaration. Errors carry line, column and key path, never the file's values (they may be secrets). `leniently()` downgrades one bad entry to a warning. Unknown keys get closest-name hints.
- **Files:** `config/file_type.rs:20-138` (~930), `shape.rs` (265), `node.rs` (278), `diagnostic.rs` (90).
- **Coupling:** MEDIUM (same KeyKind/StrKind, plus "newer version of lghub" strings).
- **Deps:** toml_edit, strsim 0.11, schemars 1.2.
- **Crate?** No. serde-based crates do not give spans and multiple errors like this.

**1c. Three-way merge** [port] (4)
- **Does:** `rebase(base, draft, current)` applies GUI changes over hand edits, matching list items by id. It returns `None` rather than silently repairing.
- **Files:** `config/merge.rs:41-469` (~290). 5 tests.
- **Coupling:** LOW beyond the `PlainFile` impls. **Crate?** No.

**1d. Upstream-behaviour pin test** (3)
- `crates\lghub-config\tests\toml_edit_behaviour.rs` asserts that unchanged text round-trips and CRLF becomes LF. About 37 lines, LOW coupling. Worth putting in the template.

### 2. Settings load, save, defaults, validation: PRESENT. Migration: ABSENT

**2a. Versioned config files** [port] (4)
- **Does:** `version` is required, checked before anything else, and a newer file is rejected. Field kinds cover defaulted, required, optional and flatten.
- **Files:** `config/files/mod.rs:143-194`. About 60 LOC. LOW coupling.
- There is no migration code. `backup.rs` only reserves "kept" backup names for migrations.
- **Crate?** `confy` 2.0.0 and `figment` 0.10.19 do not preserve comments.

**2b. Multi-file transaction** [port] (4)
- **Does:** checks and patches all new text first, writes files in a referential-safety order, each conditional on the old bytes, and rolls back on failure.
- **Files:** `daemon/config/transaction.rs` (420).
- **Coupling:** MEDIUM/HIGH (`FileKey`, profiles and settings). Needs a generic key and ordering.
- **Tests:** via `core.rs` and `lghub_tests.rs`. **Crate?** No.

### 3. Snapshots, hot reload, change notification, watching: PRESENT

**3a. ConfigStore actor** [port] (5)
- **Does:** one task owns a synchronous `Core` and runs boxed closure jobs on the blocking pool. It publishes `watch::Receiver<Arc<Config>>`, status and undo state only when changed. A panic yields `StoreError::Stopped`, and the payload is never logged.
- **Files:** `daemon/config/mod.rs:61-500` (~440).
- **Coupling:** MEDIUM. Needs `Core<C: Config>` and a paths type.
- **Deps:** tokio 1.54. **Crate?** No.
- The matching core (`core.rs` ~1300, `edit.rs` ~920) is HIGH coupling. Extract its shape, not its code.

**3b. Robust file watching** [port] (5)
- **Does:** treats events only as hints and compares contents. 300 ms quiet with a 2 s cap, a rescan every 30 s, watcher reset at most once per 10 s, non-recursive watches (never into `.git`), and follows symlink targets.
- **Files:** `daemon/config/watch.rs:35-447` (~450). 3 tests.
- **Coupling:** LOW/MEDIUM: parameterise `Places` (the file and folder names) and the timings.
- **Deps:** notify 9.0.0.
- **Crate?** `notify-debouncer-full` 0.8.0 covers debounce only.

### 4. Atomic writes and config/data paths: PRESENT

**4a. Compare-and-swap atomic replace** [port] (5)
- **Does:** `Fs::replace(path, expected, new, private)` writes a temp file, fsyncs, then renames only if the content is still `expected`. New files never clobber, private files get a user+SYSTEM ACL at creation, symlinks are preserved, read-only files are refused, and stale temp files are recognisable.
- **Files:** `daemon/config/fs.rs:25-354`, `config/win32.rs` (~210).
- **Coupling:** LOW. Parameterise the `.lghub-tmp` suffix and `user_sid`.
- **Deps:** windows 0.62.
- **Crate?** No. `atomic-write-file` 0.3.1 and `atomicwrites` 0.4.4 lack compare-and-swap and private ACLs.
- **Gotchas:** a small check-to-rename race remains (documented). The non-Windows no-clobber rename is hard_link plus remove, which needs hard-link support.
- **Tests:** 8, plus the fault-injecting `TestFs` (`config/test_fs.rs`, ~155).

**4b. Rolling and kept backups** [port] (4)
- **Does:** timestamped, at most one per 10 minutes per file, keeps 10, skips duplicates; "kept" copies are never pruned. Time is passed in.
- **Files:** `daemon/config/backup.rs` (~440). 9 tests.
- **Coupling:** LOW/MEDIUM (uses `ProfileId`). **Deps:** jiff 1. **Crate?** No.

**4c. Instance-scoped paths** [PCPanel ipc port] (5)
- **Does:** validated `Instance` name, per-instance data directory, and a config-dir priority of flag, env, default. A dev instance cannot reach the real config even through symlinks or `..`.
- **Files:** `ipc/instance.rs:13-316` (~310).
- **Coupling:** LOW/MEDIUM. Needs an `AppSpec { name, env_prefix }` and a user-defined file list in `Paths`.
- **Deps:** directories 6. **Crate?** `directories` covers only the base paths.

### 5. IPC: PRESENT

**5a. JSON-RPC over a per-user named pipe** [port] (5)
- **Does:** newline framing with a 1 MiB cap, jsonrpsee custom transport, a hand-rolled server loop with batches, subscriptions and graceful shutdown, and typed connect errors (NotRunning, AccessDenied, Busy).
- **Files:** `ipc/transport/{framing,client,listener,server}.rs` (~450).
- **Coupling:** LOW. Needs the app-name prefix; the daemon-specific error strings must be parameters.
- **Deps:** interprocess 2.4.9 (lock 2.4.11), jsonrpsee 0.26 (lock 0.26.2), tokio-util 0.7.20, widestring 1.2.
- **Crate?** No. These are the glue between the two libraries.
- **Gotchas:**
  - Connect uses the named-pipe type directly, because interprocess's local-socket connect ignores the wait mode on Windows and can hang.
  - The SDDL names the user SID rather than `OW`, because an elevated owner is Administrators.
  - First-pipe-instance creation stops name squatting.
  - `raw_json_request` rejects notifications, which need special handling.
- **Tests:** about 20.

**5b. Protocol version handshake** [port] (4)
- `PROTOCOL_VERSION`, `protocol_compatible` (semver, 0.x minor is breaking), `ensure_compatible`, `daemon.info`.
- `ipc/types.rs:18-36`, `lifecycle.rs:212-240`. About 50 LOC, LOW coupling.

**5c. Error codes** [port] (3)
- `ErrorCode` enum with ALL, name, code and description, feeding the docs.
- `ipc/types.rs:443-530`. About 90 LOC. Make it a macro.

**5d. Generated OpenRPC and JSON Schema** [port] (3)
- A method table plus schemars builds `schema\*.json`; a test checks the table matches the server's methods.
- `ipc/schema.rs:14-406`.
- The generator (~100 LOC) is LOW coupling. The table is hand-duplicated from the `#[rpc]` trait (`api.rs`), which a proc-macro could remove.

**5e. Daemon lifecycle from clients** [port] (5)
- **Does:** `connect_or_start` with backoff and early-exit detection, exit code 3 for "already running", graceful stop waiting on lock release, and `force_stop` that kills only a process proven to be the lock holder (exe name, creation time no later than the PID file, pinned handle).
- **Files:** `ipc/lifecycle.rs:32-383` (~380).
- **Coupling:** MEDIUM. Needs exe names, env var names, the task name and a trait for the info/shutdown calls.
- **Gotchas:**
  - `DETACHED|NEW_PROCESS_GROUP|BREAKAWAY_FROM_JOB`, retried without breakaway on PermissionDenied.
  - An elevated process ignores `*_PATH` overrides (`b30edc3`, a privilege-escalation fix).
  - Always pass `--instance` explicitly.
  - Never keep the client's cwd.
  - Stop waits for the tray because Windows locks a running exe (`080ea2f`).
- **Tests:** 14 unit, plus `crates\lghub-daemon\tests\lifecycle.rs`.
- **Crate?** No.

### 6. Single instance: PRESENT

**6a. File lock with probe** [port] (5)
- `ipc/lock.rs:11-137` (~125). Uses std `File::try_lock`, no dependency. LOW coupling: make lock names parameters instead of three `acquire_*` functions.
- **Gotchas:** the PID lives in a separate file because Windows locks are mandatory; `probe` takes a shared lock so probes do not look like holders; acquire retries only against probes.
- **Tests:** 8.
- **Crate?** `single-instance` 0.3.3 has had no release since 2021.

**6b. Raise the existing window** [origin unknown] (4)
- A second launch sends `show` on a `-gui` pipe; the first activates its window and then acks, with a 2 s bound.
- `gui/process.rs:18-153` (~140), `transport/listener.rs:38-53`. 7 tests.
- **Coupling:** MEDIUM (gpui `activate_window`). Make the raise a callback.
- An elevated GUI never claims the lock (`gui/main.rs:75`).

### 7. Autostart: PRESENT [likely port, verify] (4)

- **Does:** a Task Scheduler XML task at logon with highest privileges, created through elevated `schtasks`, and removes the old Run-key value.
- **Files:** `ipc/autostart.rs` (~160), `lifecycle.rs:160-176`.
- **Coupling:** LOW (task name, exe, args).
- **Gotchas:** schtasks defaults stop on battery and time out after 72 h (`533fc15`); XML must be UTF-16 with BOM; only the default instance may change it.
- **Crate?** `auto-launch` 0.6.1 does not cover an elevated start. `planif` 1.0.0 wraps Task Scheduler but is little used.
- The temp XML name is predictable (`temp\lghub-rs-task-<pid>.xml`) and then read elevated. Harden that on extraction.

### 8. Tray icon: PRESENT [origin unknown] (4)

- **Does:** a separate tray process with a Win32 message loop (`Quitter::wake/quit`), an IPC thread, live tooltip and bounded quit. The daemon launches it, through `explorer.exe` when elevated, with up to 12 retries.
- **Files:** `tray/{main.rs:25-178, msg_loop.rs, session.rs, ui.rs}`, `daemon/tray.rs:22-107`. About 450 LOC.
- **Coupling:** LOW for `msg_loop` and the launcher, MEDIUM for menu and events.
- **Deps:** tray-icon 0.28.
- **Crate?** `tray-icon` covers the icon, not the loop or lifecycle.
- A code comment says the Explorer launch at sign-in still needs a hand check (`daemon/main.rs:284`).

### 9. Logging: PRESENT, written three times [port/copy] (4)

- **Does:** daily rolling files, 14 kept, `--log-level` over `RUST_LOG`. The daemon also logs to stderr and returns a reload handle so a settings change applies live.
- **Files:** `daemon/logging.rs` (72), `tray/logging.rs` (59), `gui/logging.rs` (36).
- **Coupling:** LOW. One `init(dir, prefix, level, {stderr, reload})`.
- **Deps:** tracing-subscriber 0.3.23, tracing-appender 0.2.
- **Crate?** Those already do the work; only the wrapper is ours. No tests of its own, but the lifecycle test checks a log file exists.
- **Companion:** `daemon/console_win.rs` (39): a windows-subsystem exe attaches to the parent console only when stderr is absent or a console (score 4).

### 10. Panic handling and telemetry: PARTIAL (3)

- No panic hook, minidumps or telemetry. `human-panic` 2.0.8 is console-oriented.
- **Panic containment:** see 3a.
- **Redacted diagnostics:** an allowlist report with no paths or user names, `daemon/diagnostics.rs` (82). The pattern is LOW coupling; the fields are HIGH.

### 11. Error types: PRESENT (2)

- `thiserror` 2 enums per module, with messages that tell the user what to do; the CLI maps RPC codes to friendly text. No anyhow. It is a convention, not a crate.

### 12. Auto-update: ABSENT. Version info: PARTIAL

- Auto-update is absent. Candidates: `velopack` 1.2.161, `self_update` 1.4.0.
- Version info is `CARGO_PKG_VERSION` plus the 5b handshake. No git hash.

### 13. GUI scaffolding (gpui-kit 0.11.0 + gpui-fast)

**13a. Theming** [origin unknown; compare with PCPanel] (4)
- **Does:** built-in theme JSON plus live-reloaded user themes, a `palette!` macro, fallback and derivation resolution, per-key problem reporting, and keeping the last good theme while a file is half saved.
- **Files:** `gui/theme/{controller.rs:39-197, files.rs, resolve.rs, palette.rs}` (~620). 15 tests.
- **Coupling:** MEDIUM: the palette field list, the `lghub.` prefix and fonts.
- **Crate?** gpui-kit's `ThemeRegistry` is the base but drops custom keys.

**13b. Widget wrappers** (3)
- About 40 widgets (dialogs with live state, setting row, sidebar, rail, segmented, banner, empty state, context menu, tree).
- `gui/widgets/` (~5000). Tests in `widgets/tests.rs` (38 cases).
- **Coupling:** MEDIUM for generic ones; `device`, `dpi_scale`, `onboard_diff` and `layer_card` are HIGH.
- The header of `widgets/mod.rs:3-39` records measured kit quirks worth keeping.
- Churns with the gpui-kit version. Enter must not confirm while Cancel is focused (`dialog.rs:23-27`).

**13c. Embedded assets and fonts** (3)
- `gui/assets.rs` (80). Chains own assets, picked icons and kit defaults. Uses rust-embed 8.14. LOW coupling.

**13d. Source-rule guard tests** (4)
- `gui/guards.rs` (98): no colour literals outside `theme/`, no kit components used by pages. LOW coupling, no crate needed.

**13e. Session mirror and connector** [origin unknown] (5)
- **Does:** GUI state changes only from the connection (no optimistic updates). Request ids map to oneshot waiters, a tokio thread runs the reconnect loop, `Connector`/`Daemon` traits allow fakes, and the channel pair is swappable with a fake daemon.
- **Files:** `gui/session/client.rs` (92), `ipc.rs:39-331` (of 830), `mod.rs`, `protocol.rs`; `notices.rs` derives toasts from state diffs.
- **Coupling:** MEDIUM. Make `Request/Reply/Update/State` generic.
- **Gotchas:** background retries keep the first error shown; never auto-restart a stopped daemon; never replay requests queued while offline; a UAC wait runs on its own thread.
- **Tests:** 19 (`ipc_tests.rs`).

**Other items**
- **Undo:** PRESENT on the daemon side (4). `daemon/config/history.rs` (152): whole-`Arc<Config>` steps, limit 100, merges continuous edits by target. Coupling LOW with `History<T>`. GUI binds Ctrl+Z/Y in `shell/mod.rs:46-58`. Crate? `undo` exists, but this is small enough to own (not checked).
- **Settings UI:** PRESENT, app-specific (`gui/pages/settings.rs`, 1535 lines, HIGH coupling). Only `SettingRow` is reusable.
- **View-model split** (`pages/*_vm.rs` pure logic): a convention worth documenting.
- **i18n:** ABSENT.

### 14. Hotkeys and input: PARTIAL

- **Global hotkeys:** ABSENT. Candidate `global-hotkey` 0.11.0.
- **Foreground-change hook** [origin unknown; compare alt-tab] (4): `SetWinEventHook` on its own message-loop thread feeding a channel, with a polling fallback. `daemon/focus_hook_win.rs:27-90`, `focus.rs`, `main.rs:374-407`. About 150 LOC, LOW coupling.
- **SendInput typer** (3): a `Typer` trait with a pure `to_raw`, a dedicated thread that drains on drop so key-ups are sent, plus `FakeTyper`. `daemon/input/`. About 230 LOC. Coupling MEDIUM (`Media`, `MouseButton`). `enigo` may cover it (not checked).

### 15. Platform abstraction: PRESENT, Windows-only (3)

- `*_win.rs` suffix files behind `cfg(windows)`, a trait with a real and a no-op implementation (`Focus`, `Processes`, `Typer`, `Opener`), and `unsafe` isolated per module.
- The convention is good. Enforcement is poor (see section 0).
- **Other helpers:**
  - `daemon/session_win.rs` (135): lock and suspend events through a hidden window; a message-only window gets no power broadcasts. LOW coupling, score 4.
  - `daemon/priority_win.rs` (94) [alt-tab]: HIGH priority class, EcoQoS opt-out, working-set floor, MMCSS. LOW coupling, score 4, no tests.
  - `ipc/win32.rs` (213): SID, `is_elevated`, `run_elevated`, `Process`. LOW coupling, score 5.

### 16. Devices, processes, icons

**16a. Process and window enumeration** [compare alt-tab] (4)
- ToolHelp list, image path with a name fallback for protected processes, taskbar-window filter, identity-checked terminate.
- `daemon/procs_win.rs:27-182`, `focus_win.rs:26-82`. About 250 LOC, LOW/MEDIUM coupling. `sysinfo` covers listing, not the window filter.

**16b. Installed-games scanner** (2)
- Steam, Epic, GOG and Xbox. `daemon/games.rs` (253), MEDIUM coupling, 4 tests. `steamlocate` 2.1.1 covers Steam only.

**16c. HID transport with a scripted fake** (2)
- `FrameRead`/`FrameWrite` traits, `fake`/`fixtures` behind a cargo feature, hex fixtures.
- `crates\lghub-hidpp\src\{transport,fake,fixtures}.rs`. The protocol is HIGH coupling; only the pattern travels.
- **Deps:** async-hid `=0.5.3`. 61 tests in the crate.

**Icon extraction:** ABSENT.

### 17. Async, threading, actors: PRESENT

**17a. Bounded ordered shutdown** (5)
- **Does:** a `CancellationToken`, staged time budgets checked by `const _: () = assert!(..)` against the client's stop timeout, Ctrl+C and console-close handling, and `runtime.shutdown_timeout`.
- **Files:** `daemon/main.rs:64-82, 299-325, 409-480`. About 100 LOC, LOW coupling.
- **Gotcha:** unbounded engine stop was fixed (`443f593`).
- **Crate?** `tokio-graceful-shutdown` overlaps (not checked).

**17b. Thread and channel conventions** (3)
- Dedicated OS threads for Win32 with a ready-channel handshake; broadcast events where `Lagged` means release or resubscribe; subscriptions send current state first. Document these rather than making a crate.

### 18. Test helpers and harnesses: PRESENT

**18a. Golden-file tests** (5)
- `schema_files_are_current` (`ipc/schema.rs:418-435`, `LGHUB_UPDATE_SCHEMA`, CRLF-normalised) and `theme_keys_are_listed` (`gui/theme/resolve.rs:279-293`, `LGHUB_UPDATE_NAMES`), plus a check that the README lists every error code (`schema.rs:514-542`).
- About 30 LOC, LOW coupling. `insta` and `expect-test` overlap (not checked).

**18b. Real-binary end-to-end harness** (5)
- `CARGO_BIN_EXE_*`, a unique instance per test, and a Drop guard that force-stops and deletes the directory.
- `crates\lghub-daemon\tests\lifecycle.rs:17-63`, `crates\lghub-tray\tests\with_daemon.rs`. LOW coupling once 4c and 5e are generic.
- **Gotcha:** the tray test needs a prior workspace build.

**18c. Fake daemon and dev screens** [origin unknown] (4)
- A `fake` feature with a seeded in-process daemon, `--screen <id>` states, `scripts\gui-screens.ps1` (PrintWindow capture beside the approved PNG, fails on an all-black image) and a human sign-off table in `docs\gui-screens.md`.
- `gui/fake/` (~3000, HIGH coupling). The harness and script are LOW/MEDIUM.

**18d. GPUI window test helpers** (3)
- `gui/pages/testing.rs:18-80`, `widgets/icon.rs:100-116` (`record_icons`). Uses gpui-kit `test-support`.

**18e. Protocol stubs** (3)
- `StubServer` and line client in `ipc/test_util.rs`.

### 19. Installer, elevation, service

- **Installer and Windows service:** ABSENT. `velopack`; `windows-service` 0.8.1.
- **Elevation:** PRESENT (patterns 7 and 15): elevated daemon through a task, `runas` helper, GUI refuses to operate elevated (`gui/shell/mod.rs:60-79`), tray de-elevates through Explorer.

### Other patterns

- **CLI and args** (2): `usage-rs` 7 derive. The `--instance`/env resolution block is repeated in three mains (`daemon/main.rs:89-96`, `gui/main.rs:47-57`, `tray/main.rs:41-48`) and belongs in the app-spec crate.
- **Validated id newtype macro** (2): rejects reserved Windows names, with a schema. `core/config/ids.rs`.
- **Crate boundary rule** (3): only the daemon links hardware and config crates; clients link only `core` and `ipc`.

## Top 5 picks

1. **Daemon kit:** app spec, instance paths, lock, pipe transport, lifecycle and elevation helpers (4c, 5a, 5b, 5e, 6a, 7). LOW/MEDIUM coupling, ported, and the most Windows gotchas already solved. Add real cfg gating first.
2. **Safe config I/O:** `Fs::replace`, `TestFs`, watcher and backups (4a, 4b, 3b). Low coupling and no adequate crate.
3. **Comment-preserving typed TOML:** patcher, schema/diagnostics, merge (1a to 1c). Highest effort saved; needs the KeyKind/StrKind boundary.
4. **Repo template:** toolchain, lints, dev profile, mise, sccache, nextest, agent config, with the eight bugs in section A fixed.
5. **Testkit:** golden files, real-binary harness, and fake-daemon/screen-capture loop (18a to 18c).

Close runners-up: ConfigStore actor, session mirror, bounded shutdown.

## Workspace dependencies

Edition **2024**, `rust-version = "1.100"`, toolchain **1.100.1**, resolver 3, version 0.1.0, GPL-3.0-only.

```toml
lghub-core / lghub-hidpp / lghub-ipc / lghub-config = path crates
async-hid = { version = "=0.5.3", default-features = false, features = ["tokio", "win32"] }
tokio = "1.54"
tokio-util = "0.7.20"
futures-lite = "2.6"
interprocess = { version = "2.4.9", features = ["tokio"] }
widestring = "1.2"
windows-registry = "0.100"
tracing = { version = "0.1.44", default-features = false, features = ["std"] }
tracing-subscriber = "0.3.23"
thiserror = "2"
usage-rs = "7"
tracing-appender = "0.2"
windows = "0.62"
tray-icon = "0.28"
gpui-kit = { version = "0.11.0", features = ["gpui-fast"] }   # lock: gpui-fast 0.1.19, gpui-pre 0.3.14
rust-embed = "8.14"
embed-resource = "3.0.12"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
jsonrpsee = { version = "0.26", default-features = false }
schemars = "1.2"
tempfile = "3.27"
directories = "6"
toml_edit = "0.25.21"
notify = "9.0.0"
jiff = "1"
strsim = "0.11"
proptest = { version = "1.12", default-features = false, features = ["std"] }
hidapi = "2.6"   # probe example only
```

**Duplicates in `Cargo.lock`, relevant to bealslib's version choices:**
- `notify` 8.2.2 comes from gpui-component (its theme `watch_dir`), alongside the direct 9.0.0. The app therefore runs two watcher stacks.
- `toml_edit` 0.22.27 comes from `toml` 0.8.23.
- `windows` 0.57 (sysinfo), 0.58 (gpui-base and gpui-component) and 0.61.3 (async-hid, windows-capture, zed-scap) sit beside the direct 0.62.
