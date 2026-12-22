# `beals semver`: version math and releases

Date: 2026-12-17. Size: small change (short design).

## Why

Apps (alt-tab, PCPanel-rs, lghub-rs) use this repo through git tags. Cutting a tag is manual today.
The owner wants `beals` to do the version work, and mise tasks to call it, so a release is one
command.

## Goals

- `beals semver` with sub-subcommands, built in two steps (owner picked "both"):
  1. **Math, touches nothing:** `bump <major|minor|patch> <version>` prints the next version;
     `compare <a> <b>` prints `less`, `equal` or `greater`; `check <version>` exits 0 or 1.
  2. **Repo-aware:** `get [dir]` prints the workspace version; `set <version> [dir]` writes it (with `-n`/`--dry-run`, the flag every `beals` command takes, it shows the diff instead);
     `release <major|minor|patch> [dir] [--dry-run]` bumps, commits and tags `vX.Y.Z`.
- mise tasks `release-patch`, `release-minor`, `release-major` run `beals semver release <part>`
  (the installed binary, like any other use of `beals`; `mise run install` refreshes it).

## Non-goals

- Pushing by default. `release` commits and tags locally and prints the `git push` line; it pushes
  `main` and the tag only with `--push` (added later, `9801df5`), which the mise release tasks pass.
- Pre-release or build-metadata bumps (`1.2.3-rc.1`). `check` and `compare` accept them (the
  `semver` crate does); `bump` only does major, minor, patch.
- Changelog generation, crates.io publishing, per-crate versions.

## Anti-goals

- A `release` that leaves the repo half-done: dirty tree, wrong branch, or an existing tag must
  stop it before anything is written.

## Constraints

- `beals` already depends on `semver` and `toml_edit` (comment-preserving), and uses `usage-rs`
  for the CLI (`crates/beals/src/main.rs`). No new dependencies.
- Plain-cargo mise task bodies (CLAUDE.md); the logic lives in Rust, not in shell.
- Only relative paths in docs and scripts.

## Approaches

1. Pure math only; mise does edit, commit, tag. Smallest, but release logic sits in shell.
2. `release` only. Fewer commands, but nothing reusable and harder to test.
3. **Chosen (owner): math first, then repo-aware commands built on it.**

## Design (my calls, for approval)

- **One lockstep version.** `[workspace.package] version` in the root `Cargo.toml` is the single
  source; the tag is `v` + that version. Ten crates already inherit it.
- **`beals` joins it.** Today `crates/beals/Cargo.toml` hardcodes `0.1.7` while the workspace is
  `0.1.0` and the only tag is `v0.1.0`. Change it to `version.workspace = true`, and set the
  workspace to `0.1.8` (`beals semver set 0.1.8`) so no version goes backwards (the template lock
  records `beals`' version). First release after that is a normal `release patch` (0.1.9) or
  whatever the owner prefers.
- **Where it lives:** new `crates/beals/src/semver.rs` (pure functions: bump, compare; and the
  Cargo.toml read/write with `toml_edit`), wired in `main.rs` as `Commands::Semver(SemverCommands)`.
- **`release` steps, in order:** (1) refuse if the work tree is dirty, the branch isn't `main`,
  or tag `vX.Y.Z` exists; (2) write the new version; (3) refresh `Cargo.lock`
  (`cargo update --workspace --offline`); (4) commit those two files as `release vX.Y.Z`; (5) `git tag vX.Y.Z`. `--dry-run` and
  `--review` do (1), then (2) to (4) in a throwaway detached worktree in the temp folder, commit hooks
  and signing included, and print the commit's diff. Worktrees share their tags, so (5) is only
  prepared and called off (`git update-ref --stdin`). After a yes, `--review` checks that nothing moved,
  fast-forwards `main` to that commit and tags it. A crate that depends on a path outside the
  repository fails there, and a push is not tried. A worktree and not a clone: it shares the
  repository's hooks, identity and signing settings, and has no `origin` that is the real repository. Git runs by shelling out to `git` (builder's call: the existing `git.rs` is
  read-only gix, and commit/tag through gix isn't worth it).
- **Errors:** same style as the rest of `beals`: `error: ...`, exit 2; `check` fails with exit 1.
- **Tests (builder's call):** unit tests for bump/compare/check in `crates/beals/tests/semver.rs`;
  `release` tested against a temp git repo (the existing `tests/common` helpers), never this repo.
