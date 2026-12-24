# beals follow-ups

Loose ends from building beals and the `rust` template (December 2026). Nothing here is broken; this is what was skipped, deferred or left unchecked.

## Not verified yet

- [x] **Hooks in a live session.** Verified 2026-12-15/16. The Bash tool's login profile rebuilt PATH without mise, so the env file's `eval "$(mise env -s bash)"` failed; fixed in `d14c567` (the env file puts mise's own folder first). The PowerShell hook, `CwdChanged` and `mise trust` work. `EnterWorktree` (with `path` and with `name`, no `origin`) failed when Claude Code was started from an MSYS2 shell: it ran MSYS2's git, which prints `/h/...` paths and drops the braces from `^{commit}`. Fixed outside the repo by starting Claude with Git for Windows' `cmd` folder first on PATH; a second session confirmed everything passes.
- [x] **New-project end to end, again.** Passed 2026-12-15 for gui = false and gui = true: apply, `cargo new`, `mise run test` and `lint`, and `beals diff` / `update` changed nothing. The empty-directory run (`beals apply rust`, then `mise run test` and `mise run lint`) predates the hooks, line-ending, TOML and baseRef changes. Repeat it for gui = false and gui = true.
- [x] **jq on the system PATH.** jq is only available through mise on this machine. The PowerShell hook now falls back to `mise exec -- jq` when jq isn't on PATH.

## Tests skipped under the "no TDD, few tests" rules

- [x] Engine per-file table rows: deleted stays deleted, new file, removed reported, skipped stays untouched on a second update.
- [x] Engine refusals: template already applied, unknown template, unknown variable, older binary, apply without a lock.
- [x] Two templates sharing `mise.toml` and `.gitignore`; a second template never merging into another's owned file.
- [x] Built-in template list matches `templates/` on disk, dotfiles included (`d0de7b7`).
- [x] Template rendering: undefined variable names the file, empty render omitted, CRLF source renders LF (`d0de7b7`). `parse_set` is now `set_pairs` in `engine.rs`, tested through `apply` and `update`.
- [x] Lock file: missing file is None, unknown format version refused.
- [x] Execute: new files written without git, an uncommitted lock does not block.
- [x] CLI: `repeated_set_flags_apply`, `diff_shows_project_edit`, `update_conflict_exits_1`, `unknown_template_exits_2`.
- [x] The merge-lines rules for `.gitattributes` and `.gitignore` beyond the one regression test (`811cb91`).
- [x] Review pass over the commits after the round-2 review: line-ending line diff (`faddeac`), `mise trust` in the hooks (`91dc726`), `worktree.baseRef` (`1bc1d3f`); the hashes are the ones after the history rewrite. Done 2026-12-17: the hooks trusted folders they shouldn't, fixed in `8b6de4a` and `7562188`.

## Minor

- [x] bealslib prints "unused field `version`" on every cargo command (`crates/beals` sets its own version). Gone since `crates/beals-files` inherits the workspace version.
- [x] The `.gitignore` line merge drops the template's blank lines between groups. Fixed (`811cb91`, `674a668`).
- [x] The hook script is written without an execute bit; harmless on Windows, an error elsewhere. The template runs it with `bash` now (`b0cfadd`; not run on Linux or macOS). This repo's own `.claude/settings.json` is left to the owner.
- [x] `cargo new --lib crates/x` creates a nested `.git` when `crates/` does not exist yet. Fixed (`b275664`): the rust template writes `crates/.gitkeep`.
- [x] `beals --version` is not implemented. Added (`--version` and `-V`).
- [ ] Builds run out of memory (sccache crash, "paging file too small") unless `-j 2` or `CARGO_BUILD_JOBS=2` is set; the mise tasks do not set it.
- [x] A target tracked under a different case (`Mise.toml` vs `mise.toml`) is refused with a misleading "commit first".
- [x] Hard links to files outside the project are written through. Fixed: each file is written beside its target and moved into place. Several files are still not one step: a disk error half way leaves the files before it written, and git restores them.
- [ ] With gui = true and no GPUI dependencies, cargo warns about 10 unmatched profile specs.
- [ ] Scratch projects `t9-cli`, `t9-gui`, `e2e-cli` and `e2e-gui` remain in session scratchpads, and mise trusts them.

## Deferred

- [x] A hook for `EnterWorktree`. Not needed: `CwdChanged` fires on entering a worktree. A `WorktreeCreate` hook was also tested against the MSYS2 git problem and doesn't help: Claude Code checks every worktree with its own git afterwards.
- [ ] Adopting the template in alt-tab, PCPanel-rs and lghub-rs (a separate request; they were read-only here).
- [ ] `beals diff` viewer (`crates/beals/src/tui/diff.rs`): folding, and picking individual changes to accept (wanted, not now; 2026-12-22). `delta` only gives finished text and is no library, so this is when to replace it in the viewer with our own hunks, coloured by `syntect` (plus `two-face`: syntect has no TOML by default). `engine::Decisions` settles conflicts only, so accepting part of a clean change needs a new kind of decision, and the lock must remember what was turned down or the next update never offers it again.
