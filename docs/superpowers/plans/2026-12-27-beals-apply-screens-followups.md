# The screens of `beals apply`: follow-ups

What was left out or not checked. Design: [apply screens](../specs/2026-12-27-beals-apply-screens-design.md).

## Not verified

- Windows Terminal and macOS: only Linux, in tmux, at 100x30, 80x24 and 44x10. The signs `✓` and `▸` need a font that has them.
- Light colour themes.

## Limits

- **The tree of templates doesn't fold**, and no key jumps to the next template.
- In a narrow list (80 columns, long values) the words `from …` and `fills …` are left out; the signs `<` and `>` stay, and the
  pane on the right names the template.
- **`--set programs=foo` goes to every template that has the variable**, so with `apply rust,release` the release still
  builds `foo` while the crate is `app-foo`. In the forms each has its own answer.
- **`release` doesn't suggest the crates `rust` is about to make.** It asks for their full names.
- **Nothing warns about a template applied without the one it builds on** (`release` without `rust`). A manifest has no key
  for that; only the description says so.
- **Conflicts during `apply` are listed in the review, not settled there**, and the exit code stays 0. `update` has the
  resolver.
- The review names no template for the files of a `[[repeat]]` folder, as the lock doesn't record them.
- Schema messages other than the project name's are still those of `jsonschema`, with the raw pattern.
- The resolver shows a changed array as one block, with nothing that marks the difference. Its pane titles can be cut off.
