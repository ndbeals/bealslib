# beals project name and several templates: implementation plan

> **For agentic workers:** run natively with superpowers:executing-plans; the tasks share `engine.rs`.

**Goal:** `beals apply` knows the project's name, picks its folder, reuses answers and applies several templates at once.

**Architecture:** the lock gains `[project]`. The engine puts the name into the values a template is rendered with. A
template list is one string, split in the engine, so `plan_apply` keeps its signature. Folder and name rules live in a new
`project.rs`.

**Spec:** [design](../specs/2026-12-22-beals-project-name-design.md)

## Global constraints

- Lock format version stays 1; a lock without `[project]` is written back without it.
- Name pattern `^[A-Za-z][A-Za-z0-9_-]*$`, no Windows device names. The variable is `project_name`, and reserved.
- No new dependency. Nothing is written before the last question.

## Review focus

- `./<name>` exists and is not empty: an error, nothing written.
- `rust, rust-ci` (a space): an error about an empty name, not a folder called `rust-ci`.
- `.` as the folder: the real folder name is offered.
- `--set project_name=` with an invalid name: an error that names the variable.
- Two templates declare one name with different types: each reads `--set` as its own type, and an answer that does not fit is ignored.

## Tasks

- [x] **1. Lock and rendering.** `lock::Project { name }`, `Lock::project: Option<Project>`; `Template::reads_name()`;
  the reserved name in `Template::new`; the engine renders with the name, or fails with `NeedsVars` for `project_name`.
  `parse_update_set` accepts it. `upgrade_deps::guard` passes one.
- [x] **2. Several templates and shared answers.** `Engine::selected(list) -> Vec<&Template>`,
  `proposed_vars(dir, list, set, answered)` for the next template, `plan_apply_vars(dir, name, answers)`.
- [x] **3. Folder and name in the CLI.** `project::{place, new_folder, folder_name, name_var, check_name}`, `tui::ask_name`,
  `apply` and `plan_update` in `main.rs`, help texts.
- [x] **4. Close.** Lint, the whole `beals` test suite, a run on a real terminal, follow-ups.

Tests: `tests/project.rs` (engine and folder rules) and `tests/cli.rs` (commands).
