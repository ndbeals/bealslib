# The `rust-ci` template

Status: approved and built 2026-12-22; its first runs on GitHub are still to pass. Size: a small change (one template, no engine code), so this is the
short design.

## Why

bealslib's `test.yml` now tests and lints on each OS with every cache set up. Other Rust projects of
the owner should get the same workflow from `beals apply rust-ci`, and its fixes through
`beals update`, instead of hand-made copies that drift.

## Goals

- A project with the `rust` template gets working CI from one command.
- The project picks its OSes.
- bealslib uses the template itself.

Not goals: release workflows; steps only one project needs; other branches than `main`; other
runners than GitHub's. A project adds its own steps to its copy, and `update` merges around them.

It fails its purpose if a project needs edits before the first run passes, or if it copies a workflow
that has never passed on GitHub.

## What it writes

| File | Content |
|---|---|
| `.github/workflows/test.yml` | bealslib's workflow without the sudo test |
| `.github/drop-sccache-libs.py` | the script as it is |
| `.github/dependabot.yml` | weekly cargo and GitHub Actions updates, as here |
| `mise.toml` | `uv`, which runs the script; the same line as in `ai-coding` |

| Variable | Type | Default |
|---|---|---|
| `linux` | boolean | true |
| `windows` | boolean | true |
| `macos` | boolean | true |

With all three off, no workflow is written. The steps for Linux and macOS only are left out with their
OS. Text with GitHub's `${{ }}` or mise's `{{ }}` goes in raw blocks.

It relies on the `rust` template: `rust-toolchain.toml`, sccache in `mise.toml`, and the `test` and
`lint` tasks. The description says so; nothing enforces it.

## Two problems found while checking

- **`drop-sccache-libs.py` fails in a project without dependencies**, because it takes "no libraries"
  for a changed cargo layout. It must fail only when it finds no build units at all. Fixed here and in
  the template.
- **Cargo refuses a workspace without crates**, so CI is red until the first crate exists. That is left
  as it is: there is nothing to test yet, and the crate lists (piece 3) will fill the gap.

## Approaches

- **A. A template of its own. Picked.** A project can take `rust` without CI, and existing projects can
  add CI alone.
- **B. A `ci` switch in the `rust` template.** No second template, but every project on `rust` is asked
  about it at its next update, and `rust` grows variables that matter only for CI.
- **C. A reusable workflow in bealslib that projects call.** Fixes arrive without an update, but one bad
  push breaks every project's CI, and a project can't add a step inside the job.

## Order

1. The owner pushes `main`. The workflow must pass on GitHub, and a second run must show sccache hits.
   macOS counts only if GitHub gives it a runner.
2. Fix the script, then build the template from the workflow that passed.
3. Apply it to bealslib, keeping the sudo test as bealslib's own step.

## Tests

- Each OS on and off gives valid YAML with exactly the chosen OSes; all off gives no workflow.
- The script in the template and in this repo are the same.
- sccache's version in the workflow is the one in the `rust` template, and `uv` the one in `ai-coding`.
- `rust`, `ai-coding`, `path-guard` and `rust-ci` apply to one project without conflicts, and a second
  update changes nothing.
- The script succeeds on a project without dependencies and fails on an unknown layout.

## Decided here (say if one is wrong)

- All three OSes are on by default. Pull requests skip macOS unless it is the only OS.
- `dependabot.yml` is included, because the workflow pins its actions by commit.
- No variable for the timeout (60 minutes) or for Linux packages: a project edits its copy.
- `beals bump` (its design is waiting for approval) should list sccache's place in this template's
  workflow once both exist.
