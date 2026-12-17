# path-guard template

2026-12-17. Status: approved by the owner in conversation ("1 keep, 2 ship", then "do all the rest autonomously"); implemented in the same session. Short design (a small change: a copy of an existing guard plus wiring), no builder check.

## Intent

This repo's path guard (`.githooks/`) keeps machine paths, personal mail addresses, the machine's user name and non-noreply commit emails out of commits. Other repos (alt-tab, PCPanel-rs, lghub-rs) want the same. It becomes its own small template, `path-guard`, applied with `beals apply path-guard`; it is not part of `ai-coding` or `rust`. This closes the "A `path-guard` template" item under Deferred work in `../plans/2026-12-17-beals-json-ai-coding-session-followups.md`.

## Result

| File | Notes |
|---|---|
| `.githooks/check-paths.sh`, `check-paths.awk`, `pre-commit`, `pre-push`, `test.sh`, `allowed-emails` | Byte-identical copies of this repo's. Not Jinja-templated (none holds Jinja syntax) |
| `.githooks/allow-paths` | Comments plus `.githooks/test.sh` (it holds fake paths on purpose). This repo's own entries stay out |
| `.claude/rules/path-guard.md` | The relative-paths rule and how to check it. A separate whole file, so it never collides with `ai-coding`'s rules |
| `.github/workflows/path-guard.yml` | One job, same script on a push to `main` or a pull request. Wrapped in `raw` so `${{ }}` survives rendering |
| `mise.toml` | Tasks `hooks`, `check-paths`, `hooks-test` (TOML merge, shares the file with `rust` and `ai-coding`) |

No `[vars]`. No `.claude/settings.json` and no `.gitignore` lines: the guard is plain git hooks, not Claude Code hooks, so there is no hook group to `_tag` and nothing for the JSON or line merge to do.

## Decisions (the owner's)

- Keep the email check: the identity check, `allowed-emails` (noreply only) and the personal-mail rule.
- Ship the CI workflow.

## Approaches

- **One template, no variables (chosen).** The email check is woven into one script, so a variable would mean editing the script per repo. A repo that wants less edits its copy; `update` three-way merges.
- **Hooks only, CI left to each repo.** Smaller, but hooks exist only in clones that ran `mise run hooks`; CI is the one check that cannot be skipped.
- **Paths and emails as two templates.** Needs a split of `check-paths.sh` and its awk, and two copies of the hook wiring. Not razor-focused.

## Constraints and calls

- The `hooks` task also runs `chmod +x` on the two hooks (via `bash -c`, which also works from `cmd`): beals writes files without an executable bit, and git silently ignores a non-executable hook on Linux and macOS.
- `check-paths` compares with `origin/main`, as here.
- The CI action is pinned by commit like this repo's `test.yml`.
- This repo's own `.githooks/` stays the original and the template holds a copy; adopting the template here (to end the duplication) is a separate step. The template's `test.sh` is listed in this repo's `allow-paths` under `templates/`.

## Tests

None for the template itself: the owner's call is that templates get no tests of their own. The guard's behaviour is covered by its `test.sh` (`mise run hooks-test`), which ships with it. Not verified: a build of `beals` with the template embedded, and an `apply path-guard` run (the owner asked for no build; a first test build hit the Windows paging-file error anyway).

## Known limits

- A repo that commits the files from Windows records them without the executable bit; a Linux or macOS clone gets it from `mise run hooks`, and CI runs the script with `bash` directly. `git update-index --chmod=+x` on the two hooks fixes the committed mode.
- `bash`, `git` and `awk` are required (Git Bash has all three on Windows).
- The workflow assumes the default branch is `main`.
