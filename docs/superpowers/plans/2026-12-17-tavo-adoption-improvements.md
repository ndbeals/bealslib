# Tavo adoption improvements Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the gaps tavo found while adopting bealslib, so it can delete its workarounds.

**Architecture:** Small additions to `beals-daemon`, `beals-config` and `beals-ipc`, each where the
behaviour already lives. One breaking change: the `Daemon` trait.

**Tech Stack:** Rust 2024, tokio, toml_edit, jsonrpsee, trybuild.

**Spec:** `../specs/2026-12-17-tavo-adoption-improvements-design.md`

## Global Constraints

- Tavo is not changed. Nothing is pushed or released. No new dependencies.
- The plan deadline never passes `LOGOFF_LIMIT` (4.5 s).
- Only relative paths in committed files. Tests never log off, sleep or lock the PC.

## Review Focus

- A fast first stage: the final stage gets the time it left (Task 1).
- Several parallel `rest_of_limit` stages, all running to the limit (Task 1).
- A log-off that arrives while the daemon is already stopping, or after it finished (Task 2).
- A CRLF file, and one with a byte order mark, without a final newline (Task 4).
- `calls_per_connection` of 0 must not hang the connection (Task 7).

## Tasks

Each: write the tests, see them fail, implement, see them pass, commit.

### Task 1: `rest_of_limit`

**Files:** `crates/beals-daemon/src/plan/{mod,check}.rs`, `tests/plan_fail/after_rest.rs` (+ `.stderr`)

**Produces:** `Shape.rest: bool`; `Plan::new(shapes, limit, futures)`; macro syntax
`name (max, rest_of_limit, after [..], needs [..])`.

- [x] Tests (paused clock): a final stage of `ms(500)` guaranteed runs 3 s after a fast first stage
  and ends `Ok`; two parallel ones that never end both time out at exactly `limit`, counted from the
  start; `limit: secs(4)` is kept when the first stage uses all its max.
- [x] Compile-fail test: a stage after a `rest_of_limit` one gives
  "shutdown stage store comes after rest, which takes the rest of the limit".
- [x] A stage's time is `max`, or for `rest` stages `max(max, start + min(limit, LOGOFF_LIMIT) - now)`.

### Task 2: `request_holding` and `finished`

**Files:** `crates/beals-daemon/src/shutdown.rs`

**Produces:** `Shutdown::request_holding(&self, reason: R, hold: impl Send + 'static)`,
`Shutdown::finished(&self)`.

- [x] Tests: the hold outlives a 200 ms stop plan and drops at `finished`; a hold added while already
  stopping is kept too, with the first reason; one added after `finished` drops at once.

### Task 3: `ensure_compatible` returns the reply

**Files:** `crates/beals-daemon/src/client.rs`, `tests/lifecycle.rs`, `crates/beals-ipc/src/rpc/{daemon,mod}.rs`

**Produces:** `Daemon::Info`, `async fn info(&self, &Client) -> Result<Info, Error>`,
`fn protocol_of(info: &Info) -> &str`; `ensure_compatible(..) -> Result<D::Info, CompatError<D::Error>>`;
`beals_ipc::rpc::DaemonInfo { protocol_version: String }`.

- [x] Test: `ensure_compatible` hands back a struct with a field beside the version.

### Task 4: the final newline

**Files:** `crates/beals-config/src/patch/mod.rs` (`restore_endings`), `tests/{patching,cli_rules}.rs`

- [x] Tests: LF, CRLF, mixed and byte order mark texts without a final newline, changed, still have
  none; a new file ends with one.

### Task 5: `ConfigFile::PROGRAM`

**Files:** `crates/beals-config/src/file.rs`

- [x] Test: `const PROGRAM: &str = "MyApp"` gives "this file is from a newer version of MyApp: …";
  without it, "the program".

### Task 6: `string_type!`

**Files:** `crates/beals-config/src/file_type.rs`, `tests/foreign.rs`, `tests/app-core/src/lib.rs`

**Produces:** `string_type!(Type in Marker, check: StrCheck, parse: impl FnOnce(&str) -> Option<Type>)`;
`in Marker` is optional.

- [x] Test: a foreign id type reads, writes, and reports the check's rule for a string its parser refuses.

### Task 7: `Hooks::calls_per_connection`

**Files:** `crates/beals-ipc/src/rpc/server.rs`

**Produces:** `fn calls_per_connection(&self) -> usize` (default 16; 0 counts as 1).

- [x] Tests: with 1, and with 0, a quick call sent after a slow one is answered after it.

### Task 8: docs and the full check

- [x] READMEs of `beals-daemon`, `beals-config`, `beals-ipc`, `beals-platform`: the new API, log-off
  needs `Ending`, `windows` 0.101, current tag in the examples.
- [x] `mise run lint`, `mise run test`, `mise run build`. (`graphify update .` runs on `main` after the merge.)

## Not verified

- No real log-off, shutdown or sleep was run: the holds are tested with stand-ins.
- Tavo was not built against this branch.
