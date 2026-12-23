# beals crate lists: follow-ups

What [the plan](2026-12-22-beals-crate-lists.md) left open. Design:
[crate lists](../specs/2026-12-22-beals-crate-lists-design.md).

## Needs the owner

- **Release a new version before using the lists on real projects.** The code still says 0.3.1. An older `beals` with the
  same number accepts a lock with the lists and drops them when it writes.
- **Push `main`.** Nothing from this session is pushed.

## Not verified

- **Windows and macOS:** nothing here was run there. That includes a template folder called `{{ crate_name }}`, which is a
  valid name on both.
- **The update form without the lists** (`tui::fill_update`) has only been tested without a terminal. The apply form was
  driven through a real terminal on Linux.

## Limits

- A program whose full name is `build` or `deps` is written, but Cargo then refuses the workspace. The default pattern can't
  give such a name, unless the project itself has it.
- A bad pattern or full name shows only after the last form, so the answers are lost.
- In a project with its own `members` list, the new crates must be added to it. `apply` prints a conflict note.
- A write that fails halfway leaves a crate folder that a retry skips. Delete the folder first.
