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
- A TUI. diff prints plain text.
- Templates other than `rust` (the mechanism supports several; only one ships now).
- CI, cargo-deny or release profiles in the template (no app has them today).
- Packaging, diagnostics and app-specific mise tasks.

## Approaches to the update step

1. **Rebuild the base from bealslib's git history (chosen, as Copier does).** The project records only the template commit and variables, in one small file. The CLI renders the template at that commit to get the base. Cost: the CLI needs a bealslib clone, and that history must not be rewritten.
2. **Base copy stored in the project.** Works without bealslib, but puts a second copy of every templated file in each project. Rejected for clutter.
3. **Marked blocks that get overwritten.** No conflicts, but JSON has no comments, TOML tables cannot be split across blocks, and edits inside a block are lost.

## Layout

    bealslib/
      Cargo.toml                    workspace
      crates/beals/                 the CLI
      templates/<name>/template.toml  the template's variables and defaults
      templates/<name>/files/         the files it renders

Source files are named `<name>.jinja` and the suffix is stripped on render, so git and other tools never read a template's own `.gitignore` or `Cargo.toml` as real config.

The CLI reads templates from the bealslib git repo, using committed content only. The repo path is the one the binary was built from, overridden by `BEALS_REPO`. Install: `mise run install` (cargo install --path crates/beals).

## Commands

`DIR` defaults to the current directory. A project can have any number of templates applied.

| Command | Behaviour |
|---|---|
| `beals apply TEMPLATE [DIR] [--set name=value]...` | Creates DIR if needed. Adds what is missing and never changes what exists (see Merge rules). Saves state and base. Errors if that template is already applied (use update), or on an unknown template (listing the known ones) or variable. |
| `beals diff [DIR] [--template NAME]` | Prints how the project differs from the applied templates, as plain text. |
| `beals update [DIR] [--template NAME]` | Merges template changes since the saved base. All applied templates unless one is named. |

## State in the project (committed)

One file, `.config/beals.toml`, with a section per applied template:

- the bealslib commit it was last rendered from,
- the variable values,
- files skipped because another template owns them.

The base for a template is its render at that commit with those values, minus the skipped files.

## Merge rules

Each template merges its own changes, against its own base. apply is the same operation with an empty base.

**TOML files (`*.toml`), shared between templates, merged key by key:**

| Situation | Result |
|---|---|
| New key in template, absent in project | Added, with its comment |
| New key in template, project has another value | Yours kept, reported |
| Template changed a value you had not changed | Updated |
| Template changed a value you had also changed | Yours kept, reported |
| You deleted a key | Stays deleted, reported if the template changed it |
| Template removed a key | Left alone, reported |

Arrays and arrays of tables count as one value.

**`.gitignore` and `.gitattributes`, shared, merged line by line:** new template lines are appended; lines you deleted stay deleted; removed ones are reported.

**All other files, owned by one template:**

| Situation | Result |
|---|---|
| Absent, new in template | Written |
| Exists, new to this template (including one another template owns) | Left alone, reported |
| Template changed, project file exists | `git merge-file`; conflicts get standard markers |
| Template changed, project file was deleted | Stays deleted, reported |
| Removed from template | Left alone, reported |

In all cases:

- update exits non-zero if anything conflicted. apply does not: differences are expected when adopting.
- The recorded commit always advances to HEAD, so a reported conflict is resolved once.
- A whole file skipped because another template owns it is recorded as skipped: it has no base, and later updates only report it. Hand-written files in an adopted project do have a base.
- Refuses to run if a file it would change has uncommitted changes. update also requires a git repo.
- Refuses to run if the recorded commit is not an ancestor of HEAD, which would undo newer changes.
- Compares and merges with LF endings; writes back with the file's existing ending.

## Templating

MiniJinja with its default syntax and undefined variables as errors. Files that contain their own braces (mise's `{{config_root}}`) use `{% raw %}`. Variables of the `rust` template: `gui` (default false), `holder` (default `git config user.name`), `year`, and `license`.

A license is added only to a brand-new project: DIR has no Cargo.toml and no LICENSE* file when apply runs. Then LICENSE is written and Cargo.toml gets `license = "MIT"`. Otherwise neither is rendered, state records `license = false`, and update never adds them.

## Contents of the `rust` template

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

License MIT. LICENSE and the `license` line are written with the workspace by hand, because its Cargo.toml exists before apply runs. It then runs `beals apply rust` and adds its workspace members and an `install` task, so `beals diff` shows only those additions.

## Testing

Tests run the commands against temporary directories with real git: apply on empty and on existing files; every row of the merge tables; two templates sharing a mise.toml and a .gitignore; a dirty tree; a recorded commit that is not an ancestor; the gui variable. Each test builds its own temporary template repo, so it controls templates and versions.

## Done when

- `beals apply rust` into an empty directory gives a project where `mise run test` and `mise run lint` pass once a crate is added.
- All merge rules above have a passing test.
- bealslib's root is set up with the tool.

## Left to the builder

Module layout, error type, output wording, exact usage-rs and MiniJinja APIs (check their docs), how diff is produced, exact tool versions, and the CLAUDE.md prose.

## Known limits

- Squashing or rebasing away a recorded bealslib commit stops update for the projects that used it.
- A project can only be updated on a machine that has a bealslib clone.
- A change to only a comment in a TOML template does not reach existing projects.
- Two templates cannot both add entries to the same array, or share a file type other than those above.
- The graphify hooks call bare `graphify`, so they need a mise-activated shell, as in the apps today.
