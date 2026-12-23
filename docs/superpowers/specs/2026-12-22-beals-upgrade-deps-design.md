# Upgrading the versions templates pin: `beals template upgrade-deps`

Status: approved 2026-12-22. Size: a small feature in one crate, so this is the short design.

## Why

Templates pin tool versions (sccache, nextest, uv, ...). Moving one is trivial, but it touches several
files: the template, this repo's own copy, `.config/beals.lock` and sometimes a workflow. One command
should do it by hand, and a bot should be able to run the same command daily later.

## Goals

- Each `template.toml` says what can be upgraded, by which rule, where, how to find versions, and
  which optional tests guard it.
- Tools that share settings share one block. Adding a tool is one more list item.
- One local commit holds the template changes and this repo's own copies.

Not goals: the bot, pull requests, pushing or releasing. Apps still get an upgrade through a new
`beals` and `beals update`.

It fails its purpose if it commits half an upgrade, or needs code in `beals` for each tool.

## What it looks like

The rust template (`templates/rust/template.toml`):

```toml
[[upgrade]]
from = "mise"
tools = ["sccache", "jq", "cmake", "aqua:nextest-rs/nextest/cargo-nextest", "github:Canop/bacon", "rust"]

# One more place.
[upgrade.override.sccache]
also = [{ repo_file = ".github/workflows/test.yml", find = "version: v{{ version }} # the same as in mise.toml" }]

# Its version is on a line of its own, under its own table.
[upgrade.override."github:Canop/bacon"]
find = """
[tools."{{ tool }}"]
version = "{{ version }}\""""

# Pinned in another file.
[upgrade.override.rust]
file = "rust-toolchain.toml"
find = 'channel = "{{ version }}"'
```

A tool mise can't list:

```toml
[[upgrade]]
from = "custom"
versions = "some-command --list {{ tool }}"
tools = ["some-tool"]
file = "some.toml"
find = '{{ tool }} = "{{ version }}"'
allow = ">=2, <4"
test = ["some-tool --version"]
```

| Key | Meaning | Default |
|---|---|---|
| `from` | `mise` or `custom` | required |
| `tools` | the names to loop over | required |
| `versions` | command that prints one version per line | `mise ls-remote` for `mise`; required for `custom`, refused otherwise |
| `file` | the file in the project, without `.jinja` | `mise.toml` for `mise`; required for `custom` |
| `find` | the text around the version | the tool's line in `[tools]` for `mise`, its name quoted if TOML needs it; required for `custom` |
| `allow` | the rule, in Cargo's syntax | `^{{ current }}` |
| `test` | commands that must pass | none |
| `override.<tool>` | `versions`, `file`, `find`, `allow` or `test` for that tool only, and `also`: more places, each a `find` with a `file` or a `repo_file` (from the repo's root) | none |

`versions`, `find`, `allow` and `test` are evaluated for each tool with minijinja, which already
renders the templates. They see `tool`; all but `find` see `current`; `find` and `test` see
`version`. A template's own variables (`gui`) are not available: they have values only in a project.

## What `beals template upgrade-deps [dir]` does

1. Stop if the tree has uncommitted changes, or if this repo's copies already lag behind the templates
   on disk. The commit then holds upgrades only.
2. Read the templates from `<dir>/templates`, not from the binary, which can be stale.
3. For each tool, read the current version from all its places, in every template that pins it. Each
   `find` must match exactly once, and all places must agree. So must the templates' `versions`.
4. List the versions, skip lines that are not `x.y.z`, and take the newest one `allow` permits, in
   every template that pins the tool. Never go down. Report a newer one that the rule holds back.
5. Replace the version in every place. Everything around it stays as it is, Jinja blocks included.
6. If the block has tests, apply the template with its default variables in a temporary folder and run
   them there. If one fails, undo that tool in every template and go on with the rest.
7. Update this repo's copies and lock through the engine `beals update` uses, with the templates from
   step 2. A conflict stops the run.
8. Commit, hooks included: `chore(templates): sccache 0.23.0, jq 1.9.0`. Nothing new means no commit.

All of it happens in a throwaway worktree, as `beals semver release --review` does. The branch moves to
the finished commit at the end, so a run that stops leaves the checkout as it was. It also stops if
another branch was checked out meanwhile.

`--dry-run` and `--review` work as for the other commands. Exit codes: 0 for done or nothing to do, 1 if a
tool was left out because its lookup or test failed, 2 if the run stopped.

## Approaches

- **A. `beals` replaces the text; tools only list versions. Picked**, with `from` and
  `from = "custom"`. It works in `.jinja` files and workflows alike. Unusual places need a `find`.
- **B. Each tool upgrades a rendered project, and `beals` copies the result back.** Fewer `find` lines,
  but each tool needs its own code, and copying back through Jinja blocks is fragile.
- **C. A script per entry.** The least code in `beals`, but each template repeats it and nothing enforces
  the rules.

## Decided by the owner

The settings live in `template.toml`; upgrade rules; several places per tool; optional tests; variables;
`from` with a `custom` escape; looping over tools; the name `beals template upgrade-deps`; no bot yet.

## Decided here (say if one is wrong)

- One `override` table for a tool's exceptions, so they never repeat the block's settings.
- mise is the only built-in source. It also lists cargo, Go, npm and Python tools.
- `^` as the default rule. It holds back uv 0.9 to 0.14, since `^` treats 0.x minor versions as breaking.
- Not covered: `min_version`, `rust-version` and the pinned action in the path-guard template.

## Tests

- An upgrade changes every place, keeps the text around it, and makes one commit.
- The rule holds a version back; places that disagree, and a `find` with no match or two, stop the run.
- An override changes only its own tool; one for a tool not in `tools` is refused.
- A failing test undoes only its own tool.
- Every `find` in the built-in templates matches its file, so a template edit can't break one unnoticed.

All but the last use a `custom` command that prints fixed versions, so no test needs the network.
