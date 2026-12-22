# rust-ci template Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `beals apply rust-ci` gives a project on the `rust` template bealslib's test workflow.

**Architecture:** A new folder `templates/rust-ci/`, picked up by `crates/beals/build.rs`. No engine code. Tests tie the template to this repo's own workflow and script, so the two can't drift.

**Tech Stack:** minijinja templates, GitHub Actions, Python 3 through `uv`.

**Spec:** `docs/superpowers/specs/2026-12-22-rust-ci-template-design.md`

The spec builds the template after the workflow has passed on GitHub. The owner agreed to build it at the same time; a fix the first runs need goes into both copies, and nothing is released before they pass.

## Global Constraints

- Variables: `linux`, `windows`, `macos`, booleans, default true. All off: no workflow.
- Only relative paths in committed files. No new crate.
- `uv` has the version in `ai-coding`, sccache the one in `rust`.

## Review Focus

- A project without dependencies: the drop script succeeds. (Task 1)
- A changed cargo layout: the drop script fails and says so. (Task 1)
- Windows as the only OS: no step for other OSes. (Task 2)
- A project that has its own `test.yml`: it stays as it is, with a note. (Task 2)
- Dependabot bumps an action here: the drift test still passes. (Task 2)

### Task 1: The drop script copes with no libraries

**Files:** Modify `.github/drop-sccache-libs.py`. Create `crates/beals/tests/rust_ci_template.rs`.

- [ ] Test `drop_script_keeps_what_macros_use`: a made-up `build/` folder with library `a`, macro `m` (`.so`, depends on `a`) and library `b`. The script, run with `uv run --no-project`, removes only `b`.
- [ ] Test `drop_script_needs_units_not_libraries`: with only a program it exits 0; with an empty folder it fails and names "build-dir layout".
- [ ] Run `cargo nextest run -p beals drop_script`: the second test fails.
- [ ] Exit with the error only if no unit was found (`deps` is empty). Run again: both pass. Commit.

### Task 2: The template

**Files:** Create `templates/rust-ci/template.toml` and, under `files/`, `.github/workflows/test.yml.jinja`, `.github/drop-sccache-libs.py.jinja`, `.github/dependabot.yml.jinja`, `mise.toml.jinja`. Modify `.github/workflows/test.yml` (two comments that are true only here).

- [ ] Test `renders_this_repos_ci`: with the defaults, the script and `dependabot.yml` equal this repo's, and `test.yml` equals this repo's without the sudo step, ignoring `uses:` lines.
- [ ] Test `runs_on_the_chosen_oses`: for all eight combinations, the `os:` line lists exactly the chosen ones; none chosen gives no `test.yml`.
- [ ] Test `tool_versions_match_the_other_templates`: sccache in `test.yml` and `rust`, `uv` in `rust-ci` and `ai-coding`.
- [ ] Test `applies_with_the_other_templates`: `rust`, `ai-coding`, `path-guard`, `rust-ci` in one project have no conflicts, and `plan_update` then writes nothing.
- [ ] Test `an_existing_workflow_stays`: a project's own `test.yml` is not written, and a note says so.
- [ ] Run them: they fail, the template is unknown. Write the template. Run again: they pass. Commit.

### Task 3: bealslib uses it

- [ ] `cargo run -p beals -- apply rust-ci --no-tui` here; only the lock may change. Commit.
- [ ] `cargo nextest run -p beals --all-features`, `mise run lint`, then merge into `main`.
