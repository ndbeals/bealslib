# beals semver: followups

Session of 2026-12-17. Plan: `2026-12-17-beals-semver.md`; spec: `../specs/2026-12-17-beals-semver-design.md`.

## State

- Built and merged: `semver.rs`, `tests/semver.rs`, the mise tasks and the version change. The execution method was native (`superpowers:executing-plans`).

## Unverified (the plan assumes these)

- None left. Checked while building: `usage-rs` accepts the nested subcommand (the `Part` field needs `#[usage(value_enum)]`); `cargo update --workspace --offline` works in a temp workspace and on this one; the engine only requires a lock's `beals` version to be at most the running one, so `0.1.7` to `0.1.8` is safe.

## Shortcuts and choices to revisit

- `release` shells out to `git` and `cargo` instead of using `gix` (`git.rs` is read-only).
- A failed `release` restores only `Cargo.toml` and `Cargo.lock` (and removes a `Cargo.lock` it created); a file a pre-commit hook rewrote stays as the hook left it.
- The push hint assumes a remote named `origin`.
- Leading-`v` input, build metadata ignored in `compare`, and `bump` clearing pre-release (`1.2.3-rc.1` patch gives `1.2.4`) are the assistant's calls, not owner decisions.
- One lockstep version for all crates. Per-crate versions, pre-release bumps, a changelog and publishing are non-goals.

## Needs the owner

- After the merge, `mise run install` once (an older installed `beals` has no `semver`), then the first `mise run release-patch` and `git push origin main <tag>`.
- `docs/superpowers/specs/2026-12-15-beals-config-design.md` had uncommitted edits at the start of the session; they were left alone.
