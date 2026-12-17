# beals template variables, forms, template list and resolver: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Template variables become a JSON-Schema-like manifest with computed defaults; `apply` gets a form and a template table; `update` gets a conflict resolver.

**Architecture:** `vars.rs` owns the schema, defaults and validation. The three mergers return structured conflicts and accept decisions; `Engine::plan_update_with` re-plans with them. `tui/` holds two terminal-free state machines (`Form`, `Resolver`) plus one thin terminal runner. Non-interactive behaviour stays byte-identical to today.

**Tech Stack:** Rust (edition 2024, pinned toolchain), minijinja (expressions), `jsonschema` (validation), `ratatui` + its `crossterm` (TUI), usage-rs (`after_help`).

**Spec:** `docs/superpowers/specs/2026-12-16-beals-template-vars-tui-design.md`

## Global Constraints

- Prerequisite: the uncommitted `ai-coding` split (`docs/superpowers/specs/2026-12-16-ai-coding-template-split-design.md`) is committed before Task 1. Work in a worktree made after that commit.
- Run tests one crate at a time: `mise exec -- cargo nextest run -p beals <filter>`. One cargo command at a time. `mise run lint`, `test` and `build` once, in Task 9.
- Commit locally after each task. Never push. Commit messages: `feat(beals): ...`.
- Only relative paths in committed files; no names, usernames or local paths (path guard in `.githooks/`).
- Each crate keeps `[lints] workspace = true`; clippy pedantic is on, so new public fallible fns need `# Errors` docs.
- Dependencies used only by `beals` are declared in `crates/beals/Cargo.toml` with a version looked up at the time (`cargo search` or the crate docs); turn off default features where the crate allows.
- Non-interactive runs (no terminal on stdin or stdout, or `--no-tui`) behave exactly as before. Existing tests in `crates/beals/tests/` keep passing, edited only for the signature changes named below.
- Cancelling a form or resolver exits through the normal error path (`error: cancelled`, exit 2) and writes nothing.
- After code changes run `graphify update .`.

## Review Focus

1. Integer variable typed as `""`, `"abc"`, `"-"` or `"99999999999999999999"`: shows an error, never panics, never stores a value. (Task 1, Task 7)
2. Key release and repeat events (Windows sends releases without the keyboard protocol) must not move the cursor twice or type a character twice. (Task 7)
3. Two templates conflicting on the same file and key: decisions apply to the right template; a decision whose conflict no longer exists is ignored. (Task 6)
4. A CRLF file with a text conflict resolved to `Template` keeps its CRLF endings. (Task 6)
5. A manifest `pattern` that is not a valid regex, and `--set` of an unknown name on `update`: each a clear error naming the variable. (Task 1, Task 3)

---

### Task 1: Variable schema (`vars.rs`) and manifest parsing

**Files:**
- Create: `crates/beals/src/vars.rs`, `crates/beals/tests/vars.rs`
- Modify: `crates/beals/src/lib.rs` (add `pub mod vars;`), `crates/beals/src/template.rs`, `crates/beals/Cargo.toml` (add `jsonschema`; add feature `preserve_order` to `toml` so variables keep manifest order), `crates/beals/tests/template.rs`, `crates/beals/tests/common/mod.rs`

**Interfaces:**
- Produces:
  - `pub enum VarType { Boolean, Integer, String }`
  - `pub enum Default { Value(toml::Value), Expr(String), None }`
  - `pub struct Var { pub name: String, pub kind: VarType, pub description: String, pub default: Default, pub when: Option<String>, pub choices: Option<Vec<toml::Value>>, pub constraints: Vec<String> }` (`constraints` = human text lines for the form, e.g. `pattern: ^.+$`, `minimum: 1`)
  - `pub fn parse_vars(template: &str, vars: toml::Table) -> anyhow::Result<Vec<Var>>`, in manifest order; accepts a bare value (shorthand) or a table
  - `impl Var { pub fn check(&self, value: &toml::Value) -> Result<(), String>; pub fn parse(&self, raw: &str) -> Result<toml::Value, String> }`
  - `Template` loses `defaults` and gains `pub vars: Vec<Var>` and `pub description: String` (empty if the manifest has none)
  - `parse_set(vars: &[Var], pairs: &[String]) -> Result<toml::Table>` (same module, new first parameter type), typed and validated by the schema

- [x] **Step 1: Write failing tests** in `tests/vars.rs` (use `Template::new` with manifest text):
  - `bare_value_is_shorthand`: `[vars]\ngui = false` gives one var, `kind == Boolean`, `default == Default::Value(false.into())`, empty description.
  - `table_form_reads_every_key`: the `edition` example from the spec (`type = "string"`, `enum = ["2021","2024"]`, `default = "2024"`, `description`) gives `choices == Some(["2021","2024"])`.
  - `check_applies_json_schema`: a string var with `pattern = "^[a-z]+$"` and `minLength = 2`: `check("ab")` ok, `check("A")` and `check("a")` Err; an integer with `minimum = 1`: `check(0)` Err.
  - `parse_is_typed`: integer var: `parse("12")` is `Integer(12)`; `parse("")`, `parse("abc")`, `parse("-")`, `parse("99999999999999999999")` are all Err; boolean: `parse("true")` ok, `parse("yes")` Err; enum string: `parse("2023")` Err.
  - `manifest_errors`: each is `Template::new(...).is_err()` and the message names the variable: unknown `type`; `default` and `default_expr` together; `default` failing its own schema (`enum` without it); `pattern = "("`; a template named `list`.
  - `parse_set_validates`: `parse_set(&vars, ["edition=2023"])` Err naming `edition`; unknown name Err listing known names; `gui=true` ok.
- [x] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test vars`. Expected: compile errors / FAIL.
- [x] **Step 3: Implement** `vars.rs` and the `Template` change. Build each var's JSON Schema from the table minus `default_expr` and `when` (convert TOML to `serde_json::Value`), compile it with `jsonschema` at parse time so a bad `pattern` fails the manifest; `check` converts the value and reports the first error's message. A bare value infers `type` from the value. `Template::new` calls `parse_vars`, reads the optional top-level `description`, and rejects the name `list`. `json_config` and the rest are untouched.
- [x] **Step 4: Fix compile fallout in the library, not behaviour:** `engine.rs` uses `t.defaults` in `plan_apply`, `stored_vars` and `computed`; keep today's behaviour for now by building the defaults table from `Default::Value` entries (a temporary `fn value_defaults(&Template) -> toml::Table` in `engine.rs`, deleted in Task 2). Update `tests/common/mod.rs` and `tests/template.rs` where they read `defaults` or call `parse_set`.
- [x] **Step 5: Run** `mise exec -- cargo nextest run -p beals`. Expected: all pass.
- [x] **Step 6: Commit** `feat(beals): template variables as a JSON-Schema manifest`

### Task 2: Computed defaults, `when`, and the rust template

**Files:**
- Modify: `crates/beals/src/vars.rs`, `crates/beals/src/engine.rs`, `templates/rust/template.toml`, `templates/rust/files/LICENSE.jinja`, `templates/rust/files/Cargo.toml.jinja`, `templates/ai-coding/template.toml`, `crates/beals/tests/rust_template.rs`, `crates/beals/tests/engine.rs`
- Test: `crates/beals/tests/vars.rs`

**Interfaces:**
- Consumes: Task 1.
- Produces:
  - `pub fn defaults(vars: &[Var], dir: &Path) -> anyhow::Result<toml::Table>`: the value of every var that has a `default` or `default_expr`; none for `Default::None`
  - `pub fn is_visible(var: &Var, values: &toml::Table, dir: &Path) -> anyhow::Result<bool>` (`when` expression over `values`; true if no `when`)
  - `pub struct Problem { pub name: String, pub message: String }` and `pub fn problems(vars: &[Var], values: &toml::Table, dir: &Path) -> anyhow::Result<Vec<Problem>>`: for each visible var, missing (`"is required"`) or failing `check`
  - Expression functions available in `default_expr` and `when`: `current_year()`, `git_user_name()` (via `crate::git::user_name`, empty if unset), `exists(name)` (relative to `dir`, case-insensitive, trailing `*` wildcard)

- [ ] **Step 1: Write failing tests** in `tests/vars.rs`:
  - `default_expr_current_year`: `default_expr = "current_year()"` equals `jiff::Zoned::now().year()` as an integer.
  - `default_expr_exists`: in a temp dir, `exists('Cargo.toml')` false then true after creating it; `exists('LICENSE*')` true for `license.md`.
  - `default_expr_result_must_fit_schema`: an expression returning `"x"` for an `enum = ["a"]` var is an Err naming the variable.
  - `when_hides_and_skips_validation`: `holder` with `minLength = 1`, `when = "license"`: with `license = false` and `holder = ""`, `problems` is empty; with `license = true` it has one entry for `holder`.
  - `required_var_without_default_is_a_problem`: `problems` has `{name, message: "is required"}`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test vars`. Expected: FAIL.
- [ ] **Step 3: Implement** the three functions with one `minijinja::Environment` per call (`add_function` closures capturing `dir`; `compile_expression` then `eval`); convert the result to `toml::Value` (bool, i64, string; anything else is an error).
- [ ] **Step 4: Rewrite the rust manifest** (`templates/rust/template.toml`) as in the spec: top-level `description`, vars `gui`, `license` (default_expr `not exists('Cargo.toml') and not exists('LICENSE*')`), `holder` (`git_user_name()`, `minLength = 1`, `when = "license"`), `edition` (string, enum 2021/2024, default `"2024"`); no `year`. `LICENSE.jinja` line 4 becomes `Copyright (c) {{ holder }}`; `Cargo.toml.jinja` renders `edition = "{{ edition }}"`. Give `templates/ai-coding/template.toml` a `description`.
- [ ] **Step 5: Engine.** Delete `computed()`, `value_defaults` and the `holder` bail in `plan_apply`. `plan_apply` builds values = `defaults` then `parse_set`, then fails with one error listing every `Problem` as `name: message` lines plus a hint `pass --set NAME=VALUE`. `stored_vars` becomes: stored values for names still declared, then `defaults` for declared names the lock lacks; `plan_update` and `diff` fail with the same problems error if any remain. Update `tests/rust_template.rs` and `tests/engine.rs` for `year`/`edition`; add `engine.rs` tests `old_lock_with_year_updates_cleanly` (a lock holding `year = 2026` and no `edition` updates without error and records `edition = "2024"`) and `apply_without_holder_in_new_project_lists_problem` (git has no user: error mentions `holder` and `--set`).
- [ ] **Step 6: Run** `mise exec -- cargo nextest run -p beals`. Expected: all pass.
- [ ] **Step 7: Commit** `feat(beals): computed defaults and when; rust template edition`

### Task 3: Resolving values API, `update --set`, `--no-tui`

**Files:**
- Modify: `crates/beals/src/engine.rs`, `crates/beals/src/main.rs`, `crates/beals/tests/engine.rs`, `crates/beals/tests/cli.rs`

**Interfaces:**
- Consumes: Task 2.
- Produces on `Engine`:
  - `pub fn proposed_vars(&self, dir: &Path, template: &str, set: &[String]) -> Result<toml::Table>`: defaults overlaid by `set`, no validation (what the form pre-fills)
  - `pub fn plan_apply_vars(&self, dir: &Path, template: &str, vars: toml::Table) -> Result<Plan>`: validates strictly, plans; `plan_apply(dir, template, set)` becomes `proposed_vars` + `plan_apply_vars`
  - `pub fn plan_update_with(&self, dir: &Path, only: Option<&str>, set: &toml::Table, decisions: &AllDecisions) -> Result<Plan>` (`AllDecisions` arrives in Task 6; until then take `&()`-free version without that parameter and add it in Task 6); `plan_update(dir, only)` calls it with empty arguments
  - `pub struct NeedsVars { pub template: String, pub vars: toml::Table, pub problems: Vec<Problem> }` implementing `std::error::Error`; `plan_update_with` returns it (inside `anyhow::Error`) when stored plus default plus `set` values leave a problem
  - `pub fn parse_update_set(&self, only: Option<&str>, dir: &Path, pairs: &[String]) -> Result<toml::Table>`: each pair typed by the first selected applied template declaring the name; an error naming the variable if none does
- CLI: `ApplyArgs` and `ProjectArgs` gain `#[usage(long)] no_tui: bool`; `ProjectArgs` gains `set: Vec<String>`. No TUI yet: the flag is accepted and does nothing.

- [ ] **Step 1: Write failing tests** in `tests/engine.rs`: `update_set_overrides_stored` (stored `gui=false`, `--set gui=true` renders the gui lines); `update_set_unknown_name_errors` (message names the variable); `update_new_var_without_default_returns_needs_vars` (`err.downcast_ref::<NeedsVars>()` is Some with the template and variable names); `update_new_var_is_fixed_by_set`. In `tests/cli.rs`: `update_accepts_set_and_no_tui` runs `beals update --set gui=true --no-tui` after an apply.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test engine --test cli`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces; `main.rs` passes `--set` to `update`.
- [ ] **Step 4: Run** `mise exec -- cargo nextest run -p beals`. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals): update --set, --no-tui, vars resolution API`

### Task 4: Template table in help, `apply` and `apply list`

**Files:**
- Create: `crates/beals/src/list.rs`, `crates/beals/tests/list.rs`
- Modify: `crates/beals/src/lib.rs`, `crates/beals/src/main.rs`, `crates/beals/tests/cli.rs`

**Interfaces:**
- Produces: `pub fn table(templates: &[Template]) -> String`: header `TEMPLATE   DESCRIPTION` style, columns padded to the longest name plus two spaces, sorted by name, one trailing newline, no width wrapping.
- CLI: `ApplyArgs.template` becomes `Option<String>`; `None` or `"list"` prints the table and exits 0. `apply --help` shows the table after the options (`after_help`; `usage-derive` takes a `&'static str` expression, so build it once from `builtin()` into a leaked string or a `LazyLock`; if the derive cannot take it, use the smallest workaround and say so in the commit message).

- [ ] **Step 1: Write failing tests.** `tests/list.rs`: `table_pads_and_sorts` with two templates built via `Template::new` (`b` described "second", `aa` described "first") equals `"TEMPLATE  DESCRIPTION\naa        first\nb         second\n"` (name column width = longest name `TEMPLATE` (8) + 2). `tests/cli.rs`: `apply_list_apply_and_help_print_the_same_table` runs `beals apply list`, `beals apply`, `beals apply --help`; the first two are equal and exit 0, and the help output contains that exact table text and a line starting `rust ` with the rust manifest's description.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test list --test cli`. Expected: FAIL.
- [ ] **Step 3: Implement** `list::table` and the CLI change.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals): template table in apply help, apply and apply list`

### Task 5: Structured text conflicts and decisions

**Files:**
- Modify: `crates/beals/src/merge/mod.rs`, `crates/beals/src/merge/text.rs`, `crates/beals/tests/merge_text.rs`

**Interfaces:**
- Produces in `merge/mod.rs`:
  - `pub enum Choice { Yours, Template, Both, Leave }`
  - `pub type Decisions = std::collections::BTreeMap<String, Choice>` (conflict id to choice)
  - `pub struct Conflict { pub id: String, pub path: String, pub what: What }` and `pub enum What { Hunk { base: String, yours: String, template: String }, Key { key: String, base: Option<String>, yours: String, template: String } }`
  - `Merged` gains `pub conflicts: Vec<Conflict>`
  - `merge_text(path, base, current, new, decisions: &Decisions) -> Result<Merged>`; ids are `"{path}#{n}"` with `n` the 0-based hunk index. `merge_lines`, `merge_toml` and `merge_json` keep their signatures until Task 6 (they return `conflicts: Vec::new()` for now).

- [ ] **Step 1: Write failing tests** in `tests/merge_text.rs`: `no_decisions_is_todays_output` (an input with two separate conflicting hunks: `content` equals the exact text the current code produces, captured from a run before the change, including both `<<<<<<< yours` blocks, and one `Conflict` note `2 conflict(s)`); `conflicts_are_structured` (ids `f#0`, `f#1`; `What::Hunk` with the right `yours`, `template`, and `base` lines); `each_choice` (for one hunk: `Yours` gives the project's lines, `Template` the template's, `Both` yours then template's, `Leave` the markers; with every hunk decided as `Yours/Template/Both` there is no `Conflict` note; with `Leave` the note remains with the count of undecided and left hunks); `unknown_decision_ids_are_ignored`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test merge_text`. Expected: FAIL.
- [ ] **Step 3: Implement.** Run `gix_merge`'s text driver with a conflict style that includes the base section (`ZealousDiff3`), parse its output into chunks (clean text, or a conflict with base, yours, template), then render the chunks yourself: `Leave` and undecided print `<<<<<<< yours\n..=======\n..>>>>>>> template\n` exactly as today (no base section). If the `no_decisions_is_todays_output` test cannot pass with that style, merge with today's options for the content and use the diff3 run only to fill `base`; the test is the contract. Update existing call sites in tests and `engine.rs` (pass `&Decisions::new()` until Task 6).
- [ ] **Step 4: Run** `mise exec -- cargo nextest run -p beals`. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals): structured text conflicts with decisions`

### Task 6: TOML and JSON decisions, engine re-planning, exit codes

**Files:**
- Modify: `crates/beals/src/merge/toml.rs`, `crates/beals/src/merge/json.rs`, `crates/beals/src/engine.rs`, `crates/beals/src/main.rs`, `crates/beals/tests/merge_toml.rs`, `crates/beals/tests/merge_json.rs`, `crates/beals/tests/engine.rs`

**Interfaces:**
- Consumes: Task 5 types.
- Produces: `merge_toml(path, base, current, new, decisions: &Decisions)` and `merge_json(path, tag, base, current, new, decisions: &Decisions)`; key conflicts get id `"{path}#{key}"` (the dotted key the notes already print, e.g. `a.b` or `h[tag].x`) and `What::Key` with values as their displayed text. `Template` writes the template's value (sets `changed`); `Yours`, `Both` and `Leave` keep the project's value; any decision removes the `Conflict` note except `Leave`. In `engine.rs`: `pub type AllDecisions = BTreeMap<String, Decisions>` (template name to decisions); `Plan` gains `pub conflicts: Vec<TemplateConflict>` with `pub struct TemplateConflict { pub template: String, pub conflict: Conflict }`; `plan_update_with` takes `decisions: &AllDecisions`.

- [ ] **Step 1: Write failing tests.** `merge_toml.rs`: `conflict_is_reported_with_id_and_values` (`a.b` kept `2`, template `3`, base `1`) and `template_choice_replaces_value` (content has `b = 3`, no Conflict note); `merge_json.rs` the same two for a nested key and for a key inside a tagged array item (id contains `[tag]`). `engine.rs`: `decisions_apply_per_template` (two templates `a` and `b` both conflict on the same `x.toml` key; deciding `a` `Template` and `b` `Yours` gives each its result); `stale_decisions_are_ignored`; `crlf_file_keeps_endings_when_hunk_takes_template` (a CRLF owned file with a text conflict decided `Template` is written with every line CRLF); `plan_conflicts_list_all_undecided` (first pass with empty decisions lists every conflict).
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test merge_toml --test merge_json --test engine`. Expected: FAIL.
- [ ] **Step 3: Implement.** In each `Merge` struct add `decisions: &Decisions` and `conflicts`; at the two existing `NoteKind::Conflict` sites in each file, build the `Conflict`, look up the decision, apply or note. `engine.rs` passes `decisions.get(&t.name)` (empty map if none) to every `merge_*` call and wraps each returned conflict with the template name. `main.rs`: exit code 1 only if a `Conflict` note exists (so decided conflicts exit 0), as today's check already does.
- [ ] **Step 4: Run** `mise exec -- cargo nextest run -p beals`. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals): decisions for toml, json and engine conflicts`

### Task 7: Terminal runner and the apply form

**Files:**
- Create: `crates/beals/src/tui/mod.rs`, `crates/beals/src/tui/terminal.rs`, `crates/beals/src/tui/form.rs`, `crates/beals/tests/form.rs`
- Modify: `crates/beals/src/lib.rs`, `crates/beals/src/main.rs`, `crates/beals/Cargo.toml` (add `ratatui`)

**Interfaces:**
- Produces:
  - `tui::terminal::is_interactive() -> bool` (stdin and stdout are terminals)
  - `tui::terminal::run<S, O>(state: &mut S, key: impl FnMut(&mut S, KeyEvent) -> Option<O>, draw: impl Fn(&S, &mut Frame)) -> Result<O>`: enters the alternate screen and raw mode, pushes the kitty keyboard enhancement (disambiguate escape codes) only if the terminal reports support, ignores `KeyEventKind::Release` and `Repeat`, and restores everything on every exit path including panic (guard with `Drop` plus a panic hook)
  - `pub struct Form` with `Form::new(template: &str, vars: &[Var], values: toml::Table, dir: &Path) -> Result<Form>`, `Form::key(&mut self, KeyEvent) -> Option<FormOutcome>`, `Form::render(&self, &mut Frame)`; `pub enum FormOutcome { Done(toml::Table), Cancelled }`
- Behaviour (spec, "Apply form"): variables left, details right; boolean toggles with Space; enum string is a picker (Up/Down, Enter selects); other strings and integers are single-line text; validation on every change with the message under the editor; Tab/Shift-Tab/Up/Down move (Up/Down move between variables except inside a picker); Ctrl-R resets to the default; Enter confirms only when `vars::problems` is empty, otherwise moves to the first invalid variable; Esc and Ctrl-C give `Cancelled`; variables whose `when` is false are hidden and not in `Done`'s table's problems (they keep their default).
- CLI: `apply TEMPLATE` runs the form when `is_interactive() && !no_tui`, pre-filled from `Engine::proposed_vars`, then `plan_apply_vars`; `Cancelled` becomes `bail!("cancelled")`. `update` runs the form for a `NeedsVars` error (same pre-fill), then retries `plan_update_with` with the answers as `set`.

- [ ] **Step 1: Write failing tests** in `tests/form.rs` (build `Var`s via `Template::new` of an inline manifest; send `KeyEvent::new(...)`; check state through `Form::render` into `ratatui::backend::TestBackend` text where needed): `text_edit_validates_live` (type into an integer var: `"abc"` shows its error text in the rendered buffer; `Enter` does not finish); `integer_edge_inputs_never_store` (`""`, `"-"`, `"99999999999999999999"` leave `Enter` rejected); `bool_toggle_and_enter_done` (Space then Enter on valid form returns `Done` with the toggled value); `enum_picker_selects`; `when_hides_holder` (`license` false: `holder` not rendered, `Done` still returns); `ctrl_r_resets_to_default`; `esc_cancels`; `release_and_repeat_events_are_ignored` (a `Release` or `Repeat` `KeyEvent` for `Down`/`Char` changes nothing); `enter_on_invalid_jumps_to_first_invalid`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test form`. Expected: FAIL.
- [ ] **Step 3: Implement** `form.rs` (state machine, no terminal I/O), `terminal.rs`, and the CLI wiring. Look up the current `ratatui` and `crossterm` (re-exported as `ratatui::crossterm`) APIs for keyboard enhancement flags and `supports_keyboard_enhancement` before writing `terminal.rs`.
- [ ] **Step 4: Run** `mise exec -- cargo nextest run -p beals`. Expected: pass.
- [ ] **Step 5: Manual check (user, real terminal)** — agents ask first: in a scratch folder run `beals apply rust`; confirm the form shows, Esc leaves the terminal normal, and no files were written; run again and confirm with Enter. Repeat inside Windows Terminal.
- [ ] **Step 6: Commit** `feat(beals): apply form`

### Task 8: The update resolver

**Files:**
- Create: `crates/beals/src/tui/resolve.rs`, `crates/beals/tests/resolve.rs`
- Modify: `crates/beals/src/tui/mod.rs`, `crates/beals/src/main.rs`

**Interfaces:**
- Consumes: Tasks 6 and 7 (`Plan.conflicts`, `AllDecisions`, `terminal::run`).
- Produces: `pub struct Resolver` with `Resolver::new(conflicts: Vec<TemplateConflict>, notes: Vec<Note>) -> Resolver`, `key(&mut self, KeyEvent) -> Option<ResolveOutcome>`, `render(&self, &mut Frame)`; `pub enum ResolveOutcome { Done(AllDecisions), Cancelled }`.
- Behaviour (spec, "Update resolver"): left list of conflicts grouped by file with a mark for decided ones; right pane yours and template side by side, base below, toggled with `b`; keys `y` Yours, `t` Template, `o` Both (only offered for hunks; ignored for keys), `l` Leave (hunks only), `n`/`p`/arrows move, Enter finishes (undecided: `Yours` for keys, `Leave` for hunks), Esc and Ctrl-C cancel; a summary line shows the count of other notes.
- CLI: `update` plans with empty decisions; if `plan.conflicts` is non-empty and `is_interactive() && !no_tui`, runs the resolver, then `plan_update_with` again with the decisions, then `carry_out` as today. Exit 1 only if the final plan still has a `Conflict` note.

- [ ] **Step 1: Write failing tests** in `tests/resolve.rs`: `decisions_use_ids_and_template_names` (two conflicts; `t` then `n` then `y` then Enter gives the expected `AllDecisions`); `undecided_defaults` (Enter with nothing chosen: key conflict `Yours`, hunk `Leave`); `both_only_for_hunks` (`o` on a key conflict records nothing); `base_toggle_shows_base_text` (render into `TestBackend`, base lines absent, press `b`, present); `esc_cancels`; `release_events_ignored`. In `tests/engine.rs`: `replan_with_resolver_decisions_exits_clean` (plan, decide every conflict `Template`, re-plan: no `Conflict` notes, writes hold the template text).
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals --test resolve --test engine`. Expected: FAIL.
- [ ] **Step 3: Implement** `resolve.rs` and the CLI wiring.
- [ ] **Step 4: Run** `mise exec -- cargo nextest run -p beals`. Expected: pass.
- [ ] **Step 5: Manual check (user, real terminal)** — in a scratch git repo with an applied template and a conflicting local edit, run `beals update`; check each key, Esc writes nothing, finishing writes the chosen text, exit codes 0 and 1 as the spec says.
- [ ] **Step 6: Commit** `feat(beals): update resolver`

### Task 9: Docs and the final check

**Files:**
- Modify: `docs/superpowers/specs/2026-12-12-beals-cli-template-design.md`, `docs/superpowers/specs/2026-12-16-beals-template-vars-tui-design.md`, `CLAUDE.md` (only if a convention changed)

- [ ] **Step 1:** In the 2026-12-12 spec, replace the non-goal line `A TUI. diff prints plain text.` with `A TUI for diff. (apply and update have one: see 2026-12-16-beals-template-vars-tui-design.md.)`, and update its Commands table and the `year` mention in Templating to the new variables. Set the new spec's status line to `implemented`.
- [ ] **Step 2:** Run once each, one at a time: `mise run fmt`, `mise run lint`, `mise run test`, then the path guard `mise run check-paths`. Expected: all clean. Fix anything they report.
- [ ] **Step 3:** `graphify update .`.
- [ ] **Step 4: Commit** `docs: template vars, forms and resolver`
