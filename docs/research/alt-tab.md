# alt-tab: extraction report for bealslib

All paths are under `../alt-tab/`. LOC is the estimated reusable non-test part. "Tests" counts `#[test]` attributes in that file. "fix N" counts commits to the file whose subject looks like a fix or review change. Versions are from `Cargo.lock`. Crate alternatives not marked "checked" come from my own knowledge.

## Part A: repo configuration (meta)

**Workspace and toolchain**
- `../alt-tab/Cargo.toml`: `members=["crates/*"]`, resolver 3, edition 2024, `rust-version="1.100"`, `publish=false`. Crates inherit with `*.workspace = true`.
- `rust-toolchain.toml`: channel `1.100.1`, profile `default`. It is the only source of the Rust version. `mise.toml` sets `idiomatic_version_file_enable_tools=["rust"]` and never lists rust under `[tools]`.
- Crate split is along the OS boundary: `-core` (pure), `-platform` (traits and plain data), `-windows` (only OS types), `-ui` (GPUI views), and the app crate, generic over `Platform`.
- `exploration/` is a separate workspace for proofs of concept. `scratch/` is ignored.

**Lints**
- `unsafe_code="deny"`; clippy `all` at warn, priority -1.
- Shared crates use `#![forbid(unsafe_code)]`. A module needing unsafe opts in, with `// SAFETY:` on every block. Outside the OS crate it needs user approval, recorded in the comment.
- No `clippy.toml` or `rustfmt.toml`.

**Profiles (`Cargo.toml`)**
- Dev: `debug="line-tables-only"`, `panic="abort"`, deps at `opt-level=2, debug=false`.
- `opt-level=3` overrides for `gpui-pre`, `gpui-pre-platform`, `gpui-component`, `gpui-fast`, `gpui-fast-windows`, `gpui-kit`, `gpui-kit-assets`, `taffy`, `ttf-parser`.
- Release: only `panic="abort"`.

**Cargo config and caching**
- `.cargo/config.toml`: `rustc-wrapper="sccache"`, `SCCACHE_CLIENT_SIDE="1"`.
- The same values are repeated in `mise.toml` `[env]` and must be kept in sync.
- One `target/` per worktree; never a shared `CARGO_TARGET_DIR`. No linker config is committed.

**mise (`mise.toml`, `min_version 2026.11.12`)**
- Tools: cargo-nextest 0.9.152, cmake 4.5.1, sccache 0.20.0, uv 0.9.25, `pipx:graphifyy` latest, duckdb 2.0.1, otel-desktop-viewer 0.9.0, imagemagick 7.1.2-36, cargo-packager 0.11.8, bacon 3.26.0.
- bacon needs a per-platform `bin_path`, or mise puts every platform's binary on PATH.
- Tasks are plain cargo commands: `build check test fmt lint dev run release dist icon package:msi package:msi-newer package:check graph graph:rebuild graph:html view view:import report sql`.
- `release` and `dist` load a gitignored `.env.telemetry` with `_.file = { redact = true }`.

**Testing config**
- `.config/nextest.toml`: tests matching `live_` run in a group with `max-threads=1`. They are also `#[ignore]`.
- `test` uses `--no-tests=pass`.

**Codegen and freshness**
- No xtask.
- `crates/alt-tab/build.rs` embeds the icon (`embed-resource`, `app.rc`) and the git commit and dirty flag.
- The test `docs_list_every_setting` (`config/options.rs` tests) regenerates the tables in `docs/config.md` between markers when `UPDATE_CONFIG_DOCS=1`, and fails when they are stale. This is a good template.

**graphify and agent config**
- `.claude/settings.json`: PreToolUse `Bash|Grep` runs `graphify hook-guard search`; `Read|Glob` runs `hook-guard read`; SessionStart `compact` runs `hook-guard compact`; env `MCP_TOOL_TIMEOUT=900000`.
- `CLAUDE.md` holds "graph first" rules, the agent safety list (what agents may run), privacy rules, a follow-up file convention, `docs/superpowers/{specs,plans}`, worktree rules and "never push".
- `skills-lock.json` pins vendored Stitch skills. `.stitch/` holds UI designs.
- No git hooks.
- Gotchas:
  - `graphifyy = "latest"` breaks the repo's own "pin every tool" rule.
  - Bare `graphify` was not on PATH in bash here (I had to use the mise install path), and the hooks call it bare.
  - `.gitignore` lists `/.claude/`, yet `.claude/settings.json`, `CLAUDE.md` and the graphify skill are tracked.

**Packaging and versioning**
- `[package.metadata.packager]` in `crates/alt-tab/Cargo.toml` builds a per-machine WiX 3 MSI from a custom template, `packaging/windows/main.wxs`.
- `packaging/windows/newer.json` builds a 0.1.1 MSI for upgrade testing. It repeats the Cargo settings by hand, because `--config` replaces rather than merges.
- `scripts/msi-info.ps1` inspects an MSI. `scripts/test-install.ps1` tests install, upgrade, refused downgrade and uninstall, with cleanup.
- Cargo features `local-telemetry` (default) and `windowed` distinguish the dev build from the shipped one.
- Version comes from `workspace.package`. No release tooling.
- Secrets are ignored (`.env*`, certificates), and so are logs and dumps.

**Telemetry server (`server/`)**
- Docker Compose OTLP collector and OpenObserve, nginx with TLS, bearer token and rate limit, `gen-secrets.sh`, and dashboards loaded at start.
- It is a good template, and one backend could serve all three apps.

**Absent:** CI, cargo-deny, hakari, xtask, hot reload of code (only bacon watch), release automation. `CLAUDE.md` deliberately defers CI, deny and hooks.

## Part B: code patterns

### 1. TOML editing that preserves order and comments: PRESENT
- **What:** edits a `toml_edit` document in place. It keeps the header and per-item comments, BOM, CRLF and table interleaving across reorder, add and remove. Items the form can't represent stay as raw, read-only entries. It can append a `[[table]]` leaving earlier bytes untouched.
- **Files:** `crates/alt-tab-core/src/config/document.rs` L35-231 (parse, render), L233-285 (`add_label`), L287-323 (position renumbering), L425-450.
- **LOC:** about 250 generic.
- **Coupling:** MEDIUM. `Form`, `read` and `write` are shortcut-specific. It needs a trait `ArrayEntry { from_table, write_table, raw }`, a key name, and a defaults text. Option setting (L187-207) is already generic.
- **Crates:** toml_edit 0.25.21, toml 1.2.3.
- **Existing crate:** `toml_edit` does the low-level work. I know of no crate for the reorder and comment-ownership layer. confique (checked) generates templates and doesn't advertise in-place editing.
- **Maturity:** 19 tests, 9 commits. Gotchas: the first item's prefix splits into file header and own comment; implicit tables have no position; children of a split table get gathered.
- **Score:** 4.

### 2. Settings load, defaults, validation: PRESENT. Migration: ABSENT
**2a. Structs as schema (the strongest asset)**
- **What:** serde structs with `schemars` are the only definition of settings. Doc comments become descriptions, `range` and `length` become checks, and `x-group`, `x-icon`, `x-custom`, `x-wants` drive the UI. The same data validates field by field (a bad value falls back to its default with a readable problem), draws the settings pages and writes the docs tables.
- **Files:** `crates/alt-tab-core/src/config/options.rs` L157-190 (`Color`), L342-462 (`Section`, `Field`, `Kind`, `accepts`), L464-583 (schema walk), L596-678 (`read`, `reference`); `crates/alt-tab-ui/src/settings/options.rs` L19-153 (widgets).
- **LOC:** about 370 core plus 150 UI.
- **Coupling:** LOW to MEDIUM. Make `sections::<T>()`, `read::<T>()` and `reference::<T>()` generic. Turn the `Spacing` kind and `fix_widths` into custom-kind and cross-field hooks. The `-ms`/`-seconds` title rule is fine as is.
- **Crates:** schemars 1.2.3 (`preserve_order`), serde, serde_json, toml, regex, gpui-kit `component::setting`.
- **Existing crate:** confique 0.5.0 covers defaults, validation and templates, but not the UI mapping. Worth writing.
- **Maturity:** 15 tests plus UI tests. Gotchas: an enum with documented variants becomes `oneOf` and panics; numbers without `range` panic (a test enforces it); f32 defaults need noise removal.
- **Score:** 5.

**2b. Tolerant loader**
- **What:** never fails. It returns settings plus a list of problems, sets an `unreadable` flag, strips the BOM, rejects unknown keys by name and turns off conflicting entries.
- **Files:** `crates/alt-tab-core/src/config.rs` L73-113, L147-248.
- **LOC:** about 100 generic.
- **Coupling:** MEDIUM.
- **Maturity:** 20 tests, 17 commits. Fixes `2b0aec3` and `3d229d8` made an unreadable or misspelt config never enable telemetry (L88-104, L250-259).
- **Score:** 4.

**Migration:** there is no config version or migration (sweep found nothing). Binary formats only check a version and set the file aside or refuse.

### 3. Settings snapshots, hot reload, watching: PRESENT
**3a. File watcher**
- **What:** watches the parent folder, waits for quiet (200 ms), compares size and mtime, sends one message, retries if the folder is missing, and joins the thread on drop.
- **Files:** `crates/alt-tab-windows/src/watch.rs` L22-178; `crates/alt-tab-core/src/watch.rs` L6-16.
- **LOC:** about 180.
- **Coupling:** LOW (message type only; use a callback).
- **Crates:** windows 0.62.2.
- **Existing crate:** notify 9.0.0 with notify-debouncer-full 0.8.0 is the cross-platform answer. Keep the folder watch and stamp check on top of it.
- **Maturity:** 1 live filesystem test with sleeps, plus 2 core tests.
- **Score:** 3.

**3b. Apply-on-reload**
- **What:** keeps the old bindings if the file is unreadable, defers a reload while an operation is open, and pushes new values to each subsystem.
- **Files:** `crates/alt-tab-core/src/session.rs` L203-221 (`Reload`); `crates/alt-tab/src/app.rs` L552-593.
- **LOC:** 20 reusable.
- **Coupling:** HIGH for the apply function.
- **Maturity:** app tests. Known gap: two queued reloads can pair old and new data (follow-up, L565).
- **Score:** 2.

**3c. Editor model with dirty state**
- **What:** holds unsaved edits as a diff over the file, counts changes, reverts, refuses to save if the file changed on disk unless told to overwrite, and re-reads after saving.
- **Files:** `crates/alt-tab-core/src/settings/model.rs` L35-44, L127-214, L243-247, L337-368. Dialogs: `crates/alt-tab-ui/src/settings/view.rs` L729-832 (Reload/Overwrite/Cancel; Save/Discard/Cancel).
- **LOC:** about 200.
- **Coupling:** MEDIUM. The options part is generic; the entry list and rule history are not.
- **Maturity:** 22 tests.
- **Score:** 4.

### 4. Atomic writes and config/data directories: PRESENT
- **What:** `config::save` creates the folder, writes a temp file, `sync_all`, renames (`crates/alt-tab-core/src/config.rs` L161-173). `Dirs { config, data, logs }` maps to `%APPDATA%\app` and `%LOCALAPPDATA%\app[\logs]` (`crates/alt-tab-platform/src/types.rs` L79-84; `crates/alt-tab-windows/src/platform.rs` L80-110).
- **LOC:** about 30.
- **Coupling:** LOW (app name).
- **Existing crate:** atomic-write-file 0.3.1 or tempfile's `persist`; etcetera 0.11.0 or directories for paths. Don't write your own beyond a thin wrapper.
- **Maturity:** gotchas: fixed `.toml.tmp` name (concurrent saves collide), a failed rename leaves it behind, and `install_id` writes non-atomically (a garbled file is regenerated).
- **Score:** 2.

**Extra: crash-safe mmap store (rkyv, two slots)**
- **What:** edits go into the inactive slot, then one byte flips. It has a magic and version header, a file lock, damaged-file quarantine (`.bin.bad`), growth by rewrite-and-rename and an in-memory fallback.
- **Files:** `crates/alt-tab/src/store.rs` L22-235; `crates/alt-tab-core/src/labels.rs` L127-213.
- **LOC:** about 250.
- **Coupling:** MEDIUM; needs `Store<T: Archive + Serialize>`.
- **Crates:** memmap2 0.9.12, rkyv 0.8.18.
- **Existing crate:** redb is the usual alternative.
- **Maturity:** 6+6 tests. Uses two user-approved `unsafe` blocks. `compiler_fence` alone does not guarantee power-loss durability.
- **Score:** 2.

### 5. IPC: PRESENT
- **What:** request/response over a named pipe: u32 length frame with size caps, a 16-byte magic and version header, rkyv body. The pipe name includes the session id and its DACL allows only this user and SYSTEM. One thread per client, 1 s answer timeout, client timeout via a helper thread. A version mismatch yields "restart the app".
- **Files:** `crates/alt-tab-windows/src/rpc.rs` L26-169; `crates/alt-tab-core/src/rpc.rs` L9-78; client use in `crates/alt-tab/src/settings.rs` L218-229.
- **LOC:** about 220.
- **Coupling:** LOW for transport and header. Needs generics over `Request`/`Response`, magic, version and pipe name.
- **Crates:** interprocess 2.4.11, rkyv 0.8.18, widestring 1.2.1, windows.
- **Existing crate:** interprocess covers the socket only. I know of no small crate with this exact framing, versioning and ACL.
- **Maturity:** 2+2 tests and a `live_rpc_answers` test; 1 commit, never run by hand. Gotchas: `VERSION` must be bumped manually; a hung server leaks the client thread; the SID must never be logged.
- **Score:** 5.

### 6. Single instance: PRESENT
- **What:** `Local\app-name` mutex `claim` and `is_running` (access-denied counts as running, since an admin copy owns it). A second launch opens Settings or brings it forward, matching window title and exe name.
- **Files:** `crates/alt-tab-windows/src/platform.rs` L62-78, L112-123, L198-206; `settings_window.rs` L19-77; `crates/alt-tab/src/main.rs` L189-211.
- **LOC:** about 100.
- **Coupling:** LOW (names, exe name, title).
- **Existing crate:** single-instance 0.3.3 is stale (2021) and lacks the access-denied and bring-forward handling.
- **Maturity:** 8 arg tests in `main.rs`.
- **Score:** 4.

### 7. Autostart: PRESENT
- **What:** generates Task Scheduler XML (UTF-16LE) for a logon task and a trigger-less "start" task, group Users with `HighestAvailable`, and runs `%SystemRoot%\System32\schtasks.exe`. Checks elevation, uses `create_new` temp files, hidden console. The `autostart` setting makes the logon launch quit.
- **Files:** `crates/alt-tab-windows/src/tasks.rs` L13-227; `crates/alt-tab/src/main.rs` L104-114, L141-154, L189-198.
- **LOC:** about 220.
- **Coupling:** LOW (task names, description, args, priority, run level).
- **Existing crate:** auto-launch 0.6.1 (checked README) writes Windows `Run` registry keys, with no elevated task. It covers non-elevated apps, including macOS and Linux. Write only the elevated-task path.
- **Maturity:** 8 tests; fix `cfe691d` (parallel instances, rollback, safe temp file). The install test is not yet run.
- **Score:** 4.

### 8. Tray icon: PRESENT
- **What:** `Shell_NotifyIcon` v4 with `TaskbarCreated` re-add, tooltip status, popup menu; the window procedure only enqueues.
- **Files:** `crates/alt-tab-windows/src/tray.rs` L33-219; trait at `crates/alt-tab-platform/src/lib.rs` L168-181; tooltip at `session.rs` L191-201.
- **LOC:** about 200.
- **Coupling:** MEDIUM (fixed menu enum; needs a menu spec and generic command type).
- **Existing crate:** tray-icon 0.28.0 with muda (checked README: needs an event loop on the thread; Linux uses GTK or KSNI). It is very likely better for a cross-platform library. I did not check it against GPUI's loop or `TaskbarCreated` handling.
- **Maturity:** no tests, 1 commit, not run by hand. Gotcha: after a crash the dead icon lingers.
- **Score:** 2.

### 9. Logging and tracing: PRESENT
- **What:** one `log::start(mode, delivery)` sets up `tracing` to console, a readable file and OTLP JSON lines (traces, metrics, logs) in a folder per run, with daily rollover. Writes happen on separate threads. It has a metrics-only target, a console-only target for user text, own-crate filtering, custom histogram buckets, and flush on quit, logoff, Ctrl+C and panic.
- **Files:** `crates/alt-tab/src/log.rs` L42-492; `daily.rs` L11-88; `metrics.rs` L9-81.
- **LOC:** about 450.
- **Coupling:** MEDIUM. It needs app name, target prefix, env var names, resource attributes and a small trait (`dirs`, `local_time`, `os_build`, `on_console_close`).
- **Crates:** tracing 0.1.44, tracing-subscriber 0.3.23, tracing-opentelemetry 0.34.0, opentelemetry and sdk 0.33.1, opentelemetry-appender-tracing, opentelemetry-otlp-file 0.33.1 (git rev `070a73f`).
- **Existing crate:** tracing-appender 0.2.5 or file-rotate 0.9.0 cover rotation only. The assembly is worth owning.
- **Maturity:** 14+2 tests. Gotchas:
  - Selecting text in a Windows console blocks writers.
  - An `Option` layer set to `None` disables all levels (L329-340).
  - GPUI exits on `WM_ENDSESSION` before post-`run` code runs (L215-228).
  - The SDK's internal-logs feature spams on failed exports.
- **Publishing blocker:** the git dependency and `[patch.crates-io]` mean a crate built on this cannot go to crates.io until `opentelemetry-otlp-file` is released, and consumers need the same patch.
- **Score:** 5.

### 10. Crash, panic, telemetry: PRESENT
**10a. Restart supervisor**
- **What:** a parent process re-runs itself with `--child`, restarting on NTSTATUS crash codes, and gives up after 3 crashes in 60 s. The panic hook logs only a shortened location, flushes, then aborts.
- **Files:** `crates/alt-tab-core/src/restart.rs` L12-59; `main.rs` L213-216; `log.rs` L159-167, L368-384.
- **LOC:** about 80.
- **Coupling:** LOW.
- **Existing crate:** none I know of does this small job. human-panic is different.
- **Maturity:** 3 tests, designed in docs. Windows-only semantics: on Unix a signal death gives `code()==None`, which becomes -1 and counts as a crash, and Ctrl+C detection is Windows-specific. It needs a cfg split. The parent records nothing.
- **Score:** 4.

**10b. Telemetry spool and delivery**
- **What:** each batch is one file (tmp then rename). A background drain posts oldest first, paced, with exponential backoff, and moves refused files to `rejected/`. The endpoint and token are baked in with `option_env!` and must be https. Opt-out is honored if unreadable or misspelt. There is a random install ID and a first-run notice. `Debug` is hand-written to hide the token; `max_redirects(0)`.
- **Files:** `crates/alt-tab/src/spool.rs` L17-219; `deliver.rs` L9-97, L104-238; `delivery.rs` L15-100; `install.rs` L14-35; consent at `config.rs` L88-104; notice at `shell.rs` L180-200.
- **LOC:** about 500.
- **Coupling:** LOW (spool and drain already have a `Sender` trait; parameterize env names, pace and limits).
- **Crates:** ureq 3.5.2 (rustls), uuid 1.29.3.
- **Existing crate:** the OTel OTLP HTTP exporter lacks an on-disk offline queue. Worth owning.
- **Maturity:** 10+11+4+4 tests, never run against a live server here. Known issues (follow-ups):
  - No fsync in `put`.
  - A failed `done` re-sends duplicates.
  - The `reported` flag never resets.
  - No spool size cap (warns at 500 MB).
  - First-run `install_id` can race between the two processes.
- **Score:** 5.

### 11. Error types: PRESENT, minimal
- `Error(String)` with `From` impls (`crates/alt-tab-platform/src/types.rs` L144-165). Small typed enums elsewhere (`SaveError`, `rpc::Error`, `EditError`). `Result<_, String>` in the app. No thiserror or anyhow.
- **Score:** 1. Nothing to extract.

### 12. Auto-update: ABSENT. Version info: PRESENT
- **What:** `build.rs` exports `*_COMMIT` and `*_DIRTY`, with correct `rerun-if-changed` for HEAD, branch ref, index and packed-refs. It works in worktrees and converts MSYS paths.
- **Files:** `crates/alt-tab/build.rs` L3-63.
- **LOC:** 55.
- **Coupling:** LOW (env prefix, paths).
- **Existing crate:** vergen or shadow-rs cover this. For updates, velopack 1.2.161 or self_update 1.4.0.
- **Maturity:** fixes `0df4889` and `2e5abb1`. `dirty` is approximate.
- **Score:** 2.

### 13. GUI scaffolding: PRESENT. i18n: ABSENT
**13a. Theming**
- **What:** embeds theme JSONs and fonts, registers them, applies theme with configured radius and fonts, falls back to a default, WCAG contrast helper, picker data.
- **Files:** `crates/alt-tab-ui/src/theme.rs` L10-210; `themes/*.json`, `fonts/`; picker `settings/appearance.rs` (about 215).
- **LOC:** about 450 plus assets.
- **Coupling:** LOW (default theme name, look struct).
- **Crates:** gpui-kit 0.12.0, gpui-component 0.12.0.
- **Existing crate:** gpui-component has `ThemeRegistry`; the bundle and apply layer are not covered. Check theme and font licences before redistributing.
- **Maturity:** 2 tests; fix `37d35cb` (unreadable status colours).
- **Score:** 4.

**13b. Settings window shell**
- **What:** title bar, sidebar pages (custom plus schema pages), footer with unsaved count, Revert, Save and problem line, Ctrl+S, pinned preview, "page was actually seen" callback. It runs as its own process.
- **Files:** `crates/alt-tab-ui/src/settings/shell.rs` L45-385; `crates/alt-tab/src/settings.rs` L46-193.
- **LOC:** about 350.
- **Coupling:** MEDIUM. Needs a `custom_pages` registry, a preview slot and a title and icon.
- **Maturity:** UI tests, 16 commits, fix 5. Gotchas:
  - Overlaid footers need `.block_mouse_except_scroll()`, or a click reaches the card underneath.
  - Never call `activate_window()`.
  - Notifying during draw is ignored (use `window.defer`).
  - A non-default keyboard icon needs `AllAssets`.
- **Score:** 5.

**13c. No-activate overlay window**
- **What:** adopts a GPUI window: `WS_EX_NOACTIVATE`, subclass for `MA_NOACTIVATE` and `WM_NCCALCSIZE`, border and rounded corners, DPI helpers. Surface calls stay outside GPUI updates.
- **Files:** `crates/alt-tab-windows/src/surface.rs` L41-75, L305-405; contract at `platform/src/lib.rs` L183-209; `crates/alt-tab/src/overlay.rs`.
- **LOC:** about 130.
- **Coupling:** LOW.
- **Existing crate:** none known.
- **Maturity:** 3 tests. The source comment at about L320 says "from PCPanel's overlay", so this is already copied between the apps.
- **Score:** 5.

**13d. Undo/redo**
- `History` (`crates/alt-tab-core/src/rules/edit.rs` L331-375), about 45 LOC, coupled only to `RuleTree`; make it `History<T>`. Tested.
- **Score:** 2.

**i18n:** ABSENT. The only "fluent" hits are GPUI's `FluentBuilder`.

### 14. Global hotkeys and input hooks: PRESENT
- **What:** `WH_KEYBOARD_LL` on its own MMCSS-priority thread. The callback runs a pure state machine, decides what to swallow and posts encoded events. It tags injected input, swallows repeats and releases of swallowed keys, holds changes until the operation ends, and detects a stalled main thread. Chord parsing and display with serde and JsonSchema.
- **Files:** `crates/alt-tab-windows/src/hook.rs` L39-445; `activate.rs` L30-73 (mask key); `crates/alt-tab-core/src/keys.rs` L13-471; `session.rs` L226-289 (late events, `Backlog`); `stats.rs` L6-77 (atomic latency histogram).
- **LOC:** about 850.
- **Coupling:** MEDIUM for chord and `Key` types (LOW), HIGH for the hold-modifier switching machine.
- **Crates:** windows 0.62.2.
- **Existing crate:** global-hotkey 0.11.0 covers plain chords, not swallow and hold semantics. Extract `Chord` parsing and the hook-thread skeleton. Key mapping assumes a US layout for backtick and lacks most punctuation.
- **Maturity:** 18+4 tests; passed a manual run.
- **Score:** 3.

### 15. Platform abstraction: PRESENT
- **What:** one `Platform` trait with associated types (RAII handles for tray, watcher, instance, server), plain data types, one crate per OS, `type Os` chosen under cfg, generic app, fake implementation for tests.
- **Files:** `crates/alt-tab-platform/src/lib.rs` L28-209; `crates/alt-tab/src/main.rs` L15-16; `platform.rs` L84-375.
- **LOC:** 210 (trait).
- **Coupling:** HIGH as written (about 45 app-specific methods). Split into small shared traits (`Paths`, `Instance`, `Autostart`, `Tray`, `Ipc`, `Watch`, `ProcessStats`) that each app composes.
- **Maturity:** only Windows implements it, so portability is unproven.
- **Score:** 4 as a design template.

**Performance helpers**
- `raise_priority` (process, thread and GPU priority, EcoQoS opt-out, working-set floor) at `platform.rs` L134-196.
- `make_thread_urgent` (MMCSS) at `crates/alt-tab-windows/src/lib.rs` L70-92.
- Process stats at `process.rs` L16-81.
- About 170 LOC, coupling LOW (working-set size). No crate I know covers the set.
- **Score:** 3.

### 16. Window, process, icon access: PRESENT. HID: ABSENT
- **Window list:** enumeration, cloaked check, virtual desktops, owner path, process start time, AppUserModelID (`windows.rs` L39-337); event-driven cache thread (`list/thread.rs`, 479 LOC, plus `list/model.rs`); undocumented Explorer COM (`shell.rs`). Coupling HIGH. Extract only the small helpers (L260-313).
- **Icons:** `WM_GETICON` with time budget, class icon, `ExtractIconExW`, default icon, WIC to straight BGRA (`icons.rs` L27-116); LRU-less exe cache (`crates/alt-tab-core/src/icon_cache.rs` L12-53); GPUI conversion (`crates/alt-tab/src/icons.rs` L14-61). About 230 LOC, coupling LOW.
- **Existing crate:** windows-icons 0.4.0 does basic extraction, without the budget or hung-window handling.
- **Maturity:** 1+3+2 tests.
- **Score:** 3.

### 17. Threading and message model: PRESENT
- **What:** no tokio. OS threads feed one `futures` unbounded channel; a single GPUI task handles messages strictly in order (`session.rs` L237-243). Window procedures and callbacks only enqueue (`inbox.rs` L31-107). Timers are GPUI tasks, cancelled by dropping. Logging and telemetry have their own threads with `std::mpsc`. Threads stop on drop.
- **LOC:** about 120.
- **Coupling:** LOW (make message type and window message generic).
- **Maturity:** app tests; the "events never nest" rule is documented.
- **Score:** 3.

### 18. Test harnesses: PRESENT
- **Fake platform** recording calls: `crates/alt-tab/src/fake.rs` (384 LOC, HIGH coupling), with the `Running` app driver at `app.rs` L991+ (35 tests).
- **GPUI UI tests:** `open()` with temp config and window (`settings/view.rs` L1314-1414), `.test_support()` IDs, `w.find`, `simulate_click` (`shell.rs` L387+).
- **Screenshot modes** agents can run without taking focus or showing private data: `crates/alt-tab/src/screenshot.rs` L28-117, `settings.rs` L195-216, L275-335; `screen.rs` L34-208. About 350 LOC, coupling MEDIUM (scene setup as a callback).
- **Conventions:** `live_` tests are ignored and serial; "include a control that should fail".
- **Duplication:** many modules hand-roll temp-dir-with-pid helpers; `tempfile` covers that.
- **Existing crate:** GPUI's test support covers windows; I know of none for the no-focus capture.
- **Score:** 4.

### 19. Installer and elevation: PRESENT. Service management: ABSENT
- **What:** MSI custom actions that stop the app (`taskkill`), register tasks deferred as system with rollback, keep them across upgrades, and start the app through its task. `--register-task` and `--unregister-task` are exe subcommands. `windows_subsystem="windows"` sits behind a feature.
- **Files:** `packaging/windows/main.wxs` L36-130; `tasks.rs` L145-227; `main.rs` L2-3, L141-154; `scripts/test-install.ps1`, `msi-info.ps1`.
- **LOC:** about 100 WXS delta plus 170 script.
- **Coupling:** LOW (names, exe, task names); a template rather than a crate.
- **Existing crate:** cargo-packager 0.11.8 builds the MSI; the actions are custom.
- **Maturity:** fixes `cfe691d` and `9e2518c` (Start menu shortcut keyed under HKCU for ICE checks). Unsigned, install test not yet run, and elevation hardening pending.
- **Score:** 4.

### Not worth extracting
The CEL rules engine and visual editors (`rules/`, `settings/simple*`, `diagram*`), the switcher layout and selection code, the focus catcher and Explorer COM. These are domain code.

## Constraints for bealslib
- `gpui-kit =0.12.0` (features `gpui-fast`) is pinned exactly. Any shared GUI crate forces one GPUI version on all three apps.
- The OTel git patch blocks publishing (see 9).
- Much of the Windows shell code has never been run by hand (the settings, tray and reload steps, and the installer), so unit tests are its main evidence.

## Top 5 picks
1. **Schema-driven settings** (2a, with 1, 2b, 3c): struct to validation, UI, docs and comment-preserving save. Best in the repo.
2. **Telemetry and logging** (9 and 10b): tested and privacy-aware; ship the `server/` stack as a template with it.
3. **Windows app shell** (6, 7, 10a, 19, plus IPC 5): single instance, elevated autostart, crash restart, secured pipe and MSI actions. Use tray-icon rather than porting the tray.
4. **GPUI kit** (13a-c, 18): theming, settings shell, no-activate overlay, screenshot and UI test harness.
5. **Repo template** (Part A): toolchain, lints, profiles, mise, sccache, nextest group, docs-freshness test, `CLAUDE.md` and graphify hooks.

## Workspace dependencies and toolchain

Edition 2024, resolver 3, `rust-version = "1.100"`, toolchain channel `1.100.1` (profile `default`).

```toml
[workspace.dependencies]
cel = { version = "=0.16.1", default-features = false, features = ["regex"] }
embed-resource = "3"
futures = "0.3"
gpui-kit = { version = "=0.12.0", features = ["gpui-fast"] }
image = { version = "0.25", default-features = false, features = ["png"] }
interprocess = "2.4"
memmap2 = "0.9"
opentelemetry = { version = "0.33", default-features = false, features = ["trace", "metrics", "logs"] }
opentelemetry-appender-tracing = { version = "0.33", default-features = false }
opentelemetry-otlp-file = { git = "https://github.com/open-telemetry/opentelemetry-rust", rev = "070a73f40a42bbfd0c916bb37537d862ca69f731", default-features = false, features = ["trace", "metrics", "logs"] }
opentelemetry_sdk = { version = "0.33", default-features = false, features = ["trace", "metrics", "logs"] }
raw-window-handle = "0.6"
regex = "1"
rkyv = "0.8"
schemars = { version = "1", features = ["preserve_order"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
toml = "1"
toml_edit = "0.25"
tracing = "0.1"
tracing-opentelemetry = { version = "0.34", default-features = false, features = ["metrics"] }
tracing-subscriber = { version = "0.3", default-features = false, features = ["registry", "fmt", "env-filter", "std"] }
ureq = { version = "3", default-features = false, features = ["rustls"] }
uuid = { version = "1", default-features = false, features = ["v4"] }
widestring = "1"
windows-core = "0.62"
windows = { version = "0.62", features = [
  "Wdk_Graphics_Direct3D", "Wdk_System_SystemServices", "Win32_Foundation", "Win32_Graphics_Dwm",
  "Win32_Graphics_Gdi", "Win32_Graphics_Imaging", "Win32_Security", "Win32_Security_Authorization",
  "Win32_Storage_EnhancedStorage", "Win32_Storage_FileSystem", "Win32_System_Com",
  "Win32_System_Com_StructuredStorage", "Win32_System_Console", "Win32_System_Diagnostics_ToolHelp",
  "Win32_System_LibraryLoader", "Win32_System_Memory", "Win32_System_Performance",
  "Win32_System_ProcessStatus", "Win32_System_Registry", "Win32_System_RemoteDesktop",
  "Win32_System_SystemInformation", "Win32_System_Threading", "Win32_System_Variant",
  "Win32_UI_Accessibility", "Win32_UI_HiDpi", "Win32_UI_Input_KeyboardAndMouse", "Win32_UI_Shell",
  "Win32_UI_Shell_Common", "Win32_UI_Shell_PropertiesSystem", "Win32_UI_WindowsAndMessaging",
] }

[patch.crates-io]  # all four: git = opentelemetry-rust, rev = 070a73f40a42bbfd0c916bb37537d862ca69f731
opentelemetry, opentelemetry_sdk, opentelemetry-proto, opentelemetry-appender-tracing
```

The `[patch.crates-io]` block above is abbreviated; each of the four entries is its own `name = { git = "https://github.com/open-telemetry/opentelemetry-rust", rev = "070a73f40a42bbfd0c916bb37537d862ca69f731" }` line.
