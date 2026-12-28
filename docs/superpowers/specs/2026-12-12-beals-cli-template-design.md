# beals CLI and project template: design

2026-12-12. Status: approved. The version number is raised by hand.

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
- A TUI for diff. (apply and update have one: see 2026-12-16-beals-template-vars-tui-design.md.)
- Templates other than `rust` (the mechanism supports several; only one ships now).
- CI, cargo-deny or release profiles in the template (no app has them today).
- Packaging, diagnostics and app-specific mise tasks.

## Approaches to the update step

A 3-way merge needs a base: what the template produced last time. Without it the tool cannot tell an app's edit from a template change.

1. **Lock file (chosen).** Templates are built into the binary. The project keeps the last render in one file, `.config/beals.lock`. No bealslib clone needed. Cost: large diffs when a template changes, as with Cargo.lock.
2. **Copies in `.beals/base/`.** Same merge, but a second copy of every templated file. Rejected for clutter.
3. **Rebuild the base from bealslib's git history.** Smallest footprint, but the CLI needs a clone, and rewriting that history breaks updates.
4. **Every past template version built into the binary.** No clone to run, but needs a build script that reads git history.

## Layout

    bealslib/
      Cargo.toml                    workspace
      crates/beals/                 the CLI
      templates/<name>/template.toml  the template's variables and defaults
      templates/<name>/files/         the files it renders

Source files are named `<name>.jinja` and the suffix is stripped on render, so git and other tools never read a template's own `.gitignore` or `Cargo.toml` as real config.

Templates are built into the binary, so a template edit takes effect after reinstalling: `mise run install` (cargo install --path crates/beals).

## Commands

`DIR` defaults to the current directory. A project can have any number of templates applied.

`-n`/`--dry-run` works with every command, before or after its name. The command runs as usual, but on an in-memory overlay over the project (`dry_run.rs`, `beals-files`' `OverlayFs`), so it makes the same checks and exits with the same code. It then prints the overlay's changes: a diff (as `beals diff` shows one; the lock file is only named) and the list of files. Real runs write through `beals-files`' `RealFs`. `semver release` does not use the overlay, because cargo, git and its hooks only see real files: see the semver design. It still asks for variables on a terminal (the plan needs them), but lists conflicts instead of opening the resolver.

`--review` works with every command too. It shows the same preview (after the resolver, if there are conflicts), then asks one yes/no question for all of it; on yes the command runs again on the real files, with all its checks, so a file edited meanwhile is refused. Anything but yes, or no terminal to ask on, is an error and nothing is written. For `semver release` a yes moves `main` to the very commit that was shown. Later: a TUI to approve file by file. The lock records the whole update, so a skipped file would not be offered again unless that changes.

| Command | Behaviour |
|---|---|
| `beals apply [TEMPLATE] [DIR] [--set name=value]... [--no-tui]` | With no TEMPLATE, or `list`, prints the table of templates. Otherwise creates DIR if needed, resolves the variables (a form on a terminal, else `--set` then the defaults), adds what is missing and never changes what exists (see Merge rules). Records the result in the lock file. Errors if that template is already applied (use update), or on an unknown template (listing the known ones) or a variable that is unknown, missing or invalid. |
| `beals diff [DIR] [--template NAME] [--mine] [--no-tui]` | Prints what `beals update` would change (`project/` to `updated/`), with conflicts and other notes on stderr. It asks nothing, and works on uncommitted files and outside git. With `--mine`, prints how the project differs from each applied template instead (the template's name to `project/`). On a terminal, opens a viewer (the list of files and one file's diff; `tui/diff.rs`; `s` puts old and new side by side, which needs `delta`), or with `--no-tui` prints it. Both go through `delta` if it is installed, else are coloured, under a line that names the two sides (`- yours now   + after the update`). `NO_COLOR` turns the colours off. Piped, it is always a plain patch. |
| `beals update [DIR] [--template NAME] [--set name=value]... [--no-tui] [--yes]` | Merges template changes since the saved base. Asks before it adds a template that an applied one now needs; where it can't ask, it stops unless `--yes` is given. All applied templates unless one is named. On a terminal, asks for variables it needs and shows a resolver for conflicts. `--set` supplies variables the update needs. |

## State in the project (committed)

One file, `.config/beals.lock`, written only by the CLI:

    version = 1                  # lock file format

    [template.rust]
    beals = "0.1.0"              # CLI version that last wrote this section
    skipped = []                 # files another template owns

    [template.rust.vars]
    gui = true
    license = false
    holder = "Your Name"
    edition = "2024"

    [template.rust.files]
    "rust-toolchain.toml" = '''
    [toolchain]
    channel = "1.100.1"
    '''

`files` holds the exact text of the last render, keyed by path: the merge base. It holds template output only, never project edits.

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

Arrays and arrays of tables count as one value (TOML; JSON arrays merge item by item, see `2026-12-16-beals-json-merge-design.md`).

**`.gitignore` and `.gitattributes`, shared, merged line by line:** new template lines are appended, except that a new `*` line in `.gitattributes` and, when the project has `!` lines, new non-`!` lines in `.gitignore` go above the project's, and a `.gitattributes` pattern the project sets differently is only reported, because git uses the last match; lines you deleted stay deleted; removed ones are reported.

**All other files, owned by one template:**

| Situation | Result |
|---|---|
| Absent, new in template | Written |
| Exists, new to this template (including one another template owns) | Left alone, reported |
| Template changed, project file exists | `git merge-file`; conflicts get standard markers |
| Template changed, project file was deleted | Stays deleted, reported |
| Removed from template | Left alone, reported |

**What `[once]` in `template.toml` names** (whole files, or keys of TOML and JSON files) is only for a project that never had it; after that it is the project's own, and neither `update` nor `diff --mine` mentions it. See `2026-12-22-beals-template-once-design.md`.

**Templates can need others, and claim files or keys that no other template may write.** `apply` and `update` add the needed ones. See `2026-12-28-template-needs-and-hk-design.md`.

In all cases:

- update exits non-zero if anything conflicted. apply does not: differences are expected when adopting.
- The base always advances to the new render, so a reported conflict is resolved once.
- A whole file skipped because another template owns it is recorded as skipped: it has no base, and later updates only report it. Hand-written files in an adopted project do have a base.
- Refuses to run if a file it would change has uncommitted changes. update also requires a git repo.
- Refuses to run if the binary is older than the recorded `beals` version, which would undo newer changes.
- Compares and merges with LF endings; writes back with the file's existing ending.

## Templating

MiniJinja (Jinja2 syntax, default delimiters), configured with:

- undefined variables are errors (Strict),
- `keep_trailing_newline` (without it every rendered file loses its final newline), `trim_blocks` and `lstrip_blocks`,
- `set_debug(true)`, so errors name the problem in release builds.

Text with its own braces (mise's `{{config_root}}`, GitHub's `${{ }}`) goes in `{% raw %}`. So does `{#`, which starts a comment. Variables of the `rust` template: `gui` (default false), `license`, `holder` (default `git config user.name`, needed only when `license` is on) and `edition` (2021 or 2024, default 2024). Variables are declared as a schema in `template.toml`: see 2026-12-16-beals-template-vars-tui-design.md.

A license is added only to a brand-new project: DIR has no Cargo.toml and no LICENSE* file when apply runs. Then LICENSE is written and Cargo.toml gets `license = "MIT"`. Otherwise neither is rendered, the lock file records `license = false`, and update never adds them.

## Contents of the `rust` template

As first designed. The agent files (the graphify hooks, `CLAUDE.md`'s general sections) have since moved to the `ai-coding` template, see `2026-12-16-ai-coding-template-split-design.md`; `templates/` is what ships.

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

The graphify skill files are not templated; graphify's own installer adds them.

## bealslib itself

License MIT. LICENSE and the `license` line are written with the workspace by hand, because its Cargo.toml exists before apply runs. It then runs `beals apply rust` and adds its workspace members and an `install` task, so `beals diff --mine` shows only those additions.

## Testing

Tests run the commands against temporary directories with real git: apply on empty and on existing files; every row of the merge tables; two templates sharing a mise.toml and a .gitignore; a dirty tree; an older binary; each boolean variable both ways (Strict only checks branches that run). The merge code takes the template set as input, so tests supply their own templates and versions. Two more tests: the built-in file list matches `templates/` on disk, dotfiles included; and the lock file returns every file's text unchanged after a write and read.

## Done when

- `beals apply rust` into an empty directory gives a project where `mise run test` and `mise run lint` pass once a crate is added.
- All merge rules above have a passing test.
- bealslib's root is set up with the tool.

## Left to the builder

Module layout, error type, output wording, exact usage-rs and MiniJinja APIs (check their docs), how diff is produced, exact tool versions, and the CLAUDE.md prose.

## Known limits

- The downgrade check only works if the crate version is bumped whenever templates/ changes.
- The lock file diff is large and hard to read when a template changes.
- A change to only a comment in a TOML template does not reach existing projects.
- Two templates cannot both add entries to the same TOML array. In JSON files they can (2026-12-16 JSON merge design). Only the file types with a merge (TOML, JSON, `.gitignore` and `.gitattributes`) can be shared.
- The graphify hooks call bare `graphify`, so they need a mise-activated shell, as in the apps today.
