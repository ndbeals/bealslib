# beals template upgrade-deps: followups

Built 2026-12-22. Plan: `2026-12-22-beals-upgrade-deps.md`; spec: `../specs/2026-12-22-beals-upgrade-deps-design.md`.

## Open

- [ ] A `template.toml` with CRLF and a `find` of two lines never matches, so the run stops. This repo's
  `.gitattributes` prevents it. Fix: turn CRLF into LF in the pattern in `locate`.
- [ ] Switching to another branch at the same commit while a run is busy lands the commit on that branch.
  Fix: `prepare` records the branch and `land` compares it.
- [ ] Not run on Windows or macOS yet: `shell()` through `cmd`, and mise's trust of the temporary project.
- [ ] No template has a `test` yet. One would run with the default variables, so `cmake` (`gui`) is not covered.
- [ ] No time limit on lookups and tests. It matters once a bot runs this.
- [ ] The bot itself: a daily run that opens a pull request.

## Not covered

mise's `min_version`, `rust-version`, and the action pinned in the path-guard template.
