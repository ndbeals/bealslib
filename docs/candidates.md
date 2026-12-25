# bealslib: ranked extraction candidates

Source reports: [alt-tab](research/alt-tab.md), [PCPanel-rs](research/PCPanel-rs.md), [lghub-rs](research/lghub-rs.md).
Ranked by how many of the 3 apps have the pattern and how close the copies are.
Times are rough estimates for agent work, including review. "Canonical" = the copy to start from.

**Status (2026-12-24):** 1 to 12 are built; the crates and templates are named in the tables. The rest of this page is the research as it was written.

## Decide before copying code

- **License.** PCPanel-rs and lghub-rs are GPL-3.0-only; alt-tab declares none. Each repo has one git author. Recommendation: MIT OR Apache-2.0. (Decided: MIT.)
- **Platform.** All three are Windows-only in places today. A crate extracted as is will not build cross-platform.

## Tier 1: in all 3, low risk

| # | Candidate | Evidence | Canonical | Time |
|---|---|---|---|---|
| 1 | Repo template: toolchain, lints, dev profiles, mise, sccache, nextest, graphify, CLAUDE.md (**built:** `templates/rust`, `templates/ai-coding`) | All 3 | Merge | half day |
| 2 | Golden-file test helper (generated file is current, env var rewrites) (**built:** `beals-golden`) | All 3 | lghub-rs | 1-2 h |
| 3 | Safe config files: compare-and-swap write, watcher, backups, undo history, fake fs (**built:** `beals-files`) | Two near-identical copies; alt-tab has simpler versions | PCPanel-rs / lghub-rs | 1 day |
| 4 | App instance: paths, single-instance lock, daemon lifecycle, time-budgeted shutdown (**built:** `beals-instance`, `beals-daemon`) | lghub-rs contains PCPanel-rs's instance.rs plus 12 lines; lock and lifecycle are lghub-rs ahead; alt-tab uses its own mutex | lghub-rs | 1-2 days |

Template fixes: SCCACHE_CLIENT_SIDE differs (alt-tab "1", PCPanel-rs "0", lghub-rs "1" in mise.toml and "0" in .cargo/config.toml); graphify pinned only in lghub-rs; `.claude/` ignored but tracked (alt-tab, lghub-rs); no CI or cargo-deny anywhere.

## Tier 2: high value, needs a design choice

| # | Candidate | Choice to make | Canonical | Time |
|---|---|---|---|---|
| 5 | Comment-preserving TOML settings (**built:** `beals-config`) | PCPanel/lghub diff patcher vs alt-tab schemars-driven (validation + UI + docs). Recommend patcher first; whether they compose is unchecked | PCPanel-rs (merge), either for the patcher core | 3-5 days |
| 6 | IPC over per-user named pipe (**built:** `beals-ipc`) | jsonrpsee + tokio (2 apps) vs alt-tab rkyv, no tokio. Recommend jsonrpsee first | PCPanel-rs server/client | 2 days |
| 7 | Logging + telemetry (incl. alt-tab offline upload spool and server/ collector) (**built:** `beals-telemetry`, without the collector) | alt-tab and PCPanel-rs use OTLP files via a git-patched dependency; lghub-rs is plain tracing-appender | Compare at build time | 2-3 days |
| 8 | Windows helpers: process/window listing, foreground hook, priority/MMCSS, SID/elevation, session events, console attach (listing and hooks: all 3) (**built:** `beals-platform`) | none | lghub-rs | 1 day |

## Tier 3: later

| # | Candidate | Why later | Time |
|---|---|---|---|
| 9 | GUI kit: theming, settings shell, overlay window, screenshot/fake harness (**built:** `beals-gui`, `beals-widgets`; window placement: `beals-window-state`; without a fake harness) | three gpui-kit versions: alt-tab 0.12.0, PCPanel-rs 0.11.0, lghub-rs 1.1.0; all are to be on 1.1 | 1 week |
| 10 | Elevated autostart (Task Scheduler) (**built:** `beals-daemon`'s `Autostart`, `beals-platform`'s `run_elevated`) | alt-tab and lghub-rs only; for plain autostart use auto-launch | half day |
| 11 | Tray with supervision (give up after 3 crashes in 60 s; also alt-tab restart.rs) (**built:** `beals-daemon`'s `Supervisor` and `run_restarting`, `beals-platform`'s `MessageLoop`) | tray-icon covers the icon | 1 day |
| 12 | MSI template (**built:** `templates/msi`) | alt-tab and PCPanel-rs only | half day |

## Second look (2026-12-24)

The apps' code of that day against `main`. Paths are in the apps: `tavo` (called lghub-rs above), `PCPanel-rs`, `alt-tab`. Apart from
20, little is copied line for line: it is one design written in each app, so what bealslib gets is an interface that all of them can move to.

| # | What | Where it is today | Home |
|---|---|---|---|
| 13 | A broken map entry blocks saving a good one (**done**) | PCPanel-rs's follow-ups | `beals-config` |
| 14 | A daemon start while the old one stops (**done**) | tavo has a start lock | `beals-daemon` |
| 15 | A request over 1 MiB closes the connection (**done**) | both daemons | `beals-ipc` |
| 16 | Refusing links as administrator (**done**: `RealFs::refusing_links`, `links`) | `tavo-daemon/src/links.rs` | `beals-files` |
| 17 | GPUI crate list for gpui-kit 1.1 (**done**) | tavo's `Cargo.toml` | `templates/rust` |
| 18 | CI: fewer tools, lock file, formatting (**done**) | tavo's `test.yml` | `templates/rust-ci` |
| 19 | `Home::instance_dir` public (**done**) | alt-tab uses it | `beals-instance` |
| 20 | Config store for a daemon: several files, one undo history, a save of all or none (**done**: `beals-store`) | `tavo-daemon/src/config/`, `pcpanel-daemon/src/config/` (`mod`, `core`, `transaction`, `edit`); tavo's is ahead | `beals-config` or a new crate |
| 21 | A link to the daemon that reconnects, for windows and trays (**done**: `link::Link`) | `tavo-gui/src/session/ipc.rs`, `pcpanel-gui/src/session/ipc/`, both `session/client.rs` | `beals-ipc`, without GPUI |
| 22 | One window per instance, and raising it (**done**: `claim_window`) | `tavo-gui/src/process.rs` (the best one), `alt-tab-windows/src/settings_window.rs`, PCPanel-rs's `os/launch.rs` | `beals-ipc`, with a few lines in `beals-gui` |
| 23 | A state file that the program owns (**done**: `beals_files::StateFile`) | `tavo-daemon/src/state.rs`, `pcpanel-daemon/src/config/core.rs`, `alt-tab/src/store.rs` | `beals-files` |
| 24 | Helpers for tests and pictures of GPUI windows (**done**: `testing`) | each app's tests; here `beals-gui/src/settings/testing.rs` and both galleries, all private | `beals-gui`, feature `testing` |
| 25 | Applying, following and reloading a theme (**done**: `theme::start`) | `tavo-gui/src/theme/controller.rs`, `pcpanel-gui/src/theme/controller.rs`, `alt-tab-ui/src/theme.rs` | `beals-gui` |
| 26 | Release: version check, build, provenance, changelog (**done**: template `release`) | tavo's `.github/workflows/release.yml`, `package.yml`, `cliff.toml`, `mise-tasks/prepare-release` | a template |
| 27 | Event subscriptions and shared error codes (**done**: `send_events`, `rpc::codes`) | `tavo-daemon/src/rpc.rs`, `pcpanel-daemon/src/rpc/mod.rs`, both `ipc/src/types.rs` | `beals-ipc` |
| 28 | Bringing another app's window to the front; facts about monitors (**done**: `activate`, `monitors`) | `alt-tab-windows/src/activate.rs` (the best one), `pcpanel-daemon/src/os/windows.rs`, `os/displays.rs` | `beals-platform` |
| 29 | Version info, icon and manifest of an exe (**done**: `beals-build`) | tavo's four `build.rs` and `version.rc`; the others have no version info | a small build crate |
| 30 | Starting a program without admin rights from an elevated one (**done**: `start_unelevated`) | `tavo-daemon/src/tray.rs`; alt-tab's Settings needs it, with arguments | `beals-platform` |
| 31 | Reading telemetry files: DuckDB views, import, tasks (**done**: template `telemetry`) | `scripts/diagnostics.sql` in PCPanel-rs and alt-tab, `xtask/src/view.rs`, `import-run.ps1` | an optional template |
| 32 | Key recorder (**done**: `KeyRecorder`) | `pcpanel-gui/src/assignments/fields/key_recorder.rs` (the one to copy), alt-tab's `shortcuts.rs`. Key names stay in the apps: they are in users' files | `beals-widgets` |
| 33 | Smaller: dragging list items, an icon cache that frees its images, bundled theme files, random round trips from a `Shape`, low-level `SendInput` (**done**) | alt-tab, PCPanel-rs; tavo | `beals-gui`, `beals-config`, `beals-platform` |

Left out: a problem report as a zip without secrets (only PCPanel-rs has it), and what only one app needs.

## Skip

Error types (convention only), HID, OS audio, CEL rules engine, game scanner.

## Also considered (see the reports)

GUI session mirror with fake daemon, problem-report zip with redaction, key-combo parser and recorder.

## Drift check (PCPanel-rs vs lghub-rs, app names normalised)

- Identical: test_fs.rs, config win32.rs, patch trivia.rs, patch list.rs, node.rs
- One line swapped: diagnostic.rs
- lghub-rs is PCPanel-rs plus additions: instance.rs (+12), listener.rs (+45), ipc win32.rs (+74)
- Small two-way drift (lines only in PCPanel-rs / only in lghub-rs): history.rs 6/6, fs.rs 15/15, framing.rs 17/2, watch.rs 35/32
- Larger drift: lock.rs 17/66, lifecycle.rs 69/170, backup.rs 90/74
- Heavy drift (PCPanel-rs lines absent from lghub-rs): transport server.rs 362 of 816, client.rs 255 of 458, transaction.rs 263 of 621, merge.rs 669 of 1001
