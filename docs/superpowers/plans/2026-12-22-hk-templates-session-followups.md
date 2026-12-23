# Git hooks through hk: session follow-ups

What was left on 2026-12-22, after all git hooks moved to hk (`c2d74c1`, released in v0.3.6). There is no plan or
design doc: the reasons are in the commits `814f32d`, `673cbad`, `9769f79` and `e488c22`.

How it works: `ai-coding`, `rust` and `path-guard` each ship the same `hk.pkl`, which loads `.config/hk/*.pkl`, and a
file of their own there. `mise run hooks` turns the hooks on, once per clone.

## Before using it in the apps

- **A project with an `hk.pkl` of its own gets no template hooks, the path guard included.** `beals apply` keeps that
  file and says "exists; left as it is", so nothing loads `.config/hk/`. `../tavo` is such a project: replace its
  `hk.pkl` with the template's (its one check, commit subjects, is in `ai-coding`).
- **Don't apply v0.3.5's templates.** That release has the half-done version: the task is called `hk-install`, the path
  guard isn't on hk, and with both `rust` and `ai-coding` the second one records `hk.pkl` as skipped. A later update
  keeps it skipped, and says so every time, because `plan_template` looks at the old skips before it looks for an
  identical file (`crates/beals/src/engine.rs`). Swapping the two checks fixes it.
- **A project whose path guard is from before hk** gets a conflict on `tasks.hooks` in `mise.toml` if it also has
  `ai-coding` or `rust`: it must end up as `hk install --mise`. Delete the old `.githooks/pre-commit` and
  `pre-push` by hand. Until `mise run hooks` is run again, only CI checks paths there.

## Not verified

- **Windows and macOS.** No hook has run there. The path guard's need `sh`, which hk should find because git starts it
  from its own shell.
- **Git older than 2.54.** hk then writes its hooks as files into `core.hooksPath`, which can be `.githooks/`.
- **A real push.** The pre-push hook was tested on a throwaway repository and by hand here (`git hook run`).
- **The cause of the runaway `mise x -- hk` processes** in this session. mise ran with an empty `MISE_DATA_DIR` while
  the normal shims were on `PATH`, and started installing every global tool; the loop through the shims is a guess.
  It didn't happen with the normal data folder. Don't test mise with a data folder of its own unless the shims are off
  `PATH`.
- **The full workspace tests and lint.** Only `beals` was tested and linted.

## Shortcuts

- **`NO_HOOKS` in `crates/beals/src/semver.rs` doesn't turn off hk's hooks.** It clears `core.hooksPath`, and hk's
  are in the git config. No harm now: hk.pkl has only `pre-commit`, `commit-msg` and `pre-push`, which those git
  commands don't run. It matters once a `post-checkout` or `post-merge` hook is added.
- **`hk.pkl` names the three hooks it loads.** A hook file for any other git hook is ignored without a word: add the
  hook's name to the list in all three templates (`upgrades_the_tools_it_shares` checks that they match).
- **`.githooks/` holds scripts, not git hooks,** since CI and each project's `allow-paths` use that path.
- **The `rust` hook only checks formatting.** clippy and tests are left to CI, because they are slow.

## Tidy up

- The worktree `.claude/worktrees/hk-hooks` and its branch `worktree-hk-hooks` are merged and can go.
