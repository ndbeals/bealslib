# beals CLI and project template: design

2026-12-12. Status: draft, waiting for approval.

## Intent

The same repo setup (toolchain, lints, dev profiles, sccache, nextest, mise, graphify hooks, agent notes) is hand-copied between alt-tab, PCPanel-rs and lghub-rs, and has drifted (for example SCCACHE_CLIENT_SIDE differs between them, and only lghub-rs pins graphify). bealslib should hold one copy, start new apps from it, and carry later changes into existing apps without destroying app-specific edits.

The tool is our own Rust CLI, using usage-rs for argument parsing. It is expected to grow commands over time.

## Goals

- One command sets up a new project from the template.
- One command merges later template changes into a project, keeping the project's own edits.
- Existing projects can adopt the template without any file being overwritten.
- bealslib's own root uses the template.

## Non-goals (this step)

- Changing alt-tab, PCPanel-rs or lghub-rs. Adopting them is a later, separate request.
- Publishing to crates.io, a git remote, or CI.
- CI, cargo-deny or release profiles in the template (no app has them today).
- Key-level TOML merging, or a plugin system for more templates.
- Packaging, diagnostics and app-specific mise tasks.

## Approaches to the update step

1. **Base copy stored in the project (chosen).** The project keeps what the template rendered last time. Update is a 3-way merge of that base, the project's file, and the new render. Works offline from the installed binary. Cost: a second copy of about a dozen small files in each project.
2. **Rebuild the base from bealslib's git history** (what Copier does). No duplicate files, but the CLI needs a bealslib checkout or remote and has to read old revisions.
3. **Marked blocks that get overwritten.** No conflicts, but JSON has no comments, TOML tables cannot be split across blocks, and edits inside a block are lost.

## Layout

    bealslib/
      Cargo.toml          workspace
      crates/beals/       the CLI
      template/           template files, embedded into the binary at build time

Install: `mise run install` (cargo install --path crates/beals).

## Commands

`DIR` defaults to the current directory.

| Command | Behaviour |
|---|---|
| `beals apply [DIR] [--gui] [--holder NAME]` | Creates DIR if needed. Writes every template file that is missing. Never overwrites: files that already differ are left alone and listed. Saves state and base. Errors if DIR already has state (use update). |
| `beals diff [DIR]` | Shows how the project's files differ from the current template. Used to reconcile by hand after adopting. |
| `beals update [DIR]` | Merges template changes since the saved base into the project. |

`--holder` defaults to `git config user.name`.

## State in the project (committed)

- `.beals/state.toml`: template version (the CLI's version), gui, license, holder, year.
- `.beals/base/<path>.base`: the last render of each file. The suffix stops cargo, mise and git from reading them as real config.

## Update rules

For each template file:

| Situation | Result |
|---|---|
| Template unchanged since base | Nothing |
| Template changed, project file exists | `git merge-file` with base, project file, new render |
| Template changed, project file was deleted | Stays deleted, reported |
| New in template, absent in project | Written |
| New in template, project already has a different file | Left alone, reported |
| Removed from template | Left alone, reported |

- Conflicts are written as standard conflict markers, listed, and give a non-zero exit code.
- The base always advances to the new render, as in Copier, so resolving a conflict is a one-time job.
- Refuses to run if a file it would change has uncommitted changes, or if DIR is not a git repo.
- Refuses to run if the binary is older than the recorded version, which would undo newer changes.
- Compares and merges with LF endings; writes back with the file's existing ending.

## Templating

Two placeholders, `{holder}` and `{year}`, used in LICENSE. Two flags, `gui` and `license`: lines between `#:if <flag>` and `#:endif` are kept only when the flag is set. No template engine until a real need appears.

## Template contents

| File | Content | Source |
|---|---|---|
| rust-toolchain.toml | 1.100.1, default profile | all 3 |
| Cargo.toml | resolver 3, members crates/*, edition 2024, rust-version 1.100, unsafe_code deny, clippy all warn, dev profile. gui: opt-level 3 for the GPUI hot crates | all 3 |
| .cargo/config.toml | sccache wrapper, SCCACHE_CLIENT_SIDE = "1" | alt-tab |
| mise.toml | min_version, Rust version from the toolchain file, pinned nextest, sccache, bacon, uv, graphify (exact version); matching env; tasks build, check, test, fmt, lint, dev, graph. gui: cmake | alt-tab, minus app tasks |
| .config/nextest.toml | tests named live_* run one at a time | alt-tab |
| .gitattributes | LF everywhere | alt-tab, PCPanel-rs |
| .gitignore | target, dist, scratch, secrets, logs, graphify-out; only settings.local.json and worktrees under .claude | merged, fixed |
| .claude/settings.json | graphify hooks, MCP_TOOL_TIMEOUT | alt-tab, lghub-rs |
| CLAUDE.md | skeleton: what this is, toolchain, tasks, running safely, testing, docs and worktrees, git, graphify | common headings |
| LICENSE | MIT, new projects only | new |

A license is added only to a new project: DIR has no Cargo.toml and no LICENSE* file when apply runs. Then LICENSE is written and Cargo.toml gets `license = "MIT"`. Otherwise neither is rendered, state records `license = false`, and update never adds them.

The graphify skill files are not templated; graphify's own installer adds them.

## bealslib itself

License MIT. LICENSE and the `license` line are written with the workspace by hand, because its Cargo.toml exists before apply runs. Its root is then set up with `beals apply`, then given its workspace members and an `install` task, so `beals diff` shows only those additions.

## Testing

Tests run the commands against temporary directories with real git:
apply on empty and on existing files; update with a clean merge, a conflict, a deleted file, a new file, a dirty tree and an older binary; the gui filter. A test-only hook supplies a second template version. One test checks that the embedded file list matches `template/` on disk, dotfiles included.

## Done when

- `beals apply` into an empty directory gives a project where `mise run test` and `mise run lint` pass once a crate is added.
- All update rules above have a passing test.
- bealslib's root is set up with the tool.

## Left to the builder

Module layout, error type, output wording, exact usage-rs API (check its docs), whether diff uses `git diff --no-index`, exact tool versions, and the CLAUDE.md prose.

## Known limits

- The downgrade check only works if the crate version is bumped whenever template/ changes.
- The graphify hooks call bare `graphify`, so they need a mise-activated shell, as in the apps today.
