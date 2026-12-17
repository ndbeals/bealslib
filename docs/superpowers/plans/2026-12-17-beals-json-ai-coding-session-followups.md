# beals: JSON merge, gix, ai-coding and diff session follow-ups

What the session that added JSON merging, replaced every `git` subprocess with `gix`, split the AI setup out of `rust` into `ai-coding`, adopted that split in this repo and fixed `beals diff` left open, skipped or could not check. Designs: [2026-12-16-beals-json-merge-design.md](../specs/2026-12-16-beals-json-merge-design.md) and [2026-12-16-ai-coding-template-split-design.md](../specs/2026-12-16-ai-coding-template-split-design.md). Written 2026-12-17.

## Not verified

- [ ] **`_tag` on hook objects was only tried in headless mode.** A `claude -p` run with `_tag` on a hook group and on a hook object still ran its `SessionStart` hook. Not checked: the interactive `/hooks` screen, and whether Claude Code drops unknown keys when it rewrites `settings.json` itself (permissions UI, `/hooks` editing). The community settings schema sets `additionalProperties: false` on both objects, so editors may warn. If Claude Code ever drops the tags, an edited hook duplicates on the next `update` (whole-item matching).
- [ ] **`scripts/install-ai-plugins.sh` ran once, here, with every marketplace already known.** The `marketplace add` branch never ran, so a clean machine is untested. Whether a GitHub source under `extraKnownMarketplaces` works in a *project* settings file is unconfirmed. Done (`6f1ab09`): the script no longer guesses "already installed?"; it goes on with the other plugins and exits 1 if one failed. It relies on `claude plugin install` exiting 0 for an installed plugin, as seen here once.
- [ ] **The restore check (`git::can_restore`) now runs on `gix` status.** Tests cover a modified, staged, untracked, ignored, never-committed, assume-unchanged and skip-worktree file, a subfolder, no repository, an `autocrlf` checkout, a linked worktree, symlinks and another case spelling. Not covered: submodules, sparse index, an untracked cache or fsmonitor. It is the guard that stops `beals` overwriting uncommitted work.
- [ ] **Only the `beals` crate was tested.** `mise run test` and `mise run lint` for the whole workspace were never run (158 `beals` tests and `cargo clippy -p beals` passed). `gix` adds about 60 crates; the first parallel test build hit a Windows "paging file too small" error, and `--build-jobs 2` avoided it.
- [ ] **`ai-coding` alone has no PATH hook.** Its graphify hooks call bare `graphify`; the mise PATH hooks live in `rust`. A repo with only `ai-coding` needs Claude Code started from a mise-activated shell.

## Shortcuts and known limits

- **`cargo nextest run --workspace --all-features` fails** in `beals-daemon`'s `plan_fail`, while `mise run test` passes. `beals` turns on serde_json's `arbitrary_precision` (the JSON merge needs it), every crate in the same build gets it, and trybuild then writes a `Cargo.toml` cargo can't read. The `test` task therefore runs `beals` apart (`2871152`); by hand, add `--exclude beals`. Moving the profile section that holds `opt-level` to `.cargo/config.toml` might end the split; not tried, and the `rust` template would differ.
- **JSON arrays:** an untagged item you edited cannot be recognised, so a later template change to it is appended beside yours (`shortcut:` comment in `crates/beals/src/merge/json.rs`). A changed file is re-serialized with its detected indent, so hand-compacted arrays expand, and `beals diff` shows that as noise.
- **`beals diff`** is not byte-identical to git: the file mode is always 100644 and a deleted file's header differs. `user.name` outside a repository follows `[include]` in the global git config, but not `includeIf`.
- **Upgrading an old repo:** `beals update` (rust) removes the untagged graphify hook groups and the mise tool lines it no longer renders; `beals apply ai-coding` brings them back tagged. `apply` refuses until the update is committed, so there is a commit in between (here: `4e0d9f6`, which briefly had no graphify hooks).
- **Process:** the work ran in the main checkout, not a worktree, while another session edited the same checkout (migrate-to-bealslib, template vars, semver); each commit staged only its own files. JSON merge and the `gix` swap went in one commit because their dependency changes overlap. The JSON design got one builder-check review; the split and diff changes got none. The Markdown-merge design was dropped after that review (templates share instructions as separate rule files instead).
- **User state was touched:** the install script put `superpowers` and `context7` at local scope for this repo, and two plugin updates followed (`ponytail` 5.4.0, `i-have-adhd` 0.5.0). `claude plugin list` still shows stale duplicate `claude-md-management` local entries from other projects; they were not cleaned.

## Docs and tooling to update

- [ ] **`2026-12-16-ai-coding-template-split-design.md` has a stale status line** ("step 3 so far ... crate 0.1.5, not committed"): it is committed, at 0.1.7. It also does not mention the `beals diff` change.
- [ ] **`2026-12-12-beals-cli-template-design.md` still says** only TOML and ignore files are shared, that two templates cannot add to one array, and lists `rust` as owning the graphify hooks and `CLAUDE.md`. Check it against today's templates.
- [ ] **`.claude/rules/rust.md` repeats the Toolchain and Tasks sections** that other repos hand-wrote into their `CLAUDE.md`. Trimmed here; not in alt-tab, PCPanel-rs or lghub-rs.

## Deferred work

- [ ] **Adopt `rust` + `ai-coding` in alt-tab, PCPanel-rs and lghub-rs** (`beals update`, commit, `beals apply ai-coding`, trim `CLAUDE.md`). Not started; those repos were not touched.
- [x] **A `path-guard` template:** done, see [2026-12-17-path-guard-template-design.md](../specs/2026-12-17-path-guard-template-design.md). Tests apply it to an empty project and run its guard there (`2024ada`, `c08acb3`). A project can now commit its own lock (`a2ad4bf`); the guard refused that before. Adopting it in this repo is the owner's decision; until then a test keeps `.githooks/` equal to the template.
- [ ] **Plugin choices:** `skillOverrides` and per-repo opt-outs are not templated. `ponytail` has 2 user options unset (`/plugin configure ponytail@ponytail`). The two updated plugins' changes and permission warnings (a hook that reads every prompt and may rewrite tool calls) were not reviewed.
- [ ] **Confirm `worktree.baseRef: head` takes effect here.** The tool description says it does; the stale `CLAUDE.md` note that said otherwise was removed, not explained.
