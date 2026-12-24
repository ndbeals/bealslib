# Git

Never push to a remote unless explicitly asked. Commit locally only.

Commit subjects read `type(scope): summary` (`feat`, `fix`, `docs`, `style`, `refactor`, `test`,
`chore`); the body says why, not what. Never skip hooks.

hk runs the git hooks in `.config/hk/`; its `commit-msg` hook rejects other subjects. Turn them on once
per clone with `mise run hooks`. A hook of the project's own goes in a new file there.

No merge commits from `git pull` on `main`: the `pre-push` hook refuses them, and `mise run hooks` makes
pulls rebase (`pull.rebase=merges`). Merging a branch into `main` is fine.
