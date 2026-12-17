# beals semver Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do. Its test filter matches nothing: use `cargo nextest run -p beals --test semver`. What else shipped differently is in `2026-12-17-beals-semver-followups.md`.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `beals semver` (bump, compare, check, get, set, release) and mise tasks that cut release tags with it.

**Architecture:** One new library module `crates/beals/src/semver.rs` holds the logic (pure version math, the workspace version in the root `Cargo.toml`, and `release`, which shells out to `git` and `cargo`). `main.rs` gets `Commands::Semver`, a nested `usage-rs` subcommand enum. Tests live in `crates/beals/tests/semver.rs`.

**Tech Stack:** Rust, `semver` 1, `toml_edit` 0.25, `usage-rs` 7, `anyhow`, all already dependencies of `beals`; `tempfile` and the `tests/common` `Proj` helper for tests.

**Spec:** `docs/superpowers/specs/2026-12-17-beals-semver-design.md`

## Global Constraints

- No new dependencies. Plain-cargo mise task bodies; logic lives in Rust, not shell.
- Never push. `release` commits and tags locally and prints the `git push` line.
- Release tasks call the installed `beals` (`beals semver release <part>`), with no `cargo run` and no `depends = ["install"]`.
- Tag is `v` + the `[workspace.package] version` in the root `Cargo.toml`; `bump` does major, minor, patch only.
- Errors: `error: ...` on stderr, exit 2 (existing `main`); `check` exits 1 for an invalid version.
- Only relative paths in committed files. Tests use temp dirs and temp git repos, never this repo.
- While working run only `mise exec -- cargo nextest run -p beals semver`; run `mise run lint`, `test` and `build` once, at the end (CLAUDE.md).

## Review Focus

- `bump` on a pre-release or build version (`1.2.3-rc.1+x`): increments and clears both, so `patch` gives `1.2.4`.
- `compare`: `1.0.0-rc.1` is less than `1.0.0`; build metadata is ignored (`1.0.0+a` equals `1.0.0+b`, per the semver spec).
- Bad input (`1.2`, `01.2.3`, empty, `v` alone): rejected with a message, never a panic; one leading `v` is accepted (tags carry it), output never has one.
- Root `Cargo.toml` with no `[workspace.package] version`: a clear error from `get`/`set`/`release`; `set` keeps comments and formatting.
- `release` refusing (dirty tree including untracked files, branch not `main`, tag exists, `--dry-run`) leaves the repo byte-identical; a failure after the version is written restores the file.

---

### Task 1: Version math (`bump`, `compare`, `check`)

**Files:**
- Create: `crates/beals/src/semver.rs`; `crates/beals/tests/semver.rs`
- Modify: `crates/beals/src/lib.rs` (`pub mod semver;`); `crates/beals/src/main.rs`

**Interfaces:**
- Produces, in `semver.rs`: `pub enum Part { Major, Minor, Patch }` (derives `usage_rs::ValueEnum` so the CLI takes `major|minor|patch`); `pub fn parse(text: &str) -> anyhow::Result<semver::Version>` (strips one leading `v`); `pub fn bump(version: &semver::Version, part: Part) -> semver::Version`; `pub fn compare(a: &semver::Version, b: &semver::Version) -> std::cmp::Ordering`.
- CLI: `beals semver bump <part> <version>` prints the new version; `compare <a> <b>` prints `less`, `equal` or `greater`; `check <version>` prints nothing, exit 0 if valid, else prints `error: ...` and exits 1.
- `main.rs`: `Commands::Semver(SemverArgs)` where `SemverArgs` holds `#[usage(subcommand)] command: SemverCommands`, the nested form the `usage-rs` tests use; if the derive rejects it, check `beals semver --help` against the other crates' use and adjust.

- [ ] **Step 1: Write the failing tests** in `tests/semver.rs`: `bump_clears_lower_parts` (`1.2.3` major gives `2.0.0`, minor `1.3.0`, patch `1.2.4`), `bump_clears_pre_release_and_build` (`1.2.3-rc.1+x` patch gives `1.2.4`), `compare_orders_pre_release_below_release`, `compare_ignores_build_metadata`, `parse_accepts_one_v_and_rejects_junk` (`v1.2.3` ok; `1.2`, `01.2.3`, ``, `v`, `vv1.2.3` err), and CLI tests via `env!("CARGO_BIN_EXE_beals")` for `bump` (stdout `1.3.0\n`), `compare`, `check` (exit 0, exit 1) and a bad `bump` input (exit 2, `error:` on stderr).
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals semver`. Expected: compile failure (module missing).
- [ ] **Step 3: Implement** the Interfaces above. `compare` clears `build` on clones of both before comparing; `bump` builds a new `Version` with `Prerelease::EMPTY` and `BuildMetadata::EMPTY`.
- [ ] **Step 4: Run** the same command. Expected: all pass.
- [ ] **Step 5: Commit** `feat(beals): semver bump, compare and check`.

### Task 2: The workspace version (`get`, `set`)

**Files:**
- Modify: `crates/beals/src/semver.rs`; `crates/beals/src/main.rs`; `crates/beals/tests/semver.rs`

**Interfaces:**
- Consumes: `parse` from Task 1.
- Produces: `pub fn read_version(dir: &Path) -> anyhow::Result<semver::Version>` and `pub fn write_version(dir: &Path, version: &semver::Version) -> anyhow::Result<()>`, both on `<dir>/Cargo.toml`'s `[workspace.package] version`; a missing file, table or key is an error naming the file and the key. `write_version` edits with `toml_edit` so comments and formatting survive.
- CLI: `beals semver get [dir]` prints the version; `beals semver set <version> [dir]` writes it (accepts a leading `v`, writes none). `dir` defaults to `.`.

- [ ] **Step 1: Write the failing tests** with `Proj`: `get_reads_workspace_version`; `set_keeps_comments` (fixture with a comment above the key and another table after it; after `set`, only the version text differs); `get_without_workspace_version_errors` (single-crate manifest; error mentions `workspace.package`); one CLI test each for `get` and `set`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals semver`. Expected: the new tests fail.
- [ ] **Step 3: Implement** both functions and the two subcommands.
- [ ] **Step 4: Run** the same command. Expected: all pass.
- [ ] **Step 5: Commit** `feat(beals): semver get and set`.

### Task 3: `release`

**Files:**
- Modify: `crates/beals/src/semver.rs`; `crates/beals/src/main.rs`; `crates/beals/tests/semver.rs`

**Interfaces:**
- Consumes: `read_version`, `write_version`, `bump`, `Part`.
- Produces: `pub fn release(dir: &Path, part: Part, dry_run: bool) -> anyhow::Result<semver::Version>`. CLI: `beals semver release <part> [dir] [--dry-run]`; prints `vX.Y.Z` and, unless dry-run, `push with: git push origin main vX.Y.Z`.
- Order inside `release`, all `git`/`cargo` run with `current_dir(dir)`: (1) checks, writing nothing: `git status --porcelain` is empty (untracked counts), `git branch --show-current` is `main`, tag `vX.Y.Z` absent (`git rev-parse -q --verify refs/tags/vX.Y.Z`); `--dry-run` stops here after printing what it would do; (2) `write_version`; (3) `cargo update --workspace` (refreshes only the workspace crates' `Cargo.lock` entries, offline); (4) `git add -A`, `git commit -m "release vX.Y.Z"`; (5) `git tag vX.Y.Z`. If (3) or (4) fails, restore with `git checkout -- .` (safe: the tree was clean at (1)) before returning the error.

- [ ] **Step 1: Write the failing tests** on a temp repo (`Proj`, `git_init`, a minimal workspace manifest with one member crate and no dependencies, `commit`, then `git branch -M main`): `release_patch_commits_and_tags` (HEAD message `release v0.1.1`, tag exists, `Cargo.toml` and `Cargo.lock` carry `0.1.1`, tree clean afterward); `dry_run_changes_nothing`; `refuses_dirty_tree` (an untracked file counts); `refuses_other_branch`; `refuses_existing_tag`; `failure_after_write_restores_cargo_toml` (member listed in the manifest but missing on disk, so `cargo update` fails; `Cargo.toml` is back to its committed text and no tag or commit was added). Each refusal asserts the repo is unchanged.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals semver`. Expected: the new tests fail.
- [ ] **Step 3: Implement** `release` and the subcommand; a small private helper that runs a command and turns a non-zero exit into an error carrying its stderr.
- [ ] **Step 4: Run** the same command. Expected: all pass.
- [ ] **Step 5: Commit** `feat(beals): semver release`.

### Task 4: Wire up releases

**Files:**
- Modify: `crates/beals/Cargo.toml`; `Cargo.toml`; `Cargo.lock`; `mise.toml`; `CLAUDE.md`

- [ ] **Step 1: Join `beals` to the workspace version.** In `crates/beals/Cargo.toml` replace `version = "0.1.7"` with `version.workspace = true`; in the root `Cargo.toml` set `[workspace.package] version = "0.1.8"` (no version goes backwards; `beals` was 0.1.7). Run `cargo metadata --format-version 1` to regenerate `Cargo.lock`.
- [ ] **Step 2: Add mise tasks** `release-patch`, `release-minor`, `release-major` to `mise.toml`, each with a `description` and `run = "beals semver release <part>"`, and no `depends`.
- [ ] **Step 3: Document them** with one row in the `CLAUDE.md` Tasks table: `release-patch` / `-minor` / `-major` | bump the workspace version, commit and tag it locally with the installed `beals` (push yourself); first run `mise run install` once so `beals` has `semver`.
- [ ] **Step 4: Verify, once.** `mise run lint`, `mise run test`, `mise run build`; the path-guard `git grep` from CLAUDE.md; `graphify update .`. Expected: all pass, grep empty.
- [ ] **Step 5: Commit** `feat: release tasks; beals follows the workspace version`.

Not part of this plan (the owner does it): `mise run install`, then the first `mise run release-patch` and `git push origin main <tag>`.
