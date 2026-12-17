# ai-coding template: splitting the AI parts out of `rust`

2026-12-16. Status: step 2 committed (crate 0.1.4); step 3 so far: all five plugins enabled in the committed settings (the owner chose "all five, always on"), crate 0.1.5, not committed. Follows the JSON merge design (`2026-12-16-beals-json-merge-design.md`).

## Intent

`rust` carried everything agent-related (graphify hooks, `CLAUDE.md` sections on git, worktrees and safety, ignore lines). The AI setup should be its own razor-focused template that grows on its own and updates repos through `beals update`. Step 3 (separate): decide what else it holds (plugins, more rules).

## Result

| File | Owner | Notes |
|---|---|---|
| `.claude/settings.json` | both (JSON merge) | `ai-coding`: `env`, `worktree`, `enabledPlugins` (superpowers, context7, claude-md-management, ponytail, i-have-adhd), `extraKnownMarketplaces` (official, ponytail, i-have-adhd; the plugin directory is built in), graphify hook groups. `rust`: mise PATH hook groups. Every hook group carries a `_tag` (`ai-coding/...`, `rust/...`) |
| `.claude/rules/{git,worktrees-and-docs,agent-safety,graphify}.md` | `ai-coding` | The old `CLAUDE.md` sections, one topic per file; Claude Code loads `.claude/rules/` on its own |
| `.claude/rules/testing.md` | `ai-coding` | General test etiquette (run only what you need, one heavy command at a time, `live_*` opt-ins); `rust.md` keeps the cargo commands. `git.md` also holds the commit subject style |
| `.claude/rules/plugins.md`, `scripts/install-ai-plugins.sh` | `ai-coding` | Enabling a plugin does not install it: the script (user-run, agents never run it) adds the marketplaces and installs the five plugins at local scope (this user, this project) |
| `CLAUDE.md` | `ai-coding` | Thin skeleton: what this is, project-specific safety. Project-owned after the first apply |
| `.claude/rules/rust.md` | `rust` | The old Toolchain, Tasks and Testing sections plus the Windows exe-lock note |
| `.gitignore` | both (line merge) | `ai-coding`: settings.local.json, worktrees, CLAUDE.local.md, graphify-out, .superpowers. `rust` keeps the editor lines |
| `mise.toml` | both (TOML merge) | `ai-coding`: `uv`, `pipx:graphifyy`, the `graph` task. `jq` stays in `rust` (the PowerShell hook needs it) |

Markdown is never merged: templates share instructions by shipping separate whole files.

## Upgrading a repo that applied the old `rust`

`beals update` (rust) reports the dropped files as removed from the template and leaves them in place, and removes the graphify hook groups and mise tool lines it no longer renders if you had not edited them. Then `beals apply ai-coding` adds them back as tagged groups; an existing `CLAUDE.md` is kept as it is. Run both, rust first.

## Known limits

- A committed `enabledPlugins: true` beats the user's own settings in that repo; only `.claude/settings.local.json` can turn a plugin off there.
- Whether `extraKnownMarketplaces` accepts GitHub sources in a *project* file is unconfirmed (the user file uses the same shape); the install script adds the marketplaces explicitly either way.
- The install script was only syntax-checked, never run: it installs software on the user's machine.

- The `rust` rules file duplicates a hand-written Toolchain or Tasks section in an adopting repo's `CLAUDE.md`; trim the `CLAUDE.md` copy by hand.
- bealslib's own root still holds the old lock; adopting the split there is a separate step.
