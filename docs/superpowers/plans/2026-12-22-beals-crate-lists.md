# beals crate lists: implementation plan

> **For agentic workers:** run natively with superpowers:executing-plans; the tasks share `engine.rs`.

**Goal:** `beals apply rust` can create a project's first crates from two lists and a name pattern.

**Architecture:** a new `repeat.rs` reads `[[repeat]]` and works out full names. `Template::render` keeps to the ordinary
files, so `update` and `diff` never see repeated ones; only `plan_apply_vars` plans those, after the template's own files.

**Spec:** [design](../specs/2026-12-22-beals-crate-lists-design.md)

## Global constraints

- Lock format version stays 1; a lock without the lists updates with no crate changes.
- Full names follow the project-name rule. No new dependency.
- Nothing is written if a name or pattern is bad.

## Review focus

- `Core, core`: one folder on Windows, so an error.
- `crates/beals` exists but is empty: it is used. With any file in it: left alone.
- A crate deleted or renamed after `apply`: `update` and `diff` say nothing.
- `update --set project_name=new`: no second set of crates.
- A stored pattern that is no longer valid: `update` still works.

## Tasks

- [ ] **1. List variables.** `VarType::List` for `type = "array"`, text items only; `Var::read` splits at commas; the form
  shows and edits a list as text. Tests: `tests/vars.rs`, `tests/form.rs`.
- [ ] **2. Paths and repeats in a template.** Rendered paths, an error for two files with one path;
  `repeat::{Repeat, parse_repeats}`, `Template::{repeats, apply_only, render_repeated}`. Tests: `tests/repeat.rs`.
- [ ] **3. Engine and CLI.** `plan_apply_vars` writes repeated folders; `update` neither checks, asks for nor accepts their
  variables (`tui::fill_update`). Tests: `tests/repeat.rs`.
- [ ] **4. The `rust` template.** The variables, the crate folder, `.gitkeep` only without crates; `cargo check` on an applied
  project. Tests: `tests/rust_template.rs`.
- [ ] **5. Close.** Lint, the `beals` tests, one run on a real terminal, a review, follow-ups.
