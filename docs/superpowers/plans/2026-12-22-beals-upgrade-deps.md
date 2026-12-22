# beals template upgrade-deps Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One command that moves the versions templates pin to the newest allowed ones, in every place, as one local commit.

**Architecture:** `deps.rs` is pure: it reads `[[upgrade]]` from a manifest, finds and replaces versions in text, and picks a version. `upgrade_deps.rs` does the run: a detached worktree (the one `semver::rehearse` uses), lookups, guard tests, the engine's update, the commit, and the fast-forward.

**Tech Stack:** Rust 2024, minijinja, semver (`VersionReq`), serde, toml, tempfile, usage-rs. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-22-beals-upgrade-deps-design.md`

## Global Constraints

- Command: `beals template upgrade-deps [dir]`, `dir` defaults to `.`; global `--dry-run` and `--review` work.
- Exit codes: 0 done or nothing to do, 1 a tool was left out (lookup or test failed), 2 the run stopped.
- Commit subject: `chore(templates): sccache 0.23.0, jq 1.9.0`, a tool's name being what follows its last `/` or `:`. Commit hooks run. Never push.
- Default rule `^{{ current }}`; default file for mise `mise.toml`.
- Tests use temp repos and no network. Cross-platform version list: `git show HEAD:versions/{{ tool }}`.
- While working run only `mise exec -- cargo nextest run -p beals <filter>`; lint, test and build once at the end.
- Only relative paths in committed files.

## Review Focus

- One tool's name ends another's (`sccache` and `my-sccache`): only the exact name matches (Task 1).
- The list is unsorted, or holds pre-releases or only older versions: never a pre-release, never down (Task 1).
- A CRLF file: found, and its line endings kept (Task 2).
- The lookup command is missing or prints no versions: that tool is left out, exit 1 (Task 2).
- The branch moves or a file is edited while guard tests run: nothing lands (Task 3).

---

### Task 1: Read the entries, find and pick versions

**Files:**
- Create: `crates/beals/src/deps.rs`, `crates/beals/tests/deps.rs`
- Modify: `crates/beals/src/lib.rs`, `crates/beals/src/template.rs` (`Template` gets `pub deps: Vec<Dep>`), `crates/beals/src/engine.rs` (`check_path` becomes `pub(crate)`)

**Interfaces (produces):**
- `pub struct Dep { pub tool: String, pub versions: Option<String>, pub places: Vec<Place>, pub allow: String, pub test: Vec<String> }`; `versions: None` means `mise ls-remote`.
- `pub struct Place { pub file: Target, pub find: String }`, `pub enum Target { Template(String), Repo(String) }`
- `pub fn parse_deps(template: &str, upgrade: Option<toml::Value>) -> Result<Vec<Dep>>`: blocks flattened to one `Dep` per tool, overrides applied.
- `pub fn render(text: &str, tool: &str, current: Option<&Version>, version: Option<&str>) -> Result<String>`: strict undefined, final newline kept.
- `pub fn locate(text: &str, find: &str, tool: &str) -> Result<(Range<usize>, Version)>`
- `pub struct Pick { pub to: Option<Version>, pub held: Option<Version> }`, `pub fn pick(list: &str, current: &Version, allow: &str) -> Result<Pick>` (`allow` already rendered).

- [ ] **Step 1: Write the failing tests:**
  - `a_mise_block_fills_in_the_defaults`: `tools = ["jq", "pipx:x"]` gives file `mise.toml`, finds `jq = "{{ version }}"` and `"pipx:x" = "{{ version }}"`, allow `^{{ current }}`, no tests.
  - `an_override_changes_only_its_tool`: `allow` and `also` on one tool; the other keeps the defaults.
  - `bad_entries_are_errors`, each naming the template: override for an unlisted tool, unknown key, unknown `from`, `custom` without `versions`, `file` or `find`, `versions` on a mise block, a tool listed twice, an `also` with both or neither of `file` and `repo_file`, a path leaving its folder.
  - `locate_finds_the_exact_name`: in `my-sccache = "1.0.0"\nsccache = "2.0.0"` it finds `2.0.0`.
  - `locate_wants_one_match`: errors for none, two, and a `find` without `{{ version }}`.
  - `locate_reads_a_find_of_two_lines`: the bacon `find` from the spec.
  - `pick_takes_the_newest_allowed`: `0.9.25` with `0.14.0`, `0.9.27`, `0.9.26`, `0.9.28-rc.1`, `stable` and `^0.9.25` gives `to = 0.9.27`, `held = 0.14.0`; only older ones give neither; no version at all is an error.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test deps`. Expected: does not compile.
- [ ] **Step 3: Implement.** Entries are serde structs with `deny_unknown_fields`. `locate` renders `find` with a marker as the version and splits on it. A match is the text before it, then the longest run of version characters that parses, then the text after it. If the text before starts with a letter, digit, `_` or `-`, the character in front of the match must not be one.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat(cli): templates can say which versions to upgrade`.

### Task 2: Make the upgrade in a worktree

**Files:**
- Create: `crates/beals/src/upgrade_deps.rs`, `crates/beals/tests/upgrade_deps.rs`
- Modify: `crates/beals/src/lib.rs`, `crates/beals/src/template.rs`, `crates/beals/src/semver.rs` (`run`, `output`, `utf8`, `NO_HOOKS`, `Worktree` become `pub(crate)`; the clean-tree check of `ensure_ready` becomes `pub(crate) fn ensure_clean(dir: &Path) -> Result<()>`)

**Interfaces:**
- Consumes: Task 1; `Engine::plan_update`, `Engine::plan_apply`, `execute`, `DISK`, `Text`.
- Produces: `template::from_dir(root: &Path) -> Result<Vec<Template>>` (skips `.DS_Store`, as `build.rs` does); `pub fn prepare(dir: &Path, beals: &str) -> Result<Prepared>`;
  `pub struct Prepared { pub upgraded: Vec<Upgraded>, pub held: Vec<Upgraded>, pub failed: Vec<(String, String)>, pub diff: String, pub subject: String, start: String, commit: Option<String> }`;
  `pub struct Upgraded { pub tool: String, pub from: Version, pub to: Version }`.

- [ ] **Step 1: Write the failing tests** on a temp repo with one template, a `custom` block and committed `versions/<tool>` files:
  - `upgrades_every_place_in_one_commit`: template file (with an `{% if %}` block) and a `repo_file`; one commit on top of `start` with the exact subject; the checkout unchanged.
  - `updates_the_projects_own_copy_and_lock`: the template is applied to the repo; the commit holds its file and the lock.
  - `a_held_back_version_is_reported`; `nothing_new_makes_no_commit`.
  - `places_that_disagree_stop_the_run`; `a_dirty_tree_is_refused`; `a_project_behind_its_templates_is_refused`; `a_conflict_stops_the_run`.
  - `a_failed_lookup_leaves_out_only_its_tool`: one command that fails, one that prints no version.
  - `a_failing_test_undoes_only_its_tool`: `git no-such-command` on one tool, `git --version` on the other.
  - `crlf_files_keep_their_line_endings`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test upgrade_deps`. Expected: does not compile.
- [ ] **Step 3: Implement** the spec's steps 1 to 8 in the worktree. `versions` commands run in `dir`, tests in the temporary project with `MISE_TRUSTED_CONFIG_PATHS` set to it; both through `sh -c`, or `cmd /C` on Windows. "Behind" means `plan_update` has writes, or would change a template's `files` in the lock. No lock: skip that check and step 7.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat(cli): prepare template upgrades in a throwaway worktree`.

### Task 3: The command

**Files:**
- Modify: `crates/beals/src/upgrade_deps.rs`, `crates/beals/src/main.rs`, `crates/beals/tests/upgrade_deps.rs`

**Interfaces:**
- Consumes: `prepare`, `Prepared`.
- Produces: `pub fn land(dir: &Path, prepared: &Prepared) -> Result<()>`; `Commands::Template(TemplateArgs)` with `TemplateCommands::UpgradeDeps(GetArgs)`.

- [ ] **Step 1: Write the failing tests:** `cli_commits_the_upgrade` (exit 0, HEAD's subject, clean tree), `cli_dry_run_changes_nothing` (HEAD and tree unchanged, stdout has the diff and `dry run, nothing changed`), `cli_exits_1_when_a_tool_is_left_out` (the other tool is still committed), `cli_exits_2_when_it_stops`, `land_refuses_a_moved_branch`, `land_refuses_a_dirty_tree`.
- [ ] **Step 2: Run** the Task 2 command. Expected: the new tests fail.
- [ ] **Step 3: Implement.** `land` checks for a clean tree and an unmoved HEAD, then `git merge --ff-only` without hooks (they ran at the commit). Print `tool: from -> to`, `held back` and `left out` lines; the diff leaves out the lock.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat(cli): beals template upgrade-deps`.

### Task 4: Use it for the real templates

**Files:**
- Modify: `templates/rust/template.toml` (the spec's block), `templates/ai-coding/template.toml` (mise: `uv`, `pipx:graphifyy`), `crates/beals/tests/deps.rs`, `CLAUDE.md`

- [ ] **Step 1: Write the failing test** `every_builtin_place_is_found`: the built-in templates list 8 tools, and for each one every place is found and all agree.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test deps`. Expected: fails, 0 tools.
- [ ] **Step 3: Add** both manifests' entries, and a line on the command in `CLAUDE.md`.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat(templates): list the versions beals can upgrade`.
- [ ] **Step 6: Check it for real** with `cargo run -p beals -- template upgrade-deps --dry-run`. Expected: a diff, `uv` held back, no change to the branch.
- [ ] **Step 7: Run** `mise run lint`, `mise run test` and `mise run build` once. Expected: all pass.
