# ai-coding template: splitting the AI parts out of `rust`

2026-12-16. Status: step 2 of 3, implemented (crate 0.1.4), not committed. Follows the JSON merge design (`2026-12-16-beals-json-merge-design.md`).

## Intent

`rust` carried everything agent-related (graphify hooks, `CLAUDE.md` sections on git, worktrees and safety, ignore lines). The AI setup should be its own razor-focused template that grows on its own and updates repos through `beals update`. Step 3 (separate): decide what else it holds (plugins, more rules).

## Result

| File | Owner | Notes |
|---|---|---|
| `.claude/settings.json` | both (JSON merge) | `ai-coding`: `env`, `worktree`, graphify hook groups. `rust`: mise PATH hook groups. Every hook group carries a `_tag` (`ai-coding/...`, `rust/...`) |
| `.claude/rules/{git,worktrees-and-docs,agent-safety,graphify}.md` | `ai-coding` | The old `CLAUDE.md` sections, one topic per file; Claude Code loads `.claude/rules/` on its own |
| `CLAUDE.md` | `ai-coding` | Thin skeleton: what this is, project-specific safety. Project-owned after the first apply |
| `.claude/rules/rust.md` | `rust` | The old Toolchain, Tasks and Testing sections plus the Windows exe-lock note |
| `.gitignore` | both (line merge) | `ai-coding`: settings.local.json, worktrees, CLAUDE.local.md, graphify-out, .superpowers. `rust` keeps the editor lines |
| `mise.toml` | both (TOML merge) | `ai-coding`: `uv`, `pipx:graphifyy`, the `graph` task. `jq` stays in `rust` (the PowerShell hook needs it) |

Markdown is never merged: templates share instructions by shipping separate whole files.

## Upgrading a repo that applied the old `rust`

`beals update` (rust) reports the dropped files as removed from the template and leaves them in place, and removes the graphify hook groups and mise tool lines it no longer renders if you had not edited them. Then `beals apply ai-coding` adds them back as tagged groups; an existing `CLAUDE.md` is kept as it is. Run both, rust first.

## Known limits

- The `rust` rules file duplicates a hand-written Toolchain or Tasks section in an adopting repo's `CLAUDE.md`; trim the `CLAUDE.md` copy by hand.
- bealslib's own root still holds the old lock; adopting the split there is a separate step.
