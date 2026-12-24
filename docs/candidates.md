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
