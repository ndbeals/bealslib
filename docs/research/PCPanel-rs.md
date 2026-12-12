# PCPanel-rs: extraction research

Repo `..\PCPanel-rs`, HEAD `2b50ddb`. Nothing was edited, built or run. In each section, filenames are relative to the absolute **Dir** given.

**Graph caveat.** `graphify-out` was built from `6015f31c`, 147 commits behind HEAD, so it predates the tray, telemetry and packaging work. I queried a scratchpad copy for orientation and verified against source.

**LOC and maturity figures.** LOC is approximate non-test Rust. `c/f/t` means commits touching the path, commits with "fix" in the subject, and test attributes.

## Part A: repo configuration

| Area | What is there (paths under `..\PCPanel-rs`) | Template value |
|---|---|---|
| Workspace | `Cargo.toml`: `members=["crates/*"]`, resolver 3, `[workspace.package]`, shared deps (internal crates listed there too), `[lints] workspace = true` everywhere. Crates are `core` / `ipc` / `daemon` / `cli` / `gui` / `tray` / `overlay` / `telemetry` / `config` / `xtask` | 5 |
| Edition and toolchain | edition 2024, `rust-version = "1.100"`. `rust-toolchain.toml`: channel `1.100.1`, profile `default`. It is the only source of truth: `mise.toml` sets `idiomatic_version_file_enable_tools=["rust"]` and never lists rust in `[tools]`, because a global entry sets `RUSTUP_TOOLCHAIN` and overrides the file | 5 |
| Lints | `unsafe_code="deny"`; a module opts in with `#![allow(unsafe_code)]` and `// SAFETY:` on each block. `clippy::all=warn`, `disallowed_methods="deny"`. `clippy.toml` bans `std::env::remove_var` | 5 |
| Profiles | `[profile.dev] debug="line-tables-only"`; `package."*"` gets `opt-level=2, debug=false`; GPUI hot crates (gpui-pre, gpui-pre-platform, gpui-component, gpui-fast, gpui-fast-windows, gpui-kit, gpui-kit-assets, rustybuzz, taffy, ttf-parser) get `opt-level=3`. **No `[profile.release]`** (noted in the 12-03 review, still true) | 5 (add a release profile) |
| Cargo config / linker | `.cargo/config.toml`: `rustc-wrapper="sccache"`, `SCCACHE_CLIENT_SIDE="0"`, mirrored in `mise.toml [env]`. No linker config. One `target/` per worktree, never a shared `CARGO_TARGET_DIR`. Gotcha: the committed wrapper breaks builds on a machine without sccache | 4 |
| mise | `mise.toml`, `min_version 2026.11.12`. Tools: cargo-nextest 0.9.152, cmake 4.5.1, sccache 0.20.0, duckdb 2.0.1, otel-desktop-viewer 0.9.0, cargo-packager 0.11.8, bacon 3.26.0 with a per-platform `bin_path` (without it Linux/macOS can run another platform's binary). Tasks: build, check, test (`--no-tests=pass`), schema, fmt, lint, dev, run:*, run:gui:fake, dist, package:msi, icon, worktrees, view, view:import, report, sql. Task bodies are plain cargo commands | 5 |
| nextest | `.config/nextest.toml`: test group `audio-hardware` with `max-threads=1` for `package(pcpanel-audio)` | 3 |
| deny / hakari / CI / git hooks | **All absent** (deliberately deferred; `docs\superpowers\specs\2026-11-25-repo-tooling-design.md`) | - |
| Hot reload | No code hot reload. `dev` runs bacon with no `bacon.toml`. Runtime reload exists only for config and theme files | 1 |
| Codegen: IPC schema | Rust types (schemars) produce `schema\pcpanel.{openrpc,schema}.json`. The test `schema_files_are_current` (`crates\pcpanel-ipc\src\schema.rs`, test module) compares, or rewrites when `PCPANEL_UPDATE_SCHEMA=1`. No xtask or build.rs | **5** |
| Golden names | `crates\pcpanel-config\tests\names.rs` with `fixtures\names.txt`; `PCPANEL_UPDATE_NAMES=1` regenerates. Guards against renaming persisted keys | 5 |
| Source-invariant test | `crates\pcpanel-telemetry\tests\binaries.rs` parses every `main.rs` with `syn` and requires the `main!` macro. `tests\take_traceparent.rs` runs with `harness=false` | 3 |
| build.rs | gui and tray: `embed_resource::compile("windows/app.rc")` (icon; tray also PerMonitorV2 manifest). telemetry: scans `Cargo.lock` and warns on ctor/inventory-like dependencies that run before `main` | 3 |
| xtask | `crates\xtask\src`: `icon.rs` (SVG to multi-size ICO with resvg, 76 lines), `worktrees.rs` (syncs `.code-workspace` folders, comment-preserving JSONC via `jsonc-parser` CST, tested), `view.rs` (posts OTLP files to a viewer). No clap, plain `match` | icon 4, worktrees 4, view 2 |
| Line endings / ignore | `.gitattributes`: `* text=auto eol=lf`, `schema/*.json eol=lf`. `.gitignore` covers `/dist/ /scratch/ .claude/ .vscode/ graphify-out/ *.code-workspace` | 4 |
| Editor | `.vscode\settings.json` (untracked): `rust-analyzer.linkedProjects`, excludes `.claude` worktrees, `cargo.targetDir=true` so RA never holds the build lock | 4 |
| Agent config | `CLAUDE.md` (crate table, task table, "Running it safely" rules for agents, gotchas, test etiquette, hardware opt-in env vars, docs and worktree workflow). `.claude\settings.local.json` is ignored: skill overrides, plugins, `worktree.bgIsolation:"none"`. No hooks, no project skills. `docs\superpowers\{specs,plans}` with `*-followups.md` per area | 4 |
| graphify | Output is ignored. No hooks, no CLAUDE.md mention, not pinned in project `mise.toml` (the CLI comes from a global mise `pipx-graphifyy`) | 1 |
| Packaging | `[package.metadata.packager]` in `crates\pcpanel-gui\Cargo.toml` plus `packaging\windows\main.wxs`: unsigned per-machine MSI, `before-packaging-command="mise run dist"`, custom actions | 4 |
| Versioning | Single workspace version `0.1.0`; IPC `PROTOCOL_VERSION="0.10.0"` and `HELPER_VERSION` are separate. No changelog or release automation | 2 |

## Part B: checklist

| # | Area | Status |
|---|---|---|
| 1 | Order/comment-preserving TOML editing | PRESENT |
| 2 | Settings load/save/defaults/validation | PRESENT. **Migration ABSENT** (only a `version = 1` field; no converter) |
| 3 | Snapshots / hot reload / watching | PRESENT |
| 4 | Atomic writes and paths | PRESENT |
| 5 | IPC | PRESENT |
| 6 | Single instance | PRESENT for daemon and tray. No lock for the GUI (the daemon focuses or spawns it) |
| 7 | Autostart | PRESENT (Windows) |
| 8 | Tray | PRESENT |
| 9 | Logging | PRESENT |
| 10 | Panic handling, telemetry | PRESENT (local OTLP files). No crash dumps or remote reporting |
| 11 | Error types | PRESENT (`thiserror` per crate, no anyhow/eyre) |
| 12 | Auto-update | **ABSENT**. Version and protocol info present |
| 13 | GUI scaffolding, theming, undo | PRESENT. **i18n ABSENT** |
| 14 | Global hotkeys / input hooks | **ABSENT** (input synthesis and in-app key recording only) |
| 15 | Platform abstraction | PRESENT (Windows-first) |
| 16 | HID, process/window/app enumeration, icons | PRESENT |
| 17 | Async, actors, channels | PRESENT |
| 18 | Test helpers and fakes | PRESENT. Screenshot tests **ABSENT** (gpui test-support UI tests present) |
| 19 | Installer / elevation / service | MSI PRESENT. Elevation and service install **ABSENT** (tray supervision instead) |

## Patterns

### Config and files

**P1. Comment-preserving TOML patcher (score 5)**
- **What:** given file text, old value, new value and a shape, changes only what differs. Comments move with their entries, unknown keys survive, and it refuses with a line number rather than rearrange a layout it cannot edit safely.
- **Dir** `..\PCPanel-rs\crates\pcpanel-config\src\patch`: `mod.rs:26` (entry), `:72-745`; `trivia.rs:18-425` (values), `:427-800` (document); `layout.rs:103,209`; `list.rs:18`. Tests in `..\..\tests\patching.rs` (990 lines).
- **LOC:** ~2,500.
- **Coupling: MEDIUM.** Needs the `Shape`/`Value` model (P2) plus app special cases: action lists, `LightKey` ordering (`mod.rs:748-780`). Those become shape attributes or a layout-policy trait.
- **Deps:** toml_edit 0.25.21.
- **Existing crate:** none found. `toml_edit` preserves formatting but does not diff-patch.
- **Maturity:** 8/1/27. Gotchas: `toml_edit` attaches post-comma comments to the *next* item; BOM and CRLF are normalised; round-trip is checked first and the result is read back.

**P2. Typed file schema with diagnostics (score 4)**
- **What:** `file_struct!` / `file_enum!` macros and a `FileType` trait give read, write, `Shape`, field docs and defaults. Errors carry line, column and key path, never the value, with did-you-mean suggestions.
- **Dir** `..\PCPanel-rs\crates\pcpanel-config\src`: `file_type.rs:22-148` (ReadCx, traits), `:200-310` (macros), `:357-550` (field kinds); `shape.rs`; `node.rs`; `diagnostic.rs`; `check.rs`; `files\mod.rs:159-209` (version field).
- **LOC:** ~2,000.
- **Coupling: MEDIUM.** `ReadCx.model` and core types (Color, Percent, ProfileId) must become a generic context parameter and user-side `FileType` impls.
- **Deps:** toml_edit, schemars 1.2, strsim 0.11.
- **Existing crate:** serde with `serde_path_to_error`, or `figment`/`confique`, cover loading but not lenient per-entry warnings or the shape that P1 and P3 need.
- **Maturity:** 9/4/3 directly; exercised by `tests\roundtrip.rs` (proptest).

**P3. Shape-driven three-way merge (score 3)**
- **What:** merges GUI draft edits onto files hand-edited since the base: field by field, id-lists item by item, draft wins.
- **Files** `..\PCPanel-rs\crates\pcpanel-config\src\merge.rs:41-84,223-480`.
- **LOC:** ~480. **Coupling: MEDIUM** (settings secrets and built-in curves need hooks). **Deps:** P2.
- **Existing crate:** none covers these semantics. **Maturity:** 6/2/6; rules documented at the top of the file.

**P4. Safe file replace, compare-and-swap (score 5)**
- **What:** `Fs::replace(path, expected, new, private)` writes a temp file, fsyncs, and renames only if the target still holds the expected bytes. No-replace create, symlink-target handling, read-only refusal, creation-time user+SYSTEM ACL.
- **Dir** `..\PCPanel-rs\crates\pcpanel-daemon\src\config`: `fs.rs:19-354`, `win32.rs:28-179`, `test_fs.rs` (fault-injecting fake, 154 lines).
- **LOC:** ~550.
- **Coupling: LOW.** Make the temp suffix (`.pcpanel-tmp`) configurable and take the SID helper from P9.
- **Deps:** windows 0.62.
- **Existing crate:** `atomic-write-file` 0.3.1 and `tempfile::persist` do the atomic part only.
- **Maturity:** 3/2/8. Gotchas: Windows rename and delete override read-only; retry sharing violations (`transaction.rs:180,550`); paths over 260 characters fail; the replaced file takes folder permissions.

**P5. Config watcher (score 5)**
- **What:** events are hints only. 300 ms quiet period (2 s maximum), 30 s rescan, non-recursive watches that skip `.git`, follows symlink targets, watches the nearest existing ancestor, rate-limits resets.
- **Files** `..\PCPanel-rs\crates\pcpanel-daemon\src\config\watch.rs:50-145` (`Quiet`, `Hints`, `ResetGate`), `:147-449`.
- **LOC:** ~450.
- **Coupling: LOW-MEDIUM.** Replace `Places` and the `SETTINGS_FILE`/`DEVICES_DIR` constants with a list of files and folders.
- **Deps:** notify 9.0, tokio.
- **Existing crate:** `notify-debouncer-full` 0.8.0 (on notify 9) does debouncing, not the watch planning or rescan.
- **Maturity:** 2/1/3.

**P6. Rolling backups (score 4)**
- **What:** at most one per file per 10 minutes, keep 10, dedupe identical bytes, never-pruned "kept" copies, secrets refused, clock-rollback safe.
- **Files** `..\PCPanel-rs\crates\pcpanel-daemon\src\config\backup.rs:39-449`.
- **LOC:** ~450. **Coupling: LOW** (naming policy and limits as config; generic over `Fs`). **Deps:** jiff 1.
- **Existing crate:** none. **Maturity:** 6/3/9.

**P7. Snapshot undo history (score 4)**
- **What:** whole-state `Arc<Config>` steps; continuous edits to the same target merge; 100-step cap; `Debug` hides contents.
- **Files** `..\PCPanel-rs\crates\pcpanel-daemon\src\config\history.rs:1-151`.
- **LOC:** 150. **Coupling: LOW** (`History<T>`). **Deps:** none.
- **Existing crate:** `undo` is command-based, a different model.
- **Maturity:** 7/1/0 in the file; covered by store tests. Gotcha: up to about 200 full copies.

**P8. Config store actor, multi-file transaction, secrets split (score 3)**
- **What:** one task owns a synchronous `Core<F: Fs>`, runs it on the blocking pool and publishes `watch` channels. Saves are planned and validated, then written in a safe order with rollback. Passwords live in a separate private `secrets.toml`.
- **Dir** `..\PCPanel-rs\crates\pcpanel-daemon\src\config`: `mod.rs`, `core.rs:117-260,528+`, `transaction.rs:38-200,460-620`, `edit.rs`. Also `..\..\..\pcpanel-config\src\files\{settings,secrets}.rs`.
- **LOC:** ~6,000.
- **Coupling: HIGH.** Devices, panels, model mismatch and letter-case clashes are baked in. Extract the design (`Tracked<T>` raw/text/look/good, plan-then-execute, put-back), not the code.
- **Deps:** tokio. **Existing crate:** none.
- **Maturity:** 34/14/59, the most bug-fixed area. A panicked store must keep its `watch` senders alive (fixed in `510ec9f`).

### Process, instance, IPC

**P9. Instance identity and paths (score 5)**
- **What:** validated instance name (env var or flag), per-instance data dirs, per-user endpoint name `app-{SID}-{instance}`, and a guard that stops non-default (test or agent) instances touching the real config folder.
- **Files** `..\PCPanel-rs\crates\pcpanel-ipc\src\instance.rs:15-306`, `win32.rs:38` (user SID).
- **LOC:** ~300.
- **Coupling: LOW.** App name and env prefix as config; the `Paths` field list becomes generic.
- **Deps:** directories 6, windows.
- **Existing crate:** `directories` covers base dirs only.
- **Maturity:** 6/2/8. Unix `endpoint_name` is missing (only the Windows cfg exists).

**P10. Single-instance lock (score 4)**
- **What:** `std::fs::File::try_lock` plus a separate PID file, with shared-lock `probe()` that does not steal the lock.
- **Files** `..\PCPanel-rs\crates\pcpanel-ipc\src\lock.rs:13-114`.
- **LOC:** 110. **Coupling: LOW** (error text says "daemon"). **Deps:** std only.
- **Existing crate:** `single-instance` 0.3.3 (last release 2021) and `named-lock` 0.4.1 lack probe and PID.
- **Maturity:** 4/2/6. Encoded gotchas: Windows locks are mandatory so the PID needs its own file; a loser of a start race must not wait out the winner.

**P11. Daemon lifecycle (score 5)**
- **What:** find the sibling exe, spawn detached, connect-or-start with backoff and early-exit detection (exit code 3 = already running), protocol check, graceful stop, and `force_stop` that kills only a provably matching PID.
- **Files** `..\PCPanel-rs\crates\pcpanel-ipc\src\lifecycle.rs:34-347`, `win32.rs:84-144`, `types.rs:15-27` (compatibility rule).
- **LOC:** ~480.
- **Coupling: MEDIUM.** Parameterise exe names, env vars and timeouts; abstract the client behind a `connect`/`info`/`shutdown` trait.
- **Deps:** tokio, windows. **Existing crate:** none.
- **Maturity:** 7/4/11, plus end-to-end tests in `crates\pcpanel-daemon\tests\lifecycle.rs`. Gotchas: `CREATE_BREAKAWAY_FROM_JOB` with a fallback; set cwd away from the client's; a start during shutdown times out (review M9).

**P12. JSON-RPC over a local socket (score 5)**
- **What:** jsonrpsee server and client over newline framing on a per-user pipe. DACL, first-instance bind, 16 concurrent calls per connection, lag and shutdown subscription errors, bounded drain, `traceparent` and client-kind members.
- **Dir** `..\PCPanel-rs\crates\pcpanel-ipc\src\transport`: `server.rs:49-360`, `client.rs:32-294`, `framing.rs`, `listener.rs`. Error codes in `..\types.rs:204-260`.
- **LOC:** ~750.
- **Coupling: LOW.** Already takes `RpcModule<()>`; only endpoint naming and client kinds are app-specific.
- **Deps:** jsonrpsee 0.26, interprocess 2.4.9, tokio-util codec, widestring.
- **Existing crate:** `reth-ipc` provides a jsonrpsee IPC transport (version and features not checked); none here has this hardening.
- **Maturity:** 12/5/30. Gotchas: limit line length on the server only (a large snapshot dropped clients, `771835d`); interprocess's local-socket connect ignores timeouts on Windows, so the client uses the named-pipe type; use an explicit SID in the DACL, not `OW`; jsonrpsee TRACE logs print secrets; its default request timeout is 60 s.

**P13. API schema and docs generator (score 4)**
- **What:** builds OpenRPC and a JSON Schema bundle from a method table, with tests that the table matches the server, every error code is in the README, and wire enums are tagged and documented.
- **Dir** `..\PCPanel-rs\crates`: `pcpanel-ipc\src\schema.rs:15-90,377` and tests; `pcpanel-core\src\wire_check.rs` (79 lines).
- **LOC:** ~200 reusable.
- **Coupling: LOW** once the method table is passed in (a macro could derive it from the `#[rpc]` trait).
- **Deps:** schemars 1.2, serde_json with `preserve_order` (pinned so output is identical under `-p` and workspace builds).
- **Existing crate:** jsonrpsee generates no OpenRPC.
- **Maturity:** 14/1/7.

**P14. State sync: snapshot, revisions, reply ordering (score 3)**
- **What:** subscribers get a snapshot then diffs with revisions. The client holds each reply until its events have arrived. Reconnect loop behind a `Connector` trait; queries run beside ordered edits with a 5 s timeout.
- **Dir** `..\PCPanel-rs\crates`: `pcpanel-daemon\src\feed.rs:34-600` (`diff` at `:421`); `pcpanel-gui\src\session\ipc\order.rs` (~70 generic lines), `session\ipc\mod.rs:131-450`, `session\client.rs`.
- **LOC:** ~900.
- **Coupling: HIGH** for diffs and translation, LOW for `ReplyOrder`, `Client` and the loop. **Existing crate:** none.
- **Maturity:** session 57/10/57.

**P15. Autostart via the Run key (score 2)**
- **Files** `..\PCPanel-rs\crates\pcpanel-ipc\src\autostart.rs:21-83`.
- **LOC:** 80. **Coupling: LOW.** **Deps:** windows-registry 0.100.
- **Existing crate:** **`auto-launch` 0.6.1** is cross-platform. Use it.
- **Maturity:** 3/1/3 (tests use scratch registry keys). Gotcha: register `--instance default` explicitly and require an absolute existing exe.

**P16. Tray with daemon supervision (score 4)**
- **What:** Win32 message loop on the UI thread, tokio on another. Crash restart (3 in 60 s then give up), requested-stop versus crash, incompatible-version state, quit at session end.
- **Dir** `..\PCPanel-rs\crates\pcpanel-tray\src`: `status.rs:11-114` (pure supervisor), `link.rs:30-358`, `ui_win.rs`, `ui.rs`, `main.rs`.
- **LOC:** ~800.
- **Coupling: MEDIUM.** Menu, tooltips and panel count become config or callbacks.
- **Deps:** tray-icon 0.28, windows, tokio.
- **Existing crate:** `tray-icon` covers the icon only.
- **Maturity:** 6/1/11; `link.rs` lacks an integration test and ignores commands while starting. Gotchas: message-only windows do not get `WM_ENDSESSION`; a menu's modal loop swallows `WM_APP`.

**P17. Helper-process supervisor and framed stdio protocol (score 4)**
- **What:** `Launcher` trait, versioned `Ready` handshake, length-prefixed postcard frames, newest-wins state, give up after 3 exits in 5 minutes and notify once.
- **Dir** `..\PCPanel-rs\crates`: `pcpanel-daemon\src\overlay\supervisor.rs:33-366`, `launcher.rs`; `pcpanel-core\src\overlay.rs:297-328` (`encode`, `Frames`).
- **LOC:** ~450.
- **Coupling: MEDIUM** (generic over `ToHelper`/`FromHelper` and state source). **Deps:** postcard 1, tokio.
- **Existing crate:** none.
- **Maturity:** 19/6/29 (daemon overlay folder). Open: no relaunch delay, hung helper undetected, unbounded stdin queue (review M30, M31).

**P18. Shutdown and Windows session/system events (score 4)**
- **What:** cancellation token with first-wins reason; staged shutdown with time budgets checked by `const` asserts; hidden windows for logoff, lock, sleep, display and focus events; parent-console attach for GUI-subsystem binaries.
- **Dir** `..\PCPanel-rs\crates\pcpanel-daemon\src`: `shutdown.rs` (32), `session_win.rs:29-143`, `system_win.rs:39-436`, `console_win.rs` (39), `main.rs:74-90,641-775`.
- **LOC:** ~750.
- **Coupling: LOW** for console, session and system windows; MEDIUM for staged shutdown.
- **Deps:** windows, tokio-util. **Existing crate:** none for this set.
- **Maturity:** syswin 7/4/4 (handlers largely untested). Gotcha: `END_SESSION_WAIT` is 4.5 s, below Windows' 5 s warning.

### Diagnostics

**P19. Logging and telemetry crate (score 5)**
- **What:** one `main!` macro, daily readable logs plus OTLP JSONL files (line-atomic across processes, 14-day prune), W3C trace propagation across processes and env, process gauges, off switch, in-memory recorder for tests, panic hooks, secret-bearing targets filtered out.
- **Dir** `..\PCPanel-rs\crates`: `pcpanel-telemetry\src\{lib,daily,client_log,parent,propagate,providers,process_win}.rs` (`providers.rs:53-390`, `daily.rs:18-145`); `pcpanel-daemon\src\logging.rs:38-140` (`quiet_panics` withholds secret-bearing panic messages).
- **LOC:** ~1,100.
- **Coupling: LOW-MEDIUM.** Parameterise the env var `PCPANEL_TELEMETRY`, the `pcpanel` target prefix filter, the instance resource key and `service.version` (it uses this crate's `CARGO_PKG_VERSION`).
- **Deps:** tracing 0.1.44, tracing-subscriber 0.3.23, tracing-appender 0.2, opentelemetry 0.33, tracing-opentelemetry 0.34, jiff.
- **Existing crate:** tracing-appender covers readable logs only. `opentelemetry-otlp-file` is **not on crates.io** (git rev `070a73f4` with `[patch.crates-io]`), which blocks publishing this crate.
- **Maturity:** 11/4/24. Traps (`plans\2026-12-04-diagnostics-followups.md`): use `monotonic_counter.` not `counter.`; spawned threads lose the span; the overlay helper has no panic hook; GUI does not flush at sign-out; real viewer and several exit paths never verified.

**P20. DuckDB analysis scripts (score 2)**
`..\PCPanel-rs\scripts\diagnostics.sql`, `diagnostics-report.sql` (~130 lines). Coupling MEDIUM (paths and metric names). Windows paths only, never checked against a real viewer.

**P21. Problem-report zip and redaction (score 4)**
- **What:** zips report, system info, redacted configs and recent logs; scrubs known secrets and URL credentials; size cap; keeps 5.
- **Dir** `..\PCPanel-rs\crates`: `pcpanel-daemon\src\reports\{mod.rs:35-355,clean.rs,system.rs}`; `pcpanel-config\src\redact.rs:24-258`.
- **LOC:** ~800.
- **Coupling: MEDIUM** (secret words, `headers` key, file list and log prefix as config).
- **Deps:** zip 9.9, toml_edit. **Existing crate:** none.
- **Maturity:** 4/1/17. The 12-03 review found a critical token leak through key-name-only redaction (fixed `4258c85`, `a29d82f`); port those tests. Smaller gaps remain (M20, M21).

**P22. Error types (score 1)**
`thiserror` 2 enums per subsystem, e.g. `crates\pcpanel-audio\src\error.rs`, under `..\PCPanel-rs`. Convention only; nothing to extract. Note that `AppSettings` derives `Debug` and prints secrets.

### GUI (gpui-kit 0.11, `gpui-fast`)

**Dir for P23-P28:** `..\PCPanel-rs\crates\pcpanel-gui\src`

**P23. Theme system (score 4)**
- **What:** `Palette` global synced into the kit theme; dark, light and follow-OS; live preview; user JSON theme files with watch, fallback and one-time error toasts.
- **Files:** `theme\{controller.rs:79-377, palette.rs, resolve.rs, files.rs, fonts.rs, tokens.rs, mod.rs}`, `assets.rs` (rust-embed with kit fallback).
- **LOC:** ~1,300. **Coupling: MEDIUM** (palette fields and settings source need a trait or generic).
- **Deps:** gpui-kit, rust-embed 8. **Existing crate:** gpui-kit's `ThemeRegistry` covers loading and watching, not the app palette.
- **Maturity:** 26/10/30. Gotcha: register your observer after the kit's or it overwrites your colours.

**P24. Widget kit (score 4)**
- **What:** button, toggle, slider, segmented, select with search, popover host, menu, dialogs (`confirm`/`prompt_text` returning a `Task`), toast, colour picker, app picker, history buttons, connection badge.
- **Files:** `widgets\` (`popover.rs:35-385`, `dialog.rs:61-320`, `select.rs`, `color_picker.rs`); demo in `gallery.rs`.
- **LOC:** ~4,800.
- **Coupling: MEDIUM.** Styled from the original app's CSS (`pc-*`); needs palette and token traits.
- **Deps:** gpui-kit. **Existing crate:** gpui-kit components cover the basics; extract only popover host, dialog helpers, searchable select, app and colour pickers.
- **Maturity:** 39/11/47. `#![allow(dead_code)]` hides unused items.

**P25. Shell: page stack, keymap, leave guard, settings draft (score 3)**
- **What:** navigation stack with `confirm_leave`, Save/Discard/Stay dialog, undo flash, settings rows with stable keys, never overwriting a focused input.
- **Files:** `shell\{mod,nav,flash}.rs`, `keymap.rs`, `settings\{leave.rs, fields.rs, ui.rs}`.
- **LOC:** ~900. **Coupling: HIGH** (pages and destinations are enums; needs a `Page` trait).
- **Existing crate:** none. **Maturity:** tested in `shell\tests.rs`. GPUI panics if an entity reads itself in `render`.

**P26. Fake daemon and UI test harnesses (score 4 as a pattern)**
- **What:** a `Connection` of channel ends lets the real IPC or an in-process fake drive the same GUI; `fake` feature with env-selected scenarios; a widget gallery; a `Harness` struct per page test.
- **Files:** `session\mod.rs`, `protocol.rs`, `fake\mod.rs`, `fake\daemon.rs`, `*\tests.rs`.
- **LOC:** ~150 generic (~2,500 fake is app logic).
- **Coupling: HIGH** for content, LOW for the shape. **Deps:** gpui-kit `test-support`.
- **Maturity:** 65/13/97.

**P27. Key combo parsing and recorder (score 3)**
- **What:** canonical `Ctrl+Shift+X` strings; recorder intercepts keystrokes before bindings.
- **Files:** `assignments\fields\key_recorder.rs`; `..\..\pcpanel-core\src\key_combo.rs` (~210); send side `..\..\pcpanel-daemon\src\os\keys.rs`.
- **LOC:** ~550. **Coupling: LOW** for parsing, MEDIUM for the widget.
- **Existing crate:** `global-hotkey` and `keyboard-types` parse combos; no recorder.
- **Maturity:** tests in `assignments\tests\recorder.rs`. The GUI and daemon parse combos differently (review M8): share one parser.

**P28. GUI entry boilerplate (score 3)**
`main.rs:1-157`: telemetry start, window options, fake/real switch, quit on main-window close. ~100 LOC. Template material.

### Platform, devices, tests, installer

**P29. Overlay window (score 4, likely shared with alt-tab)**
- **What:** click-through, frameless popup, display under cursor, display names, `.exe` icon extraction to `RenderImage`, monitor placement.
- **Dir** `..\PCPanel-rs\crates\pcpanel-overlay\src`: `win32.rs:36-237`, `window.rs`, `layout.rs`, `icons.rs`.
- **LOC:** ~500 reusable.
- **Coupling: LOW** for `win32.rs`, HIGH for stack layout.
- **Deps:** windows, raw-window-handle, image, gpui-kit. **Existing crate:** `windows-icons` and similar cover icons only (not evaluated).
- **Maturity:** 12/3/5.

**P30. Windows process, window and app helpers (score 4)**
- **What:** foreground app, processes by name, Start-menu/Store apps, focus or minimise an app, end program, launch rules, clipboard, DDC display off, exe product name, running-mic and toast watchers.
- **Dir** `..\PCPanel-rs\crates`: `pcpanel-daemon\src\{focus_win.rs, procs_win.rs}`, `os\{apps,windows,launch,end,clipboard,displays}.rs`, `lights\notices\windows.rs`, `engine\system.rs:58` (`System` trait); `pcpanel-audio\src\backend\windows\process.rs`.
- **LOC:** ~1,200. **Coupling: LOW** (only `SystemError`).
- **Deps:** windows 0.62, rusqlite 0.43 (toasts), notify-rust 4.
- **Existing crate:** `sysinfo`, `arboard`, `active-win-pos-rs`, `ddc-hi` overlap piecemeal.
- **Maturity:** 10/2/10, some `#[ignore]`. Duplicate ToolHelp loops; "end focused app" can kill Explorer (M2).

**P31. Platform layout and fakeable traits (score 3)**
`cfg(windows)` modules with an `unsupported.rs` backend keeping the same API (`crates\pcpanel-audio\src\backend\{mod,unsupported}.rs`); traits `System`, `Focus`, `Processes`, `Launcher`, `Notifier`, `AudioControl`, `Transport`, `Fs`. Convention for the template.

**P32. HID transport and hotplug manager (score 2 for this goal)**
- **Dir** `..\PCPanel-rs\crates\pcpanel-hid\src`: `transport\{mod,async_hid,fake}.rs`, `manager.rs`, `session.rs`, `queue.rs`.
- **LOC:** ~2,300. **Coupling: MEDIUM** (VID/PID, protocol). **Deps:** `async-hid =0.5.3`.
- **Existing crate:** async-hid covers I/O, not sessions and reconnect.
- **Maturity:** strong, 21/9/125. Only PCPanel-rs is likely to use it.

**P33. OS audio API (score 2 here)**
`..\PCPanel-rs\crates\pcpanel-audio` (~3,400 LOC, COM MTA thread actor, 24/4/90). Coupling LOW but domain-specific. Reusable bits: `backend\windows\com.rs` (apartment guard, about 100 lines). `cpal` does not cover session volumes.

**P34. Async and actor conventions (score 3)**
Owner task plus `mpsc` commands plus `watch` outputs (P8); `broadcast` with lag handling (`hub.rs`); `blocking()` that keeps the tracing span (`crates\pcpanel-daemon\src\engine\system.rs:78`); latest-wins replace queue (`crates\pcpanel-hid\src\queue.rs`). All under `..\PCPanel-rs`.

**P35. Test helpers (score 4)**
`crates\pcpanel-ipc\src\test_util.rs` (unique instance, raw line client, 295 lines), `daemon\config\test_fs.rs`, telemetry `in_memory()`, log capture (`logging.rs:141-200`), the self-cleaning `TestInstance` in `crates\pcpanel-daemon\tests\lifecycle.rs`, proptest round trips. All under `..\PCPanel-rs`. Coupling LOW to MEDIUM; ship them as `testing` features of the crates above.

**P36. MSI packaging template (score 4)**
- **Files** `..\PCPanel-rs\packaging\windows\main.wxs` (129), `crates\pcpanel-gui\Cargo.toml` `[package.metadata.packager]`.
- **Coupling: MEDIUM** (exe names and CLI verbs need templating).
- **Deps:** cargo-packager 0.11.8, which covers MSI generation; the custom template is the value.
- **Maturity:** 17/1/0 (path count includes the gui manifest). Encoded gotchas: stop the tray before the daemon; no `taskkill /T`; never launch the app from elevated msiexec; `Guid="*"` for extra binaries; do not rename the main binary (it derives the UpgradeCode); remove autostart on uninstall.

**Absent, so bealslib would start fresh.** Auto-update: candidates are `velopack` 1.2.161, `cargo-packager-updater` 0.2.3, `self_update` 1.4.0. Also i18n, global hotkeys (`global-hotkey`), elevation and service management, settings migration.

## Top 5 picks

1. **App runtime** (P9, P10, P11, plus P18's shutdown and console pieces): low coupling, hard-won Windows details, useful to every app.
2. **Local IPC** (P12, P13): transport is already generic; schema freshness testing comes with it.
3. **Safe config files** (P4, P5, P6, P7): small, generic, well-documented pieces with a fault-injecting fake.
4. **TOML editing** (P1, P2, then P3): highest unique value and no found equivalent, but needs more design work to generalise.
5. **Diagnostics** (P19, plus P21): check the unpublished OTLP file exporter dependency before committing to a public crate.

Also make a **project template** from Part A: mise, toolchain, lints, dev profiles, golden and schema tests, CLAUDE.md skeleton, MSI template. Add a release profile, CI and cargo-deny, which are missing here.

**Licensing.** The workspace is `GPL-3.0-only`. Moving code into a differently licensed library needs a deliberate relicense. Some code says it was ported from the original PCPanel (`key_combo.rs`, the HID queue), so check those before relicensing.

**Fix while extracting.** `docs\superpowers\specs\2026-12-03-codebase-review.md` and `plans\*-followups.md` (under `..\PCPanel-rs`) list open issues. Its critical and "important" items have fix commits; I did not re-verify each, or the minor ones.

**Not verified.** Library overlap claims without a version number are from my own knowledge, not checked.

## Workspace dependencies

Edition 2024, resolver 3, `rust-version = "1.100"`, toolchain `1.100.1` (profile default), license GPL-3.0-only.

```toml
[workspace.dependencies]
pcpanel-core = { path = "crates/pcpanel-core" }
pcpanel-hid = { path = "crates/pcpanel-hid" }
pcpanel-audio = { path = "crates/pcpanel-audio" }
pcpanel-ipc = { path = "crates/pcpanel-ipc" }
pcpanel-config = { path = "crates/pcpanel-config" }
pcpanel-overlay = { path = "crates/pcpanel-overlay" }
pcpanel-telemetry = { path = "crates/pcpanel-telemetry" }
async-hid = { version = "=0.5.3", default-features = false, features = ["tokio", "win32"] }
tokio = "1.54"
tokio-util = "0.7.20"
futures-lite = "2.6"
interprocess = { version = "2.4.9", features = ["tokio"] }
widestring = "1.2"
windows-registry = "0.100"
tracing = { version = "0.1.44", default-features = false, features = ["std"] }
tracing-subscriber = "0.3.23"
opentelemetry = { version = "0.33", default-features = false, features = ["trace", "metrics", "logs"] }
opentelemetry-appender-tracing = { version = "0.33", default-features = false }
opentelemetry-otlp-file = { git = "https://github.com/open-telemetry/opentelemetry-rust", rev = "070a73f40a42bbfd0c916bb37537d862ca69f731" }
opentelemetry_sdk = { version = "0.33", default-features = false, features = ["trace", "metrics", "logs"] }
tracing-opentelemetry = { version = "0.34", default-features = false, features = ["metrics"] }
syn = { version = "2", features = ["full"] }
thiserror = "2"
usage-rs = "7"
jiff = "1"
tracing-appender = "0.2"
windows = "0.62"
tray-icon = "0.28"
embed-resource = "3.0.12"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
postcard = { version = "1", default-features = false, features = ["use-std"] }
jsonrpsee = { version = "0.26", default-features = false }
schemars = "1.2"
jsonc-parser = { version = "0.34.0", features = ["cst"] }
toml_edit = "0.25.21"
notify = "9.0.0"
exmex = "0.21"
tera = { version = "2", default-features = false }
reqwest = { version = "0.13.5", default-features = false, features = ["rustls", "json", "form"] }
rosc = "0.11.4"
proptest = { version = "1.12", default-features = false, features = ["std"] }
tempfile = "3.27"
zip = { version = "9.9", default-features = false, features = ["deflate-flate2-zlib-rs"] }
strsim = "0.11"
directories = "6"
gpui-kit = { version = "0.11.0", features = ["gpui-fast"] }

[patch.crates-io]  # same git rev as above, until opentelemetry-otlp-file is published
opentelemetry, opentelemetry_sdk, opentelemetry-proto, opentelemetry-appender-tracing
```

(The last line is abbreviated; each entry is `{ git = "https://github.com/open-telemetry/opentelemetry-rust", rev = "070a73f40a42bbfd0c916bb37537d862ca69f731" }`.)

Declared outside the workspace table: `futures 0.3`, `rust-embed 8.14` (gui), `rusqlite 0.43` bundled and `notify-rust 4` (daemon), `resvg 0.46` (xtask).
