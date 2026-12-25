# Paths in committed files

**Only relative paths in committed files** (docs, plans, comments, scripts, examples, tests).
Point at another repo from this repo's root (`../other-repo/src/x.rs`), never with a drive letter,
a network share or a home, user or WSL mount folder: they leak the user's name and PC layout.

The path guard in `.githooks/` checks what a commit adds: machine paths, personal mail addresses,
this machine's user name and commit emails that aren't noreply addresses.

- `mise run hooks`: turn on its pre-commit and pre-push hooks (`.config/hk/path-guard.pkl`, run by
  hk), once per clone. It needs Git 2.54 or newer if `core.hooksPath` is set.
- `sh .githooks/check-paths.sh staged`: check what is staged now.
- `mise run check-paths`: check the commits not yet on `origin/main`.
- `mise run hooks-test`: test the guard itself.
- On Windows, run all but the first from Git Bash: they need `sh`.
- CI runs it on every push and pull request (`.github/workflows/path-guard.yml`).

The exception is a path that says nothing about a person or a PC, such as a made-up one in a test or
`Program Files`. The guard can't tell, so put `path-ok` on its line, or list the file in
`.githooks/allow-paths`. It checks only added lines, so older ones may lack the mark. Never skip the
hooks with `--no-verify`.
