# beals follow-ups

Loose ends from building beals and the `rust` template (December 2026). Nothing here is broken; this is what was skipped, deferred or left unchecked.

## Not verified yet

- [ ] **Hooks in a live session.** The mise PATH hooks (`SessionStart`, `CwdChanged`, `FileChanged`, PowerShell `PreToolUse`), `mise trust` and `worktree.baseRef = "head"` were committed but never run in a session started after they existed. Check that `cargo`, `mise`, `jq` and `graphify` resolve in the Bash tool, and that `EnterWorktree` works in a repo with no `origin`.
- [ ] **New-project end to end, again.** The empty-directory run (`beals apply rust`, then `mise run test` and `mise run lint`) predates the hooks, line-ending, TOML and baseRef changes. Repeat it for gui = false and gui = true.
- [ ] **jq on the system PATH.** The PowerShell hook needs `jq` outside the mise environment. Pinning it in `mise.toml` does not provide that. Without it the hook silently does nothing.

## Tests skipped under the "no TDD, few tests" rules

- [ ] Engine per-file table rows: deleted stays deleted, new file, removed reported, skipped stays untouched on a second update.
- [ ] Engine refusals: template already applied, unknown template, unknown variable, older binary, apply without a lock.
- [ ] Two templates sharing `mise.toml` and `.gitignore`; a second template never merging into another's owned file.
- [ ] Built-in template list matches `templates/` on disk, dotfiles included.
- [ ] Template rendering: undefined variable names the file, empty render omitted, CRLF source renders LF, `parse_set` typing and rejection.
- [ ] Lock file: missing file is None, unknown format version refused.
- [ ] Execute: new files written without git, an uncommitted lock does not block.
- [ ] CLI: `repeated_set_flags_apply`, `diff_shows_project_edit`, `update_conflict_exits_1`, `unknown_template_exits_2`.
- [ ] The merge-lines rules for `.gitattributes` and `.gitignore` beyond the one regression test.
- [ ] Review pass over the commits after the round-2 review: line-ending line diff (`e47d698`), `mise trust` in the hooks (`e5df0fd`), `worktree.baseRef` (`c571798`).

## Minor

- [ ] bealslib prints "unused field `version`" on every cargo command (`crates/beals` sets its own version).
- [ ] The `.gitignore` line merge drops the template's blank lines between groups.
- [ ] The hook script is written without an execute bit; harmless on Windows, a harmless error elsewhere (run it as `bash <path>` to avoid it).
- [ ] `cargo new --lib crates/x` creates a nested `.git` when `crates/` does not exist yet.
- [ ] `beals --version` is not implemented.
- [ ] Builds run out of memory (sccache crash, "paging file too small") unless `-j 2` or `CARGO_BUILD_JOBS=2` is set; the mise tasks do not set it.
- [ ] A target tracked under a different case (`Mise.toml` vs `mise.toml`) is refused with a misleading "commit first".
- [ ] Hard links to files outside the project are written through; a disk error mid-write can leave a partial apply.
- [ ] With gui = true and no GPUI dependencies, cargo warns about 10 unmatched profile specs.
- [ ] Scratch projects `t9-cli` and `t9-gui` remain in the session scratchpad, and mise trusts both.

## Deferred

- [ ] A hook for `EnterWorktree` (a `PostToolUse` hook, which would not override worktree creation). Only needed if `CwdChanged` turns out not to fire on entering a worktree. A `WorktreeCreate` hook was rejected: it replaces Claude Code's own worktree creation and cannot write `CLAUDE_ENV_FILE`.
- [ ] Adopting the template in alt-tab, PCPanel-rs and lghub-rs (a separate request; they were read-only here).
