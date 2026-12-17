# Docs and worktrees

Design docs and plans go in `docs/superpowers/{specs,plans}/` (create the folders when you need
them). Before changing an area, check for a `plans/*-followups.md` file with its known issues. When
brainstorming in the foreground, write them in the main checkout so they're visible in the editor; a
worktree starts when implementation starts. Background jobs work in a worktree and commit locally,
unless the user says otherwise; share local file paths to the docs.

To merge a worktree branch into `main`, exit the worktree first (`ExitWorktree` with
`action: "keep"`, or `cd` to the root checkout), then run the merge from the root checkout.
`main` is checked out there, so it can't be checked out or merged into from inside a worktree.
