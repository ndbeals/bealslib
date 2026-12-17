# Session follow-ups: CLAUDE.md audit, first-use guide, migrate-to-bealslib template

Things left over from the 2026-12-16/17 session that audited CLAUDE.md, planned how to start using
bealslib in the apps, and added the `migrate-to-bealslib` template.

## Blocking first use

- Done: newer tags exist (up to `v0.1.10`), and `mise run lint` and `mise run test` passed on
  `02d8fac` (Windows).

## Unchecked

- Done (2026-12-17): `TRYBUILD=overwrite` works with the pinned trybuild 1.0.127. It wrote the new snapshots of beals-config's `compile_fail` (`a2c79ad`), and a run over both crates' current ones changes nothing.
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
- The skill hard-codes the GitHub URL and the layout where repos sit side by side
  (`../bealslib`). Its way of finding bealslib from inside a worktree
  (`git rev-parse --git-common-dir`/../..) hasn't been tried on Windows.
- It assumes the app uses nextest and has `docs/superpowers/plans/`. Both hold for the current
  apps, which use the ai-coding and rust templates.

## Shortcuts with a known risk

- The local-checkout override is an uncommitted `.cargo/config.toml` in the folder that holds
  the repos, with `[patch."https://github.com/ndbeals/bealslib"]`. It affects every repo below
  that folder, and nothing reminds you it's there: an app keeps building against your local
  checkout instead of its tag until you delete the file. Remove it after each migration. (It was gone on 2026-12-17.)

## Housekeeping

- The folder that holds the repos still has the old `lghub-rs` checkout next to `tavo`. Check
  which one is current before migrating.
