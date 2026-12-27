# beals crate lists: follow-ups

What [the plan](2026-12-22-beals-crate-lists.md) left open. Design:
[crate lists](../specs/2026-12-22-beals-crate-lists-design.md).

## Needs the owner

- **Release a new version before using the lists on real projects.** The code still says 0.3.1. An older `beals` with the
  same number accepts a lock with the lists and drops them when it writes (read from the code, not tried).
- **Push `main`.** Nothing from this session is pushed.
- **Run `beals update` here after the release.** This repo's own lock has no lists or pattern yet. No crate is touched.
- **Look over the agent's own choices.** The approved design does not mention these:
  - Applying a second template later does not reuse the lists or pattern in the lock, only its own defaults. Templates
    applied in one command did share them; since 2026-12-27 they don't either, as `release` took `rust`'s names for programs.
    This is an exception to the shared answers of piece 2.
  - Two ordinary files whose paths differ only in case are an error, on every OS.
  - The error for `update --set programs=…` names `cargo new`, although any template can use `[[repeat]]`.

## Not verified

- **Windows and macOS:** nothing here was run there. That includes a template folder called `{{ crate_name }}`, which is a
  valid name on both.
- **The update form without the lists** (`ask_needed` in `flow.rs`) has only been tested without a terminal. The apply form was
  driven through a real terminal on Linux.
- **CI:** no run has seen this code. The test `listed_crates_build` starts a real `cargo check` with the toolchain the
  template pins, so it is the likeliest to differ there.
- **The fixes after the review** (`ba0a2bd`) have tests, but nobody reviewed them again.
- **Crates called `core`, `std` or `test`**, possible with the pattern `{{ crate }}`: written, never built.

## Limits

- A program whose full name is `build` or `deps` is written, but Cargo then refuses the workspace. The default pattern can't
  give such a name, unless the project itself has it.
- Done (2026-12-27): a bad pattern or full name shows only after the last form, but in the review, from where the user can go
  back to it.
- In a project with its own `members` list, the new crates must be added to it. `apply` prints a conflict note.
- A write that fails halfway leaves a crate folder that a retry skips. Delete the folder first.
- `update --set project_name=new` leaves the crates under their old names, by design.
- The form shows a list's `items.pattern` but not an `items.enum`. No template has one.
- One `[[repeat]]` folder inside another is neither supported nor refused.
