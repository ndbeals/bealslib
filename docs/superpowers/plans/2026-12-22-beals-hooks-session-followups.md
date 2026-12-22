# The PowerShell PATH hook and release binaries: session follow-ups

What was left on 2026-12-22, after [the design](../specs/2026-12-22-beals-hooks-design.md) was built, v0.3.0
was released and this repo switched to the new hook (`f2a1773`).

## Needs the owner

- **mise can't install `beals` 0.3.0 by default yet.** Still so at 23:20 UTC, 6 minutes after the files were
  published: `mise-versions.jdx.dev` answers 404, probably remembered from tries before the release.
  `MISE_USE_VERSIONS_HOST=0 mise install` works. **Before pushing `main`**, check that a machine without 0.3.0
  can install it, or CI's mise step fails. If it stays, set `use_versions_host = false` or
  `versions_host_exclude` in `mise.toml` (neither tried there).
- **Don't pin a release before it is published**, here or in a template. That is what caused the 404, and
  until the files exist every `mise exec` and `mise run` fails.
- **On the Windows PC, run `mise run install` after pulling.** A `beals` without `hooks` that comes before the
  pinned one on PATH exits 2, which blocks PowerShell commands in Claude Code.
- **alt-tab and PCPanel-rs have no `.config/beals.lock`**, so they get the hook from `beals apply rust`, not
  `beals update`. A project that already uses the template must delete `.claude/hooks/mise-path-pwsh.sh` and its
  jq line by hand: `update` leaves both.

## Not verified

- The hook on Windows, and in a live Claude Code PowerShell session on any OS. It was run by hand on Linux with
  a made-up input; the answer was the same as the old script's.
- The Windows and macOS binaries: built and published, never started, nor picked by mise there.
- `mise run test` and `mise run lint` for the whole workspace. All 329 `beals` tests and its clippy passed on the
  branch; after the merge with other sessions' work, only the 50 template, hook and CLI tests ran.
- `beals template upgrade-deps` moving the `github:ndbeals/bealslib` pin. mise hid 0.3.0 from
  `mise ls-remote` here because of `minimum_release_age`, so a new release won't be offered at once.

## Known limits

- **A mistyped or unknown hook name still exits 2** and so blocks the tool call: the command line is parsed
  before the hook code, which exits 1. Fix it if a project can meet a `beals` older than its settings.
- **`mise exec` makes the hook slower:** 68 ms, against 22 ms for `beals` alone and 26 ms for the old script
  (one run each, debug build, Linux). Not measured on Windows.
- **The pin has to be moved by hand** (or with `upgrade-deps`) after a release, so a template pins an older
  `beals` than the one that carries it. `^0.3.0` also holds 0.4 back.
- **Releases have binaries for three targets only**, no Linux arm64 or Intel Mac, and no attestations. The
  workflow doesn't check that the tag matches the workspace version; `beals semver release` makes both.

## Deferred

- The path guard (sh and awk) and `mise-env` (sh, pasted three times) stay scripts: the owner wanted only this
  hook.
- `beals hooks` has no `list`, `status` or `doctor` until there is more than one hook. `install`, `uninstall`,
  `enable` and `disable` wait until it is settled who owns installed hooks: `beals hooks` or the templates.
