# Crate lists in beals templates: design

2026-12-22. Status: approved by the owner. Piece 3 of the template work, after
[project name](2026-12-22-beals-project-name-design.md). It settles piece 3 of
[the notes](2026-12-22-project-name-and-crate-lists-notes.md).

**Goal:** `beals apply rust` can create a project's first crates, named by one pattern. Leaving the lists blank works as today.

## The owner decided
- Two optional lists: programs (`main.rs`) and libraries (`lib.rs`).
- The name pattern is `{{ project_name }}-{{ crate }}`, and the project can edit it.
- Typing the project's own name gives the bare name: `beals`, not `beals-beals`.
- Only `apply` writes crate files. `update` never touches or adds them.

## What it looks like
```
programs      = beals, cli
libraries     = core, beals
crate_pattern = {{ project_name }}-{{ crate }}     (hidden while both lists are blank)

crates/beals/       Cargo.toml  src/main.rs  src/lib.rs
crates/beals-cli/   Cargo.toml  src/main.rs
crates/beals-core/  Cargo.toml  src/lib.rs
```
Without the form: `beals apply rust --set programs=beals,cli --set libraries=core,beals`

## Approaches
- **A (picked): a `[[repeat]]` entry in `template.toml`** names the folder, its lists and the pattern variable. Repeated folders are always write-once. One folder serves both lists.
- **B: the same, plus a separate write-once setting for any file.** More general, but nothing needs it yet.
- **C: no manifest entry, the folder's name says what it repeats over.** Less to write, but one folder can't serve two lists, so a crate that is both would clash.

## Lists
- A variable can have `type = "array"` with text items, checked by the usual JSON Schema keywords (`items`, `uniqueItems`).
- The form and `--set` take names separated by commas. Spaces around names and empty parts are ignored; blank means no crates.
- `.config/beals.lock` stores a normal TOML array: `programs = ["beals", "cli"]`. The format version stays 1.
- Old locks need no migration: a missing list is empty.

## Names and paths
- Any file or folder name in a template can hold variables. The result must stay inside the project, and two files may not end up with the same path.
- If a variable in an ordinary file's name changes, `update` writes the new path and leaves the old file, with the existing "removed from the template" note.
- The template has one folder, `crates/{{ crate_name }}/`. In it, `crate` is what was typed and `crate_name` the full name.
- ```toml
  [[repeat]]
  folder = "crates/{{ crate_name }}"
  lists = ["programs", "libraries"]
  item = "crate"
  name = "crate_name"
  pattern = "crate_pattern"
  ```
- A name in both lists is rendered once. `main.rs` and `lib.rs` each check their list, and a file that comes out blank is left out, as today.
- Full names follow the project-name rule. An invalid name, a broken pattern, or two entries giving the same name (ignoring case) is an error before anything is written.

## apply, update and diff
- `apply` leaves a crate folder that already exists and is not empty completely alone, and says so.
- `update` and `diff` skip repeated folders. Edited, renamed, deleted and hand-made crates are never reported, and renaming the project creates nothing.
- `update` keeps the stored lists and pattern as a record of what `apply` used: it does not check them, ask for them, or show them in its form. `update --set` on one is an error that points to `cargo new`.
- The lock keeps the lists but not the crate files.
- In a project whose `Cargo.toml` already lists its own `members`, that list is kept and `apply` prints a conflict note, as today. The new crates are written, but the user adds them to `members`.
- If writing fails halfway, such as on a full disk, a retry leaves a half-written crate folder alone. Delete that folder first. The checks before writing make this rare.

## The rust template uses it first
- `Cargo.toml`: the full name; version, edition, rust-version and lints from the workspace; license only if the template's own `license` answer is on.
- `main.rs` is an empty `main`. `lib.rs` is one doc line with the crate's name. No dependencies between crates.
- `crates/.gitkeep` is only written when both lists are blank.

## Not included
- Adding, renaming or removing crates through `beals`; write-once files outside repeated folders; lists of anything but text.

## Tests
- Lists in the form, `--set` and the lock; an old lock updating with no crate changes; names in one list, both and the project's own.
- Bad names and patterns write nothing; an existing crate folder stays untouched; `update` and `diff` after editing, deleting and renaming.
- One real check: apply `rust` with both lists to a temporary project, and `cargo check` passes.

## Left to the builder
- Function signatures, message wording, and where the repeat code lives. The version must be bumped before real use, as the piece 2 follow-ups say.
