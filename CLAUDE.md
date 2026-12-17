# CLAUDE.md

Guidance for Claude Code (and humans) working in this repo. This file is the shared source of
truth: update it when conventions change or emerge, and prefer it over private memory.

## What this is

bealslib holds the code the owner's own apps (alt-tab, PCPanel-rs, lghub-rs) share. A personal dev
tool, used by those apps through git tags. Crates (each `Cargo.toml` `description` says more; most
have a README):

- `beals`: CLI that applies and updates project templates (`templates/`)
- `beals-config` (+ `-derive`): comment-preserving TOML settings: shapes, patching, merging
- `beals-files`: safe config saves, watching, backups, undo history
- `beals-instance` / `beals-daemon`: per-app instances and folders / per-instance background daemon
- `beals-ipc`: local IPC endpoints and JSON-RPC over lines
- `beals-platform`: focus, window lists, session events, processes (Windows only so far)
- `beals-telemetry`: traces, metrics, logs as OTLP files, optional delivery to a collector
- `beals-otlp-file`: copy of upstream opentelemetry-otlp-file (excluded from doc tests)
- `beals-golden`: golden-file checks for tests

## Toolchain

- **Rust** is pinned in `rust-toolchain.toml` (the single source of truth). `mise.toml` sets
  `idiomatic_version_file_enable_tools = ["rust"]` so mise reads it; never add `rust` to
  `mise.toml` `[tools]`. Check with `mise exec -- rustup show active-toolchain`.
- **Claude Code's Bash tool** gets mise's PATH from the hooks in `.claude/settings.json` (needs
  `mise trust` once per project). PowerShell commands get it from
  `.claude/hooks/mise-path-pwsh.sh`.
- **Every other Rust development tool** the project uses is pinned in `mise.toml`, even if it's
  installed globally. After a fresh clone, the only other requirements are `mise trust`,
  `mise install` and, on Windows, the Visual Studio C++ build tools (MSVC + a Windows SDK).
- **sccache** (pinned in `mise.toml`, wired up in `.cargo/config.toml`) shares one machine-wide
  compile cache across all checkouts and worktrees. Each worktree keeps its own `target/` so
  parallel builds never wait on cargo's build lock; never share a `CARGO_TARGET_DIR` between
  worktrees. `SCCACHE_CLIENT_SIDE` is set in both files, which must match; comments there explain
  the choice. Check hits with `mise exec -- sccache --show-stats`.
- Workspace-wide settings (edition 2024, resolver 3, lints) live in the root `Cargo.toml`. Crates
  live in `crates/` and inherit them with `*.workspace = true`. **Each crate needs
  `[lints] workspace = true`** in its `Cargo.toml`, or the lints don't apply to it. Put shared
  dependencies in the root too, under `[workspace.dependencies]`. Add dependencies only when code
  needs them.

## Tasks

| `mise run …` | does |
|---|---|
| `build` / `check` | build / type-check the workspace |
| `test` | `features` check and the path-guard test, then nextest with all features (passes with zero tests), then doc tests |
| `features` | each feature of `beals-files`, `beals-config`, `beals-platform`, `beals-ipc` and `beals-telemetry` builds alone; library crates build without dev-dependencies |
| `install` | install the `beals` binary to cargo's bin dir |
| `fmt` / `lint` | rustfmt / clippy |
| `dev` | bacon watch loop |
| `hooks` | turn on the path-guard git hooks (once per clone) |
| `check-paths` / `hooks-test` | run the path guard on unpushed commits / test it |
| `graph` | update the graphify graph from changed code (code only, no LLM) |

Keep task bodies as plain `cargo` commands, so they run the same in any shell on any OS.
Machine-specific tweaks (linkers, env) go in uncommitted local config.

## Running it safely

What the code can do to the PC: take focus and hook window events (`beals-platform`), open named
pipes and sockets (`beals-ipc`), spawn and force-stop processes (`beals-daemon`), and send
telemetry over the network (`beals-telemetry` `delivery`). Normal tests stay inside temp folders
and their own processes.

- **Agents ask before running anything that acts on the user's real system:** input hooks or
  injected input, focus changes, hardware, the user's real config or data, or sending data over the
  network. Cargo downloading public crates from crates.io is fine; any other network use (git
  fetches, GitHub, installs, running an app's delivery) still asks first.
- **Agents never elevate, install software system-wide or change certificate stores.** Put those
  steps in a script for the user to read and run.
- **Keep secrets and personal details out of commits:** names, usernames, PC names, local user
  paths and tokens.
- **Only relative paths in committed files** (docs, plans, comments, scripts, examples). Point at
  another repo from this repo's root (`../other-repo/src/x.rs`), never with a drive letter or an
  absolute path (`H:/…`, `C:\Users\…`, `/home/…`, `/mnt/…`). Before committing, check
  `git grep -nIE '[A-Za-z]:[\\/][A-Za-z]|/mnt/|/home/|/Users/' -- . ':!CLAUDE.md'` (a hit in a
  Windows-path regex or an `https://` URL is fine). The path guard in `.githooks/` enforces it
  (and checks that commit emails are noreply addresses): run `mise run hooks` once per clone to
  turn on its pre-commit and pre-push hooks; CI runs it too. A deliberate path goes in
  `.githooks/allow-paths`, or on a line that carries `path-ok`.
- Windows locks a running `.exe`, so stop the program before rebuilding it.

## Testing

Full builds and test runs slow down the user's machine. While working, run only the tests you need:
`mise exec -- cargo nextest run -p <crate> <filter>`. Run one cargo command at a time, and rerun
only failures. Save `mise run lint`, `test` and `build` for one check at the end.

Tests that use the real desktop, devices or services are named `live_*` and marked `#[ignore]`;
`.config/nextest.toml` runs them one at a time.

- By default, they only read, or act on things the test created.
- A test that changes anything else also needs an opt-in environment variable. Agents never set it.
  Current ones: `BEALS_LIVE_FOCUS`, `BEALS_SUDO_TESTS`.

Golden files and snapshots: rerun the failing test with its update variable set
(`BEALS_CONFIG_UPDATE_SCHEMA=1`, `BEALS_UPDATE_GOLDEN=1`, or `TRYBUILD=overwrite` for
`beals-daemon`'s `plan_fail`), then review the diff. Compile-fail snapshots need the `rust-src`
component.

## Docs and worktrees

Design docs and plans go in `docs/superpowers/{specs,plans}/` (create the folders when you need
them). Before changing an area, check for a `plans/*-followups.md` file with its known issues. When
brainstorming in the foreground, write them in the main checkout so they're visible in the editor; a
worktree starts when implementation starts. Background jobs work in a worktree and commit locally,
unless the user says otherwise; share local file paths to the docs.

To merge a worktree branch into `main`, exit the worktree first (`ExitWorktree` with
`action: "keep"`, or `cd` to the root checkout), then run the merge from the root checkout.
`main` is checked out there, so it can't be checked out or merged into from inside a worktree.

`EnterWorktree` with no arguments makes a new worktree from `origin/main`, not local `HEAD`. For a
worktree you made with `git worktree add`, pass `path`. Sibling repos are four levels up from a
worktree (`../../../../alt-tab`), so a plan's `../alt-tab` doesn't resolve there.
Merges often conflict in the root `Cargo.toml` `[workspace.dependencies]`, the `mise.toml` `features`
task and `Cargo.lock`: keep both sides in the first two, take `main`'s `Cargo.lock`, then run
`cargo metadata` to regenerate it.

## Git

Never push to a remote unless explicitly asked. Commit locally only.

## graphify

This project can have a knowledge graph at graphify-out/ (ignored by git) with god nodes, community
structure, and cross-file relationships. The hooks in `.claude/settings.json` call bare
`graphify`, so start Claude Code from a mise-activated shell.

Rules:
- When graphify-out/graph.json exists, run `graphify query "<question>"` before your first grep, search or source-file read for a codebase question, and put this rule in every subagent prompt that explores code. Read raw files only for lines the graph or an earlier read already located. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. When the answer is under a Markdown heading, `graphify section "<heading>"` prints that section's text, so the .md need not be opened. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
