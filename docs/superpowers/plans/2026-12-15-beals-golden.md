# beals-golden Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A dev-dependency crate, `crates/beals-golden`, with `check` (a whole generated file is current) and `check_region` (the text between two markers is current). Setting an env var rewrites the file instead of failing.

**Architecture:** One file, `src/lib.rs`, with no dependencies. Each public function reads its env var and calls a private twin that takes `update: bool`, so the tests never set process env vars (that races under parallel tests).

**Tech Stack:** Rust (toolchain from `rust-toolchain.toml`), dev: `tempfile` (already in `[workspace.dependencies]`). Tests run with nextest.

**Spec:** `docs/superpowers/specs/2026-12-15-beals-golden-design.md`

**Sources (read-only):** `../lghub-rs/crates/lghub-ipc/src/schema.rs:418-435` (canonical, whole file), `../alt-tab/crates/alt-tab-core/src/config/options.rs:937-960` (region).

## Global Constraints

- No dependencies. Dev-dependency `tempfile` only.
- `Cargo.toml` follows `crates/beals-files/Cargo.toml`: `*.workspace = true` for version, edition, rust-version and license, `publish = false` with its comment, and `[lints] workspace = true`.
- Don't edit the root `Cargo.toml` (`members = ["crates/*"]` already includes the crate), `mise.toml` or `CLAUDE.md`. `Cargo.lock` gains the new crate when you build; commit that change.
- The env var counts as set at any value: `std::env::var_os(var).is_some()`.
- Files are read with CRLF turned into LF, and written exactly as `fresh`. Nothing is written when the content already matches.
- A missing file reads as empty. A missing marker always panics.
- Every panic message contains the path. A stale-file panic also contains the 1-based line number and `run with {var}=1 to rewrite it`.
- Work in a worktree (CLAUDE.md, "Docs and worktrees").

## Review Focus

1. A Windows checkout with `core.autocrlf` has CRLF on disk while `fresh` is LF. The check must pass and must not rewrite the file (Task 1, `crlf_on_disk_is_current`).
2. The first rewrite of a new golden file in a fixtures folder that doesn't exist yet. Its parent folders are created (Task 1, `update_creates_parent_folders`).
3. Files that differ only by a trailing newline. The message still names a line, and `(end of file)` stands in for the missing one (Task 1, `missing_trailing_newline_names_the_line`).
4. The end marker appears before the start marker. Only an end marker after the start marker counts, so this panics as a missing marker (Task 2, `end_before_start_is_missing`).
5. A rewritten region keeps the bytes outside it, including the markers themselves (Task 2, `region_update_keeps_the_rest`).

## File structure

```
crates/beals-golden/
  Cargo.toml
  src/lib.rs     crate docs, check, check_region, private twins, line diff, unit tests
```

---

### Task 1: Crate and `check`

**Files:**
- Create: `crates/beals-golden/Cargo.toml`, `crates/beals-golden/src/lib.rs`

**Interfaces:**
- Produces:
  - `pub fn check(path: impl AsRef<Path>, fresh: &str, var: &str)`
  - `fn check_with(path: &Path, fresh: &str, var: &str, update: bool)` (private; `var` only goes into the message)
  - `fn read_lf(path: &Path) -> String` (missing file reads as `""`; any other read error panics with the path)
  - `fn first_difference(old: &str, new: &str) -> String`: the panic body `"line {n}:\n  file: {old line}\n  new:  {new line}"`, with `(end of file)` for a missing line
  - `fn write(path: &Path, text: &str)` (creates parent folders, panics with the path on error)

- [ ] **Step 1: Write the failing tests** in `src/lib.rs` `#[cfg(test)] mod tests`, each on a `tempfile::tempdir()`. Catch panics with `std::panic::catch_unwind` and get the message with `.downcast_ref::<String>()`.
  - `current_file_passes`: the file holds `"a\nb\n"`, `check_with(.., "a\nb\n", "V", false)` returns.
  - `stale_file_panics_without_writing`: the file holds `"a\nb\n"`, fresh is `"a\nc\n"`, update is false. It panics, the message contains the path, `"line 2"`, `"b"`, `"c"` and `"run with V=1 to rewrite it"`, and the file is unchanged.
  - `stale_file_is_rewritten_when_updating`: same input with update true. It returns, and the file is `"a\nc\n"`.
  - `missing_file_panics_with_hint`: no file, update false. It panics with `"line 1"` and `"V=1"`.
  - `crlf_on_disk_is_current`: the file holds `"a\r\nb\r\n"`, fresh is `"a\nb\n"`. It passes with update false. With update true the file is still `"a\r\nb\r\n"` (not rewritten).
  - `update_creates_parent_folders`: the path is `dir/new/sub/x.json`, update true. The file now holds fresh.
  - `missing_trailing_newline_names_the_line`: the file holds `"a"`, fresh is `"a\n"`. The message contains `"line"` and `"(end of file)"`, or names line 1 if the builder compares lines with their endings. Either way, the panic must not be an empty diff.

- [ ] **Step 2: Run the tests and confirm they fail**

Run: `mise exec -- cargo nextest run -p beals-golden`
Expected: compile error (`check_with` not found).

- [ ] **Step 3: Implement** the Interfaces above. Write `Cargo.toml` (description: `"Golden-file checks for tests: a generated file is current, or an env var rewrites it"`). Put crate docs on `lib.rs`, plus a `no_run` doc example on `check`:

```rust
// in a test
beals_golden::check(
    concat!(env!("CARGO_MANIFEST_DIR"), "/schema/app.schema.json"),
    &(serde_json::to_string_pretty(&schema).unwrap() + "\n"),
    "APP_UPDATE_SCHEMA",
);
```

The example must compile with no dependencies, so swap the `serde_json` line for a `String` built in the example.

- [ ] **Step 4: Run the tests and doc tests and confirm they pass**

Run: `mise exec -- cargo nextest run -p beals-golden`, then `mise exec -- cargo test -p beals-golden --doc`
Expected: 7 passed; the doc test compiles (`no_run`).

- [ ] **Step 5: Commit** `crates/beals-golden` and `Cargo.lock`: `feat(beals-golden): check that a generated file is current`

### Task 2: `check_region`

**Files:**
- Modify: `crates/beals-golden/src/lib.rs`

**Interfaces:**
- Consumes: `read_lf`, `first_difference`, `write` from Task 1.
- Produces:
  - `pub fn check_region(path: impl AsRef<Path>, start: &str, end: &str, fresh: &str, var: &str)`
  - `fn check_region_with(path: &Path, start: &str, end: &str, fresh: &str, var: &str, update: bool)`
- Rule: the region is the text after the first `start` and before the first `end` that follows it. The wanted file is `head + start + fresh + end + tail`. It is compared against the whole normalised file, so `first_difference` reports a line number in the file.

- [ ] **Step 1: Write the failing tests**
  - `current_region_passes`: the file is `"# Doc\n<!-- s -->\nT\n<!-- e -->\nafter\n"`, start `"<!-- s -->\n"`, end `"<!-- e -->\n"`, fresh `"T\n"`, update false. It returns.
  - `stale_region_panics`: same file, fresh `"U\n"`, update false. It panics with `"line 3"` and `"V=1"`.
  - `region_update_keeps_the_rest`: same, update true. The file is `"# Doc\n<!-- s -->\nU\n<!-- e -->\nafter\n"`.
  - `missing_marker_panics_even_when_updating`: the file has no end marker, update true. It panics with the path and the missing marker, and the file is unchanged.
  - `end_before_start_is_missing`: the file is `"<!-- e -->\n<!-- s -->\nT\n"`, update true. It panics as a missing end marker.
  - `missing_file_region_panics`: no file, update true. It panics (the markers are missing) and creates no file.

- [ ] **Step 2: Run the tests and confirm they fail**

Run: `mise exec -- cargo nextest run -p beals-golden region`
Expected: compile error (`check_region_with` not found).

- [ ] **Step 3: Implement** the Interfaces above, with a `no_run` doc example: a `docs/config.md` table between HTML comment markers.

- [ ] **Step 4: Run the tests and confirm they pass**

Run: `mise exec -- cargo nextest run -p beals-golden`, then `mise exec -- cargo test -p beals-golden --doc`
Expected: 13 passed; both doc tests compile.

- [ ] **Step 5: Final checks**, one at a time:
  - `mise exec -- cargo clippy -p beals-golden --all-targets -- -D warnings`: no warnings.
  - `mise exec -- cargo fmt -p beals-golden --check`: clean.
  - `git grep -nIE '[A-Za-z]:[\\/][A-Za-z]|/mnt/|/home/|/Users/' -- crates/beals-golden`: no hits.
  - `graphify update .`

- [ ] **Step 6: Commit**: `feat(beals-golden): check_region for generated text between markers`

## Self-review

- Spec coverage:
  - `check` behaviour: Task 1.
  - `check_region` and missing markers: Task 2.
  - Never writing without the var: `stale_file_panics_without_writing`.
  - The failure names the line: `first_difference` and its tests.
  - Doc examples: Tasks 1 and 2.
  - Three OSes: CI already runs the workspace on all three.
  - Users and app switching: out of scope, as the spec says.
- Builder's choices left open: panic wording beyond the pinned parts, and how `first_difference` splits lines.
