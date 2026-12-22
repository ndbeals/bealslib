# The PowerShell PATH hook in `beals`, and release binaries

2026-12-22. Done, this repo's own copy included. A small change, so this is the short design. The owner picked the scope and how projects get
`beals`; what is marked "call" was decided while building.

## Why

The rust template's `mise-path-pwsh.sh` needs sh and jq to prepend mise's environment to PowerShell
commands. One Rust implementation does the same on every OS without them.

## What

- `beals hooks ai run mise-path-pwsh` reads the hook's JSON on stdin and prints Claude Code's answer.
- Any error past the command line exits 1, not `beals`' usual 2: from `PreToolUse`, 2 blocks the tool
  call (call).
- Pushing a `v*` tag makes a GitHub release with a binary each for Windows x64, Linux x64 (musl) and
  macOS arm64, the OSes CI tests on (call).
- Projects pin `"github:ndbeals/bealslib"` in `mise.toml`, and the hook runs through `mise exec`,
  because `mise.toml`'s tools are often not on a hook's PATH (call). jq goes: nothing else used it.

Not now: the path guard, `mise-env` and other hooks stay as they are; no `list`, `status`, `doctor`,
`install`, `uninstall`, `enable` or `disable`.

## Order

A pin only works once that release has binaries, and v0.2.2 has none:

1. The command, the release workflow and the template, pinned to 0.3.0, land on `main`. This repo's own
   copy keeps the old script: with the pin, every `mise exec` here would fail.
2. The owner releases v0.3.0, which carries the template to the apps.
3. Once its binaries are published, `beals update` here moves this repo's own copy. The old script and
   the jq pin are then deleted by hand, as in the apps.

## Approaches

- **Release binaries pinned through mise. Picked.** Quick to install and the same version for everyone;
  costs a release workflow.
- **mise builds `beals` from the git tag.** No workflow, but every new machine compiles all of it.
- **Whatever `beals` is installed.** The least work, but a fresh clone has no hook.
