# Fixes found by the first switch: plan

Design: [the spec](../specs/2026-12-22-app-switch-fixes-design.md). Built natively, in order, in one worktree. Each
item: a test that fails, the fix, its docs and upgrade note, one commit.

- [x] 1 `off` keeps the spool with `keep_unsent`: `pipeline.rs`, `delivery/mod.rs`. Test: the table of `off`, `delivery`, `keep_unsent`.
- [x] 2 empty `data_dir`: `delivery/mod.rs`, `delivery/install.rs`. Test: a planted relative `spool` survives.
- [x] 3 count on the first `put`: `delivery/spool.rs`. Test: a hook counts folder reads.
- [x] 4 refused files make room: `Spool::put`. Test: every `keep_rejected` value; waiting files stay.
- [x] 5 `spool.rejected`, `spool.auth_failures`: `spool.rs`, `drain.rs`, `mod.rs`.
- [x] 6 half-full warning: `Spool::put`.
- [x] 7 `short_path`: `panic.rs`.
- [x] 8 `Telemetry::lost_files`: `pipeline.rs`.
- [x] 9 directives and `level_adds`: `readable.rs`.
- [x] 10 unit and live test: `delivery/mod.rs`, `delivery/drain.rs`, `CLAUDE.md`.
- [x] 11 variants edited in place: `patch/list.rs`, `patch/mod.rs`, `shape.rs`, `tuned.rs`, the derive. Test: `tests/edit_variants.rs`.
- [x] 12 `blocks`: `patch/layout.rs`, `patch/mod.rs`, the derive. Test: `tests/blocks.rs`.
- [x] 13 elevated holder: `beals-instance/src/lock.rs`, its docs, the follow-ups file.
- [x] 14 `ask` and `answer`: `beals-ipc/src/message.rs`.
- [x] Finish: `mise run test`, `mise run lint`, READMEs, follow-ups, upgrade notes, `graphify update .`.

## Review focus

- Two spools (processes) on one folder while one counts: the cap may be passed by what the other wrote, never by its own.
- A batch larger than `max_bytes`: refused, and no refused file is deleted for it.
- Two items with the same `match_by` value: neither is guessed at.
- A variant change in an inline list, and one whose tag is written in single quotes.
- A server that sends one byte at a time: the limit is for the whole request, not for each read.
