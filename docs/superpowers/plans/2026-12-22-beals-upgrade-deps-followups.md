# beals template upgrade-deps: followups

Built 2026-12-22. Plan: `2026-12-22-beals-upgrade-deps.md`; spec: `../specs/2026-12-22-beals-upgrade-deps-design.md`.

## State

- Merged into `main` (`cdcf402`, then `abc67e6` for `rust-ci`). The owner's first real run is `ea37318`: five tools.
- Owner decision: a run upgrades the templates **and** this repo's own copies, in one commit. Keep it so.
- After a run, `mise install` gets the new versions. Apps get them through a new `beals` and `beals update`.

## Bugs, each with its fix

- [x] A tool in two templates is looked up once for each (`uv`: ai-coding and rust-ci; `sccache`: rust and
  rust-ci). If one lookup or test fails and the other passes, the two templates pin different versions, and
  this repo's shared `mise.toml` can then conflict or follow just one. Reproduced with a failing test.
  Fixed: one decision per tool, for every template or none. The rules of all its templates count, and
  templates that pin different versions or have different `versions` commands for it stop the run.
- [x] A `template.toml` with CRLF and a `find` of two lines never matches, so the run stops. This repo's
  `.gitattributes` prevents it. Fixed: `locate` turns CRLF into LF in the pattern.
- [x] Switching to another branch at the same commit while a run is busy lands the commit on that branch.
  Fixed: `prepare` records the branch and `land` compares it.

## Unverified

- [ ] Windows and macOS: `shell()` through `cmd`, and mise's trust of the temporary project (macOS temp
  folders are behind a link). CI has not run on this yet unless `main` was pushed since.
- [ ] Guard tests (`test`) with real tools. No template has one; only the tests of `beals` use them.
- [ ] An upgrade of `rust` or `sccache` with real versions: both were already the newest. `sccache` is now
  pinned in the rust template and `mise.toml` only; CI reads it from there.
- [ ] The `GIT_DIR` fix also covers `beals semver release`, but only `upgrade-deps` has a test for it.

## Limits and shortcuts

- Guard tests run with the default variables, so `cmake` (`gui`) can't be tested. They also see the caller's
  PATH: a bare `sccache --version` can test the old version, so write `mise exec -- sccache --version`.
- An invalid `allow` leaves out only its tool (exit 1); the spec does not say so.
- `versions` is accepted in an override inside a `mise` block; the spec is unclear on it.
- The test over the built-in entries does not notice one that was dropped.
- No time limit on lookups and tests. It matters once a bot runs this.
- A dry run leaves a commit on no branch; git drops it in time.

## Not covered by the command

- mise's `min_version`, and `rust-version` in the rust template's `Cargo.toml`.
- The actions pinned in the path-guard and rust-ci templates. Dependabot moves only this repo's own
  workflows, so the templates fall behind them.

## Later

- [ ] The bot: a daily run that opens a pull request (the owner's choice, but not set up yet). Add a time
  limit before it.
