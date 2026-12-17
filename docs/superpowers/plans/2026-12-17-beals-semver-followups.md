# beals semver: followups

Session of 2026-12-17. Plan: `2026-12-17-beals-semver.md`; spec: `../specs/2026-12-17-beals-semver-design.md`.

## State

- Built and merged: `semver.rs`, `tests/semver.rs`, the mise tasks and the version change; a second pass fixed ten review minors. The execution method was native (`superpowers:executing-plans`).
- The workspace is at 0.1.9 and `v0.1.9` is pushed. It was tagged **by hand** (`git tag`) on the commit another session made, not by `beals semver release`. The installed `beals` has `semver` (the owner ran `mise run install`).

## Unverified

- **`release` has never completed against this repo.** It is tested only in temp git repos. The one real run (`mise run release-patch`) refused on a dirty tree, which shows the task and the installed binary are wired, nothing more. `cargo update --workspace --offline` was run here and works.
- **The final merged tree was not run through the full suite.** `mise run lint`, `test` (749 passed) and `build` ran on the branch; after the merge only `cargo nextest run -p beals` (187 passed) ran, and `main` has had other sessions' commits since.
- **Unix is untested.** `failed_commit_restores_the_tree` has a `#[cfg(unix)]` chmod for its pre-commit hook that never ran (this was a Windows machine).
- Checked while building: Checked while building: `usage-rs` accepts the nested subcommand (the `Part` field needs `#[usage(value_enum)]`); `cargo update --workspace --offline` works in a temp workspace and on this one; the engine only requires a lock's `beals` version to be at most the running one, so `0.1.7` to `0.1.8` is safe.

## Shortcuts and choices to revisit

- `release` shells out to `git` and `cargo` instead of using `gix` (`git.rs` is read-only).
- A failed `release` restores only `Cargo.toml` and `Cargo.lock` (and removes a `Cargo.lock` it created); a file a pre-commit hook rewrote stays as the hook left it.
- The push hint assumes a remote named `origin`.
- Leading-`v` input, build metadata ignored in `compare`, and `bump` clearing pre-release (`1.2.3-rc.1` patch gives `1.2.4`) are the assistant's calls, not owner decisions.
- Review minors deliberately left: `cargo update --offline` fails with cargo's bare error on a machine with no registry cache (the tree is restored); a `git check-ignore` error counts as "not ignored"; `write_version` is not an atomic write (a half-written `Cargo.toml` is not restored).
- Nothing checks that the latest tag matches the manifest version. Only `release` keeps them in step, and hand edits drift (the repo had tags `v0.1.1`/`v0.1.2` while the manifest said 0.1.0, then 0.1.8, then 0.1.2). A `beals semver check-tag` was offered, not built.
- Tags `v0.1.3` to `v0.1.8` do not exist; the history jumps from `v0.1.2` to `v0.1.9`.
- One lockstep version for all crates. Per-crate versions, pre-release bumps, a changelog and publishing are non-goals.

## Plan and spec drift

The plan and spec were not updated to match what shipped: `bump` returns `Result` (overflow); a dry run prints `would release vX.Y.Z (dry run, nothing changed)`; `release` stages and restores only `Cargo.toml`/`Cargo.lock` and passes `--offline`; `read_version` rejects a leading `v`; test command is `cargo nextest run -p beals --test semver` (the plan's filter matches zero tests).

## Process notes

- Another session was committing to the main checkout at the same time: it moved the version (0.1.8, 0.1.2, 0.1.3, 0.1.9) and overwrote an uncommitted `set 0.1.8` before I could commit it, so the planned "set 0.1.8, then release-patch" path was dropped. A worktree per session avoids this.
- A pre-existing unused-dependency warning (`tracing` in `beals-ipc`) shows in `mise run build`; not touched.

## Needs the owner

- The first real `mise run release-patch` (gives 0.1.10 and `v0.1.10`); push with the line it prints, and watch that it behaves in this repo.
- `docs/superpowers/specs/2026-12-15-beals-config-design.md` had uncommitted edits at the start of the session; they were left alone.
