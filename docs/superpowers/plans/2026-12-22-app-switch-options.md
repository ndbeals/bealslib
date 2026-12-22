# Plan: options that let an app switch

Spec: [the design](../specs/2026-12-22-app-switch-options-design.md). One commit per crate, tests first,
README and doc comments in the same commit.

1. **beals-instance:** `WindowsLayout`, `App::windows_layout`; tests for both folders, named instances,
   the `--config-dir` guard and `Home::at`. README line on per-session lock stems.
2. **beals-files:** `Timing` and `Quiet::new` in `watch.rs`; `file_watch.rs` with the decisions, the thread
   and the async layer. `futures-lite` as a dev-dependency.
3. **beals-platform:** `kept.rs` (when to make the object again), `FactsReader` in `list.rs`.
4. **beals-telemetry:** `run.rs` (run folders and their pruning), then `options.rs`, `daily.rs`, `pipeline.rs`,
   `readable.rs`, `delivery/`.
5. **beals-config:** `TableShape::tag_after`, the order in `patch/layout.rs`, the derive, a `compile_fail` case.
6. **Docs:** follow-ups, upgrade notes.
7. **Check:** `mise run test` and `mise run lint` once; clippy for Windows with the `gnullvm` target;
   `graphify update .`; merge to `main` and push.
