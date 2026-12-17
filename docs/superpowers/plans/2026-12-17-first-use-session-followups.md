# Session follow-ups: CLAUDE.md audit, first-use guide, migrate-to-bealslib template

Things left over from the 2026-12-16/17 session that audited CLAUDE.md, planned how to start using
bealslib in the apps, and added the `migrate-to-bealslib` template.

## Blocking first use

- **The only tag is behind main.** `v0.1.0` is on GitHub at `b7750de`. It predates the
  ai-coding split, the ai-coding plugins and the `migrate-to-bealslib` template, and `main` is
  6 commits ahead of `origin/main`. Push and tag a new release before an app needs any of these.
- **The full gate hasn't run since the merges.** `mise run test` and `mise run lint` weren't
  run this session, and CI status on `origin/main` wasn't checked.

## Unchecked

- `TRYBUILD=overwrite` (CLAUDE.md, Testing) hasn't been tried with the pinned trybuild version.
- The update variables CLAUDE.md lists (`BEALS_CONFIG_UPDATE_SCHEMA`, `BEALS_UPDATE_GOLDEN`) were
  found by grep. `beals-golden` takes its variable name from each caller, so new ones won't
  show up there. The two names are also inconsistent: consider one name for all of them.
- `aa77cdb` (if/else in the beals-ipc pipe DACL test) was committed without running the
  beals-ipc tests.
- The tavo prompt (given in chat, not committed) lists which bealslib crates to adopt, in order,
  based on what was extracted from tavo's old repo. Nobody checked that list against tavo's
  current modules or its CLAUDE.md. A grep for golden-file helpers in the old repo's
  `lghub-ipc/src/schema.rs` and `lghub-gui/src/theme/resolve.rs` found nothing.

## migrate-to-bealslib template (066e68b)

- It hasn't been applied to a real project yet. tavo is the first planned user.
- Its `template.toml` has no `description`. The template-vars TUI plan
  (`2026-12-16-beals-template-vars-tui.md`) gives every manifest one, so add it there.
- The skill hard-codes the GitHub URL and the layout where repos sit side by side
  (`../bealslib`). Its way of finding bealslib from inside a worktree
  (`git rev-parse --git-common-dir`/../..) hasn't been tried on Windows.
- It assumes the app uses nextest and has `docs/superpowers/plans/`. Both hold for the current
  apps, which use the ai-coding and rust templates.

## Shortcuts with a known risk

- The local-checkout override is an uncommitted `.cargo/config.toml` in the folder that holds
  the repos, with `[patch."https://github.com/ndbeals/bealslib"]`. It affects every repo below
  that folder, and nothing reminds you it's there: an app keeps building against your local
  checkout instead of its tag until you delete the file. Remove it after each migration.

## Housekeeping

- Stale worktrees: `.claude/worktrees/beals-ipc` (its branch is merged) and
  `.claude/worktrees/wt-12152159` still hold old CLAUDE.md copies. Remove them with
  `git worktree remove` once nothing in them is needed.
- The folder that holds the repos still has the old `lghub-rs` checkout next to `tavo`. Check
  which one is current before migrating.
