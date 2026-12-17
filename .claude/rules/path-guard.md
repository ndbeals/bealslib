# Paths in committed files

**Only relative paths in committed files** (docs, plans, comments, scripts, examples, tests).
Point at another repo from this repo's root (`../other-repo/src/x.rs`), never with a drive letter,
a network share or a home, user or WSL mount folder: they leak the user's name and PC layout.

The path guard in `.githooks/` checks what a commit adds: machine paths, personal mail addresses,
this machine's user name and commit emails that aren't noreply addresses.

- `mise run hooks`: turn on its pre-commit and pre-push hooks, once per clone.
- `bash .githooks/check-paths.sh staged`: check what is staged now.
- `mise run check-paths`: check the commits not yet on `origin/main`.
- `mise run hooks-test`: test the guard itself.
- CI runs it on every push and pull request (`.github/workflows/path-guard.yml`).

A deliberate path goes in `.githooks/allow-paths`, or on a line that carries `path-ok`. Never skip
the hooks with `--no-verify`.
