# beals template variables, forms and resolver: session follow-ups

What the session that implemented `2026-12-16-beals-template-vars-tui.md` (spec `../specs/2026-12-16-beals-template-vars-tui-design.md`) left open, skipped or could not check. Written 2026-12-17, after the merge into `main`. The branch is deleted; its history is in `main` (merge `46aa7eb`).

## Not verified

- [ ] **The two manual terminal checks were never run** (plan Task 7 step 5, Task 8 step 5; both still unticked in the plan). No real terminal was available, and the user asked to be asked first. The spec's status line already says `implemented`, so it overstates. Run: `beals apply rust` in a scratch folder (form shows, Esc leaves the terminal normal and writes nothing, Enter writes); `beals update` in a scratch git repo with a conflicting edit (every key, Esc writes nothing, finishing writes the choice, exit 0 and 1). Do both in Windows Terminal too. Partly done 2026-12-24 in a Linux pseudo-terminal: `apply path-guard,rust` cancelled and finished, and `update` with a conflict cancelled, as a dry run (exit 1), and settled with `t` (exit 0). Still open: the other keys, and Windows.
- [ ] **Never exercised on a real terminal:** `tui/terminal.rs` (raw mode and alternate screen restore on error and panic, the kitty keyboard path, which crossterm never takes on Windows, bracketed paste), AltGr typing, Caps Lock keys, scrolling, pasting a line break, the form's cursor position. Tests drive the state machines and ratatui's test backend only.
- [ ] **The full workspace test run was not repeated on `main` after the merge.** Only `cargo nextest run -p beals` (154 tests) ran there, after the fix commit `d9c90dd`. The 690-test `mise run test`, lint and build were on the branch. `graphify update .` was not run on `main` after the merge.
- [ ] **Several fixes were never seen failing on their own.** In the final fix pass the tests were written first but the whole test set failed to compile, so only a mutation check (four of them) showed those tests catch their bug. The rest (picker commit on Tab, paste, caps lock, clean-merge count, `answers`, the diff message, apply listing every problem) were mutation-checked on 2026-12-17: every test failed as it should, after the one for `answers` was made stricter (`4e90125`). Still not checked: the no-terminal error, which needs a pseudo-terminal. Done: the count of clean merges, now in `flow.rs`, is tested in `tests/flow.rs`, as `answers` and the whole loop are. In Task 5 (text merge) the red run was skipped; its contract text was captured from the old code first.
- [ ] **One sccache failure** ("Compiler not supported") building `beals-config`'s own test target during `mise run test`; the re-run passed. Not understood.

## Shortcuts with a known limit

- **Scrolling and the cursor:** done (`53b7fe5`), the resolver counts wrapped rows and the form's cursor goes by display width. Some emoji and zero-width characters can still make the resolver count a row too few.
- **`exists()`** in manifest expressions: only the last path part is case-insensitive and only a trailing `*` is a wildcard (`vars.rs`).
- **`when` failing to evaluate** after the form starts shows the variable (`Form::refresh`); the form's start surfaces the error once. A hidden variable keeps whatever was typed in it rather than going back to its default.
- **`update` on a terminal** loops plan, form, plan. Done (`5856cdc`, `ebc62fa`): when two templates keep undoing each other's value it stops and names both, even if some value would fit both. The loop is in `flow.rs` now and is tested with a scripted user.
- **`apply --help`** shows the template table indented four spaces, because the help renderer reflows anything else; `build.rs` writes it and shares `src/table.rs` with `list::table` through `#[path]` (two compile units, one source).
- **A computed empty string that fails its schema means "no default"** (`vars::defaults`): a template author whose expression returns `""` on purpose gets "is required" rather than an error.
- **`default_expr`:** done (`d0de7b7`), an unknown function fails at load. A wrong result type still shows only when it is evaluated.
- **`toml`'s `preserve_order` is on for the whole workspace build** (needed so variables keep manifest order). The lock's variables are written sorted to hide it, but other crates using `toml::Table` now get insertion order. All tests pass with it.
- **`jsonschema`** is used with default features off, so `idn-email` / `idn-hostname` formats and external `$ref` are off. Done (`d0de7b7`, `9578aaa`): `format` is now checked (it was ignored), tested, and a misspelled one fails at load.

## Left for others to rule on (the final reviewer's "declined to judge")

- A SIGTERM, SIGHUP, Ctrl-Break or closed window while a screen is up (the spec names only crash, Ctrl-C and error).
- Done (`6155ad3`, `1a2d684`): a file or the lock edited on disk while the resolver is open, or any time after `beals` read it, is refused by name and nothing is written. Left: a change in the instant between the check and one file's write stops there, with the files before it written and the lock unchanged.
- `TERM=dumb` or a CI pty that reports as a terminal: `--no-tui` is the way out.
- Unknown JSON Schema keywords (a typo like `minlength`) pass through silently, as the spec says.
- `update --set` overrides a valid stored value for every selected template declaring the name. Done (`5856cdc`): kept, and the help says so.

## Process

- **TDD slips:** in Tasks 5 and 6 and in the first review fix I wrote implementation before its tests once each. Task 6's was set aside and redone; the others were not.
- **A stray worktree** was made once by calling `EnterWorktree` without `path` (removed at once).
- **`git add -A` on `main`** swept in another session's untracked file once (`docs/superpowers/specs/2026-12-17-beals-semver-design.md`); it was taken back out with an amend before anything else happened. At wrap-up `main` also shows someone else's uncommitted `engine.rs` change and `tests/diff.rs`, which were not touched.
- **The SDD ledger was deleted**, as the skill says. The rulings are in the final message of the session and in the commit messages; the rest is in git history.

## Pre-existing, not from this work

- Done (`dee324a`): `mise run build` warned that `beals-ipc` has an unused dependency (`tracing`).
