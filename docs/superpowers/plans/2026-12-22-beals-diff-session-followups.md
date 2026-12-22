# `beals diff`: session follow-ups

What was left on 2026-12-22, after `beals diff` got named sides, colour through `delta`, the update preview with
`--mine`, and the viewer (`ee5c55b`, `c779142`, `bf0b7eb`, `89f4013`, `06559cd`). There is no plan file; the
behaviour is in [the CLI design](../specs/2026-12-12-beals-cli-template-design.md).

## Bug

- [x] **Ctrl+C in `delta`'s pager leaves the pager behind.** With `beals diff --no-tui` on a terminal and a diff
  longer than the screen, Ctrl+C ends `beals` but not `less`: the shell's prompt appears over a pager that still
  holds the terminal. Seen in tmux on Linux. `q` works, and the viewer is not affected. `delta()` in
  `crates/beals/src/main.rs` only waits for its child; it should outlive Ctrl+C until the pager is closed, as git
  does. `--dry-run` and `--review` print through the same function.
  Fixed on 2026-12-22 in `print_diff`: Ctrl+C does nothing to `beals` while `delta` runs, and ends it again
  afterwards, also at the `--review` question. Checked by hand in tmux on Linux; the Windows code passes clippy
  but never ran.

## Deferred

- **Folding, and picking individual changes to accept**: in [the beals follow-ups](../../beals-follow-ups.md),
  with why that means replacing `delta` in the viewer. To decide first: does turning a change down mean never
  offering it again, or asking at the next update? The lock has to store the answer.
- **Conflicts and notes are not in the viewer.** They are printed on stderr once it is closed. The diff itself
  shows the files as they are with no conflict settled.
- **`--mine` always lists deliberate differences** such as `workspace.version`. An ignore list was left out until
  that is a nuisance.
- **`--dry-run` diffs still say `a/` and `b/`**, not `project/` and `updated/`: `apply` and `semver` share the code.

## Not verified

- **Nothing ran on Windows or macOS**: colours, finding and starting `delta`, its pager, the viewer.
- **No test starts `delta`.** The viewer's tests pass it a stand-in, and the rest was checked by hand in tmux with
  0.25.0. That covers `delta_command`, `coloured` (also its colours without `delta`) and `delta()` in `main.rs`.
- **Nobody but the author read the code.**

## Small limits

- In the viewer `delta` writes to a pipe, and then it did not ask the terminal for its background colour. A light
  terminal probably gets the dark colours unless the git config has `light = true` under `[delta]`.
- `coloured` turns side by side on and off with `GIT_CONFIG_PARAMETERS`, the variable behind `git -c`, because
  `delta` has no flag to turn it off. That is git's internal format, and it replaces any value already set.
- `diff` leaves out "another template owns it" notes, because every update repeats them. The first one for a new
  file is left out too; `update` still prints it.
- The viewer runs `delta` again for each file shown and each resize (about 0.05 s). Only the last result is kept.
