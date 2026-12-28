# CLAUDE.md

Guidance for Claude Code (and humans) working in this repo. This file is the shared source of
truth: update it when conventions change or emerge, and prefer it over private memory.
General rules for agents (git, testing, worktrees and docs, safety, graphify, plugins) and the
Rust toolchain notes are in `.claude/rules/`; this file holds what is specific to bealslib.
Those rules files are copies from `templates/*/files/.claude/rules/`: change the template's `.md.jinja` as well.

## What this is

bealslib holds the code the owner's own apps (alt-tab, tavo, PCPanel-rs, lghub-rs) share. A personal dev
tool, used by those apps through git tags. Crates (most have a README, which says
more):

- `beals`: CLI that applies and updates project templates (`templates/`), upgrades the versions they pin
  (`template upgrade-deps`), bumps and tags releases (`semver`) and runs hooks (`hooks ai run <name>`)
- `beals-config` (+ `-derive`): comment-preserving TOML settings: shapes, patching, merging
- `beals-files`: safe config saves, watching, backups, undo history, state files, file systems in memory
- `beals-store`: the config files of a daemon: several TOML files, hand edits, one undo history, saves of all or none, and
  the task that owns them (on `beals-config` and `beals-files`)
- `beals-instance` / `beals-daemon`: per-app instances and folders / per-instance background daemon,
  its supervision from a tray, and start at sign-in
- `beals-ipc`: local IPC endpoints, JSON-RPC over lines, one window per instance, and a window's link to its daemon
- `beals-platform`: focus and switching windows, window lists, monitors, sending input, session events, attention, icons, processes
  (also with more or fewer rights) and this process's numbers (all of it on Windows, much of it on Linux, little on
  macOS: its README says what works where; the calls are the same on every OS), file syncing; for `beals-files` and `beals-instance`, the rules for root acting for another user
- `beals-telemetry`: traces, metrics, logs as OTLP files, optional delivery to a collector
- `beals-timer`: high-resolution async timers for Tokio (Windows, Linux, macOS)
- `beals-otlp-file`: copy of upstream opentelemetry-otlp-file (excluded from doc tests)
- `beals-build`: for build scripts, the version info, icon and manifest of a Windows exe
- `beals-golden`: golden-file checks for tests
- `beals-gui`: GUI code for apps on gpui-kit (GPUI): text contrast, embedded files and fonts, themes, overlay
  windows, icons, settings pages (layouts, controls, checks, saving) from a `beals-config` struct, windows in
  tests and pictures of views; empty on macOS.
  Building it on Linux needs `libfontconfig-dev` and `libxkbcommon-dev` (Debian's names)
- `beals-widgets`: widgets for apps on gpui-kit (buttons, fields, selects, menus, dialogs, notices, a colour picker and more), whose
  whole look is data that an app sets once; empty on macOS, and needs the same packages on Linux
- `beals-window-state`: reopens a GPUI window where it was: size, position, maximized, monitor; empty on macOS, and
  needs the same packages on Linux

## Tasks

The generic tasks (build, check, fmt, lint, dev) are in `.claude/rules/rust.md`; this repo adds:

| `mise run …` | does |
|---|---|
| `test` | `features` check and the path-guard test, then nextest with all features (passes with zero tests), then doc tests |
| `features` | each feature of `beals-files`, `beals-config`, `beals-platform`, `beals-ipc`, `beals-telemetry` and `beals-gui` builds alone; library crates build without dev-dependencies |
| `test-wayland` | `beals-platform`'s Wayland tests on a headless sway and KWin, and its session events on a mock of logind, in Docker (Linux only; not part of `test`) |
| `gui` | the galleries of `beals-gui` and `beals-widgets` in a real window, on a desktop in Docker (Linux only; not part of `test`): `gui test` runs the scripted tests, `gui open`, `do` and `close` drive one by hand; skill `linux-gui` |
| `vm` | a real Windows 11 desktop, in a clone of a VM template that is deleted afterwards (not part of `test`): `vm test` runs the checks, `vm open`, `do`, `put` and `close` drive one by hand; skill `windows-vm` |
| `guard-test` | tests what keeps `vm` away from the user's other VMs (part of `test`) |
| `install` | build `beals` from this checkout into cargo's bin dir, and turn off mise's `github:ndbeals/bealslib` in every project on this machine, so this build is the one that runs (undo: `mise settings unset --override disable_tools`) |
| `release-patch` / `-minor` / `-major` | bump the workspace version, commit and tag it with the installed `beals`, then push `main` and the tag to `origin`, where the tag becomes a GitHub release with `beals` binaries once `Test` has passed on its commit (`.github/workflows/release.yml`) |
| `release-notes` | print what the notes of the next release would say. git-cliff writes them from the commits (`cliff.toml`, `docs/adr/0001-release-notes-from-commits.md`), so a release needs nothing by hand. After one that breaks something, add how to migrate at the top of the GitHub release |
| `hooks` | turn on the git hooks in `.config/hk/`, run by hk: path guard, commit subjects, formatting, no pull merges on `main`; and make pulls rebase (once per clone) |
| `check-paths` / `hooks-test` | run the path guard on unpushed commits / test it |

## Template manifests

A template has one manifest: `template.pkl`, which starts with `amends "beals:/Template.pkl"` (the schema,
`crates/beals/src/Template.pkl`), or `template.toml`. Both give the same thing; use Pkl for one that pins tools,
since each tool inherits what it doesn't set. In Pkl, `[[upgrade]]` is `tools`, `[[repeat]]` is `repeats`, a
variable's `default` is `initial`, and `when` needs backticks. A new manifest key goes in the schema too, and in the
code that refuses unknown keys: `template.rs`, `vars.rs`, `deps.rs` (`tools`) or `repeat.rs` in `crates/beals/src/`.

What several templates would share goes in a template of its own, which the others list in `needs` and which lists it in
`claims`: beals then refuses any other template that writes it. `hk` is one: a template with git hooks needs it and brings
a file in `.config/hk/`, and a step for `mise run hooks` as a task called `hooks:<name>`. See
`docs/adr/0002-templates-need-templates.md`.

The templates are built into the binary: after an edit in `templates/`, the `beals` on `PATH` still has the old ones. Use
`cargo run -p beals -- <command>`.

## Upgrading what the templates pin

`beals template upgrade-deps` moves the versions listed in each manifest's `tools` (`[[upgrade]]` in TOML) to the
newest their rules allow, in the templates and this repo's own copies, as one local commit
(`--dry-run` shows it first). It exits 1 if it left a tool out. A new pin is an entry
in `tools`, `["name"] {}`, which sets only what's unusual about its place or rule. Not covered: `beals` itself, which
`apply` and `update` pin at the version that runs them (a release needs no `beals update` here: the pin goes up with the
next upgrade; run that only once the release is published, as CI installs what is pinned), mise's `min_version`,
`rust-version` and the GitHub actions pinned in the path-guard, release and rust-ci templates. Dependabot moves only this repo's
own actions and no test compares them, so copy the new versions into the templates by hand.

## What a template gives only once

Files and TOML/JSON keys that every project makes its own (`CLAUDE.md`, `workspace.package.version`) go under
`once` in the manifest: `beals update` adds them only to a project that never had them, and `beals diff --mine`
leaves them out.

## Running it safely

What the code can do to the PC: take focus, hook window events and send input (`beals-platform`), open named
pipes and sockets (`beals-ipc`), spawn and force-stop processes and register autostart entries
(`beals-daemon`), and send telemetry over the network (`beals-telemetry` `delivery`). Normal tests
stay inside temp folders and their own processes; on Windows `beals-daemon`'s also make and remove a
registry key of their own, and ask Task Scheduler for a task that isn't there.

General rules for agents are in `.claude/rules/agent-safety.md`, and what may not be in a committed file (absolute paths,
personal details) in `.claude/rules/path-guard.md`.

### The desktops for agents

`mise run gui` (Linux, in Docker) and `mise run vm` (Windows, in a VM) are where agents click, type, change the focus, lock, restart and
register autostart entries, without asking. Everywhere else the rules above hold.

- Reach the container and the VMs only through these two tasks: their limits are in `scripts/linux-gui/run.sh` and `scripts/windows-vm/run.py`.
  `docker`, `ssh` or the Proxmox API by hand go around them.
- When a limit refuses something, report it. Loosening one (the guard, the fence, `max_clones`, the container's flags, the denied files in
  `.claude/settings.json`) is the user's decision.
- Close what you opened: `gui close`, `vm close`.

## Testing

The opt-in environment variables for `live_*` tests (agents never set them) are
`BEALS_LIVE_AUTOSTART`, `BEALS_LIVE_FOCUS`, `BEALS_SUDO_TESTS`, `BEALS_LIVE_INPUT` (the `priority_bench` example of
`beals-platform` sends input and hooks the keyboard), and `BEALS_LIVE_OTLP_ENDPOINT` with
`BEALS_LIVE_OTLP_TOKEN` (a real telemetry server; the token is a secret, so never print either).

Agents ask before running `priority_bench` too: its plans load the CPU for minutes to hours.

`BEALS_WAYLAND_TESTS` and `BEALS_LOGIND_TESTS` are set only inside the containers of
`mise run test-wayland`, which agents may run: they can't reach the user's desktop.

`mise run vm` sets `BEALS_LIVE_AUTOSTART` and `BEALS_LIVE_FOCUS` inside its clone, and builds this checkout there, so it isn't
cross-compiling. Test a change to Windows code with it, naming only the checks you need.

CI builds the Windows tests on Linux and runs them on Windows from a nextest archive
(`.github/workflows/cross-test.yml`). macOS is best effort: CI builds and lints it on Linux, and runs no tests on a
Mac. So tests read `CARGO_BIN_EXE_*` and `CARGO_MANIFEST_DIR` with
`std::env::var`, never `env!`, and a test that needs the compiler is left out of the archive, or of the run,
there. **Agents build, lint and test for the OS they run on only.** They don't cross-compile, or plan steps that do, unless the user
asks: CI covers the other systems after a push. By hand on a Linux PC, source `.github/cross/env.sh` with `TARGET` set, then use
the usual `mise` tasks; for Windows that downloads Microsoft's SDK and accepts its licence.

To look at widgets or settings pages, draw them to files:
`cargo run -p beals-gui --example gallery --all-features -- --shots <folder>`, or `-p beals-widgets --example widget-gallery`.
Without `--shots` they open a window on the user's desktop; for a real window use `mise run gui`.

Golden files and snapshots: rerun the failing test with its update variable set
(`BEALS_CONFIG_UPDATE_SCHEMA=1`, `BEALS_UPDATE_GOLDEN=1`, or `TRYBUILD=overwrite` for
`beals-daemon`'s `plan_fail` and `beals-config`'s `compile_fail`), then review the diff.
Compile-fail snapshots need the `rust-src` component.

A whole-workspace nextest run fails in `beals-daemon`'s `plan_fail`: `beals` turns on serde_json's
`arbitrary_precision` for every crate in the same build, and trybuild then writes a `Cargo.toml`
cargo can't read. `mise run test` runs `beals` apart; by hand, add `--exclude beals`.

## Compiler cache

Local builds here go through mbx, not sccache as `.claude/rules/rust.md` (a template's copy) says: `cargo` under
mise runs it (`[wrappers.cargo]` in `mise.toml`), and builds that don't fit in memory wait for each other. Check it
with `mise exec -- mbx stats`. CI and the templates still use sccache.

## Worktrees

For a worktree you made with `git worktree add`, pass `path` to `EnterWorktree`. Sibling repos are
four levels up from a worktree (`../../../../alt-tab`), so a plan's `../alt-tab` doesn't resolve
there.
Merges often conflict in the root `Cargo.toml` `[workspace.dependencies]`, the `mise.toml` `features`
task and `Cargo.lock`: keep both sides in the first two, take `main`'s `Cargo.lock`, then run
`cargo metadata` to regenerate it.

## Agent skills

### Issue tracker

Issues and specs are GitHub issues, through the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See
`docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.

### Known issues

Besides the `plans/*-followups.md` files, `docs/beals-follow-ups.md` has those of `beals` and the `rust` template.
