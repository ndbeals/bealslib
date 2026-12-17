# beals semver: followups

Session of 2026-12-17. Plan: `2026-12-17-beals-semver.md`; spec: `../specs/2026-12-17-beals-semver-design.md`.

## State

- Only the spec and the plan are written and committed. **No code exists**: no `semver.rs`, no tests, no mise tasks, no version change. Nothing was built, run or tested.
- The execution method was not chosen during brainstorming. The owner's wrap-up note says native (`superpowers:executing-plans`, in one session).

## Unverified (the plan assumes these)

- `usage-rs` 7 accepts a nested subcommand enum (a struct with `#[usage(subcommand)]` inside a `Subcommands` variant). Inferred from `usage-rs`'s own `tests/harness.rs` only; Task 1 says what to do if the derive rejects it.
- `cargo update --workspace` refreshes only the workspace crates' `Cargo.lock` entries and works offline, including in a temp workspace with no dependencies. Not run.
- `beals`' version in the template lock (`env!("CARGO_PKG_VERSION")` goes into `Engine.version`): not checked whether anything compares it to the tool's version. Task 4 moves `beals` from `0.1.7` to the workspace version `0.1.8`, which only goes forward, but a check was never read.

## Shortcuts and choices to revisit

- `release` shells out to `git` and `cargo` instead of using `gix` (`git.rs` is read-only).
- The failure restore (`git checkout -- .`) does not delete an untracked `Cargo.lock` that `cargo update` just created. Only matters for a repo with no committed lockfile.
- The push hint assumes a remote named `origin`.
- Leading-`v` input, build metadata ignored in `compare`, and `bump` clearing pre-release (`1.2.3-rc.1` patch gives `1.2.4`) are the assistant's calls, not owner decisions.
- One lockstep version for all crates. Per-crate versions, pre-release bumps, a changelog and publishing are non-goals.

## Known drift, not fixed

- Before Task 4: the workspace is `0.1.0`, `beals` is `0.1.7`, and the only tag is `v0.1.0`.

## Needs the owner

- After the merge, `mise run install` once (an older installed `beals` has no `semver`), then the first `mise run release-patch` and `git push origin main <tag>`.
- `docs/superpowers/specs/2026-12-15-beals-config-design.md` had uncommitted edits at the start of the session; they were left alone.
