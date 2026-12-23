# `[once]` in templates: session follow-ups

What was left on 2026-12-22, after templates could name files and keys a project gets only once (`1940588`). The
behaviour and its known limits are in [the design](../specs/2026-12-22-beals-template-once-design.md).

## To do

- **`../solidcraft-scad` is still on the templates of 0.1.12.** It is the only other project beside this repo that has
  a `beals.lock`. A `beals diff` with 0.3.7 showed three conflicts, all in `mise.toml`, where the project differs on
  purpose: `tools.uv`, `tools.sccache` and `tasks.test.run`. It also adds hk hooks, while that project already has
  commitlint and `githooks:*` tasks: look at how those fit together first.

## Bug

- **An older `beals` can undo newer templates if both have the same version.** The lock only records the version, and a
  `beals` built from `main` has the version of the last release. This repo's lock was written by such a build as
  0.3.5; then the released 0.3.5, which mise puts first on `PATH`, accepted it and brought the hooks from before hk
  back. Reproduced file for file, and repaired by running the update again with 0.3.7. It can happen again whenever
  templates change on `main` and `beals update` runs before the release. Not fixed. An idea: give builds from `main` a
  version of their own.

## Shortcuts

- **A mistyped key under `[once]` does nothing, without a word.** A wrong path is refused, but a key isn't looked up in
  the file: that is only known once it is rendered. `tests/once.rs` covers the built-in templates' entries.
- **A template's change to the comment above such a key is dropped without a note.** The comment goes with the key when
  `without_given` takes it out. Seen in the code, not tested.
- **If two templates ship the same file, each must name the key itself.** One naming it doesn't cover the other.

## Left out

- **`.githooks/allow-paths` still shows in `diff --mine`.** Every project adds lines to it, but under `[once]` the
  template's new lines would no longer arrive. It needs a rule for lines like `.gitignore`'s, if it becomes a nuisance.
- **`CLAUDE.md` as a whole is under `[once]`,** so later changes to the template's text don't reach projects that have it.

## Not verified

- **The full workspace tests passed just before the rebase onto `44ede64`.** After it only `beals`' tests and the lint
  ran.
- **`[once]` keys in JSON files** have tests, but no built-in template uses them.
- **Nobody but the author read the code.**
