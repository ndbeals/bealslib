# beals-config Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `crates/beals-config` and `crates/beals-config-derive`: one copy of the comment-preserving TOML settings code from PCPanel-rs and lghub-rs, extended to cover everything alt-tab's settings do, the beals CLI's merge rules, JSON Schema output and a safe-save loop.

**Architecture:** Port lghub-rs's `lghub-config` (the generic copy) with its `file_struct!` macros (A), make its app-specific parts general, then layer on: PCPanel-rs's six options, labels and small value rules, lenient read and save, the value-level merge with the CLI's rules, the derive (B), and two opt-in features (`json-schema`, `files`). The shape is the single source of truth for reading, patching, merging and the schema.

**Tech Stack:** Rust (toolchain from `rust-toolchain.toml`), toml_edit 0.25.21, strsim 0.11; derive: syn 3, quote 1, proc-macro2 1, darling 0.24 (picked after a second Sonnet comparison, [research/beals-config/derive-libraries.md](../../research/beals-config/derive-libraries.md): syn 3 is current, and darling and schemars_derive are on it); optional: schemars 1.2 (`json-schema`), beals-files (`files`), regex 1.13 (`regex`, Rust dialect) and regress 0.12 (`regress`, ECMA-262, the dialect of JSON Schema's `pattern`), see [research/beals-config/regex.md](../../research/beals-config/regex.md); the derive checks patterns at expansion with regex-syntax and regress behind the same two features; dev: proptest 1.12 (`default-features = false, features = ["std"]`), tempfile. Tests run with nextest.

**Spec:** `docs/superpowers/specs/2026-12-15-beals-config-design.md`

**Before starting (gate, not a task):** work in a worktree. Another session may be building candidate #4; edit the root `Cargo.toml`, `Cargo.lock`, `mise.toml` and `CLAUDE.md` only where a task says so, and merge when nobody else is changing them. Sources, all read-only: **L/** = `../lghub-rs/crates/lghub-config/`, **P/** = `../PCPanel-rs/crates/pcpanel-config/`, **AT/** = `../alt-tab/crates/alt-tab-core/src/`, **CLI/** = `crates/beals/src/merge/` (another session may be changing it; read only).

## Global Constraints

- Builds and passes tests on Windows, Linux and macOS (the repo's CI). Pure Rust, no OS-specific code.
- Always-on dependencies: toml_edit, strsim, beals-config-derive. Features `json-schema` (schemars), `files` (beals-files), `regex` (regex) and `regress` (regress) are **off by default**. Each builds alone: `cargo check -p beals-config --no-default-features [--features X] --all-targets`.
- MIT, workspace lints (`[lints] workspace = true`), no `unsafe`. Shared dependency versions go in the root `[workspace.dependencies]`.
- No app names or app types in either crate. No values from a file in any diagnostic message (they may be secrets).
- Strict mode is the default everywhere; lenient is opt-in.
- A patched text is always read back before it is returned. Comments, key order, blank lines, unknown keys, BOM and line endings (CRLF stays CRLF) survive.
- Given the same old file and change, output text equals what lghub-rs and PCPanel-rs produce today (their `tests/patching.rs` expectations).
- Plan calls not in the spec: text can carry a check function, a regex pattern, or both; each pattern picks its dialect (`pattern` uses the `regex` crate, `ecma_pattern` uses regress), each needs its feature, and without it the derive gives a compile error naming the feature (Cargo cannot let a macro turn a feature on); a Rust-dialect pattern goes into JSON Schema verbatim even though JSON Schema expects ECMA-262 (fine for simple patterns; `ecma_pattern` when it matters); the lenient save returns the untouched paths in its result instead of calling a hook; `files` retries 3 times; the derive's attribute namespace is `#[file(..)]`; the derive parses attributes with darling (the spec named only syn, quote and proc-macro2).

## Review Focus

1. A CRLF file with a multi-line string (toml_edit #1213), patched: every line ending in the output is CRLF (Task 4).
2. Lenient save of `[[shortcut]]` with a raw entry between two good ones, where the GUI deletes the first good one and edits the second: the raw entry is byte for byte unchanged and still sits between its neighbours (Task 6).
3. A secret key found in a file: the diagnostic names where it belongs and never contains its value (Task 2).
4. Lenient read whose hook returns `Fail` for a `telemetry` path: the read fails, even though the same problem elsewhere falls back to its default (Task 5).
5. `files` save after the file was deleted on disk since loading: the file is recreated with the draft's value, not an error (Task 10).

## File structure

```
crates/beals-config/
  Cargo.toml                 features: json-schema = ["dep:schemars", "beals-config-derive/json-schema"], files = ["dep:beals-files"], regex = ["dep:regex", "beals-config-derive/regex"], regress = ["dep:regress", "beals-config-derive/regress"]
  README.md
  src/lib.rs                 modules, re-exports, pub use beals_config_derive::FileType
  src/value.rs  node.rs  diagnostic.rs  check.rs           (L/, copied)
  src/shape.rs                Shape, TableShape, Field, Presence, KeyRule, MapOptions, StrRule, Labels  (L/shape.rs, generalised)
  src/file_type.rs            FileType, FileFields, ReadCx, TableReader, FieldKind, Values, file_struct!, file_enum!  (L/)
  src/kinds.rs                Secret, Sides, value helpers added by Tasks 2 and 4
  src/patch/{mod,trivia,layout,list}.rs                     (L/patch/, plus P/ options)
  src/file.rs                 ConfigFile, Parsed, PatchError, Mode, Entry, Raw   (L/files/mod.rs)
  src/merge.rs                merge, rebase, MergeRules, MergeNote               (L/merge.rs)
  src/labels.rs               check_field, changed_paths
  src/schema.rs               schema_for, impl_json_schema!      (feature json-schema)
  src/files.rs                load, save                         (feature files)
  tests/patching.rs roundtrip.rs toml_edit_behaviour.rs pcpanel.rs alt_tab.rs cli_rules.rs derive.rs
  tests/fixtures/*.toml       incl. the expected outputs copied from L/ and P/ tests
crates/beals-config-derive/
  Cargo.toml                 proc-macro = true; feature json-schema
  src/lib.rs  src/attrs.rs  src/structs.rs  src/enums.rs
```

### Task 0: Spike (throwaway, about 2 hours)

- [ ] **Step 1:** In a scratch test (not committed), with L/'s `patch` and toml_edit 0.25.21, check: (a) editing a dotted `rule.cel = "…"` inside a `[[shortcut]]` block; (b) the comment above the first `[[block]]` stays with the block, not the file header; (c) `element = []` versus a missing key, read and written; (d) a BOM file round-trips; (e) CRLF input with a multi-line string.
- [ ] **Step 2:** Write the results, one line each, in `docs/superpowers/plans/2026-12-15-beals-config-followups.md` under "Spike results". Commit that file only: `docs(beals-config): spike results`.

### Task 1: Port the core with A (about 2.5 days)

**Files:** Create the `beals-config` files above except `kinds.rs`, `labels.rs`, `schema.rs`, `files.rs`; `tests/patching.rs`, `roundtrip.rs`, `toml_edit_behaviour.rs`. Modify root `Cargo.toml` (`toml_edit = "0.25.21"`, `strsim = "0.11"`, `schemars = "1.2"`, `proptest` as in Tech Stack).

**Interfaces (produces; names as in L/ unless listed):**
- `pub fn patch(text: &str, old: &Value, new: &Value, shape: &Shape) -> Result<String, PatchError>` (was `pub(crate)`).
- `Shape::Map { keys: KeyRule, value: Box<Shape>, options: MapOptions }`; `pub struct KeyRule { pub value_for: fn(key: &str, value: &Shape) -> Option<Shape>, pub rule: &'static str }` with `KeyRule::ANY` (any non-empty key, `value` unchanged) and `KeyRule::ID` (L/'s `is_valid_id` and `ID_RULE`). Replaces `KeyKind`.
- `Shape::Str(StrRule)`; `pub struct StrRule { pub min_len: usize, pub check: Option<StrCheck>, pub pattern: Option<Pattern> }`; `pub struct StrCheck { pub valid: fn(&str) -> bool, pub rule: &'static str }`, with `StrCheck::ID` and `StrCheck::HEX_COLOR` (`#RRGGBB`). Replaces `StrKind`. `Pattern` is added in Task 4.
- `pub struct MapOptions { pub missing_is_default: bool, pub order: Option<fn(&str) -> Option<u64>>, pub exactly_one: bool }` (`Default`: all off). Task 2 gives them behaviour; Task 1 only adds the fields.
- `ReadCx::new() -> ReadCx` (no app context). `pub trait ConfigFile: FileType + Clone + PartialEq` with `const VERSION: Option<i64> = None` (when `Some`, the `version` rules of L/files/mod.rs apply), `read`, `patch`, `check`, `values_to_patch`, `as_loaded`, and P/'s `clean_diagnostics(diagnostics: Vec<Diagnostic>, broken_toml: bool) -> Vec<Diagnostic>`.
- `pub fn rebase<T: FileType>(base: &T, draft: &T, current: &T) -> Option<T>` (L/ behaviour; `PlainFile` goes).
- `Docs::of::<T: JsonSchema>()` and A's docs are behind `json-schema`; without it A gives empty docs.

- [ ] **Step 1: Port the tests.** Copy L/tests/{patching,roundtrip,toml_edit_behaviour}.rs and L/'s unit tests (`patch/trivia.rs`, `merge.rs`, `file_type.rs`, `files/tests.rs`). Replace lghub types with small test types in `tests/common/mod.rs` declared with `file_struct!`/`file_enum!`, keeping the TOML inputs and expected outputs exactly. Copy L/tests/fixtures/profile.toml.
- [ ] **Step 2: Run** `cargo nextest run -p beals-config --features json-schema`. Expected: compile errors.
- [ ] **Step 3: Port the code** from L/ (`types/`, `files/profile.rs`, `files/settings.rs` stay behind). Replace `KeyKind`, `StrKind`, `lghub_core` imports and `ProfileId` with the items above; make `version` optional.
- [ ] **Step 4: Run** the Step 2 command. Expected: all pass, with the same expected texts as L/.
- [ ] **Step 5: Run** `cargo check -p beals-config --no-default-features --all-targets`. Expected: builds (A without schemars).
- [ ] **Step 6: Commit** `feat(beals-config): port lghub-config's patcher, shape, reader and merge`.

### Task 2: PCPanel-rs's six options (about 1.75 days)

**Files:** Modify `shape.rs`, `patch/mod.rs`, `patch/layout.rs`, `merge.rs`, `file_type.rs`; create `kinds.rs`, `tests/pcpanel.rs`.

**Interfaces:**
- Consumes: `MapOptions` (Task 1).
- Produces: `Shape::List { item, id_key, kind_key, fixed: bool }`; `TableShape { fields, doc: String, labels: Labels, short_form: Option<&'static str>, unknown: Unknown }` (`labels`, `unknown` filled in Tasks 3 and 5; default values here); `Field { name, doc, shape, presence, labels, layout: Layout }`; `pub enum Layout { Auto, OwnSection, Inline }`; `pub struct Secret(pub &'static str)` (a `FieldKind`, from P/file_type.rs:487-513), A syntax `secret in "where.to.put.it"` (P/file_type.rs:194-197).

Behaviour, from P/ (the source lines are the spec): missing-is-default (P/patch/layout.rs:88-100, P/patch/mod.rs:186-225, P/merge.rs header); key order (P/patch/mod.rs:190-193, 743-756); fixed lists (P/patch/mod.rs:256-264); layout hints (P/patch/layout.rs:351-376); short form (P/patch/mod.rs:280-292, 516-587, P/patch/layout.rs:44-61, 216-281: `run`/`actions` become "the table may be written as its `short_form` field").

- [ ] **Step 1: Write the tests** in `tests/pcpanel.rs` with test types modelled on P/'s device file: copy each P/tests/patching.rs and P/src/files/tests.rs case that exercises one of the six, with its input and expected text unchanged. Add `secret_key_names_its_place_and_hides_its_value`: a file with `password = "hunter2"` gives one error whose message contains `"obs.password"` and not `"hunter2"`.
- [ ] **Step 2: Run** `cargo nextest run -p beals-config --test pcpanel`. Expected: fail.
- [ ] **Step 3: Implement** each option on the shape, replacing P/'s `KeyKind`/`is_action_list`/`trim`/`RuleTarget` checks with the option fields.
- [ ] **Step 4: Run** `cargo nextest run -p beals-config --features json-schema`. Expected: all pass, Task 1's tests unchanged.
- [ ] **Step 5: Commit** `feat(beals-config): PCPanel-rs's six layout and map options`.

### Task 3: Labels and helpers (about 1 day)

**Files:** Modify `shape.rs`, `file_type.rs`; create `labels.rs`.

**Interfaces:**
- Produces: `pub struct Labels { pub title: Option<String>, pub group: Option<&'static str>, pub icon: Option<&'static str>, pub custom: Option<&'static str>, pub wants: Option<&'static str> }` (`Default`). A field without `group` joins the group of the field before it (AT/config/options.rs:342-389 semantics).
- `pub fn check_field(shape: &Shape, path: &KeyPath, value: &Value) -> Result<(), Vec<Diagnostic>>` (alt-tab's `Field::accepts`).
- `pub fn changed_paths(old: &Value, new: &Value, shape: &Shape) -> Vec<KeyPath>` (alt-tab's dirty count; lists with ids compared item by item).
- A: `file_struct!` accepts `labels = { title: "...", group: "...", ... }` per field (builder picks the token form).

- [ ] **Step 1: Write the tests:** a struct whose fields carry each label reads back the same labels from `shape()`; group inheritance; `check_field` rejects `5000` for `1..=50` with a path; `changed_paths` gives exactly `[a.b]` for one changed nested field and `KeyPath(vec![Seg::Key("labels".into()), Seg::Index(1)])` for one changed item of an id list.
- [ ] **Step 2: Run** `cargo nextest run -p beals-config labels`. Expected: fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the Step 2 command. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals-config): field and table labels, check_field, changed_paths`.

### Task 4: Small value rules (about 1 day)

**Files:** Modify `shape.rs`, `file_type.rs`, `kinds.rs`, `patch/mod.rs`, `node.rs`.

**Interfaces:**
- `Shape::Choice { choices: Vec<(&'static str, String)>, ignore_case: bool }`; reading returns the canonical spelling.
- `StrRule.min_len` counts characters after trimming (AT/config/options.rs:433-434).
- `pub struct Pattern { pub source: &'static str, pub dialect: Dialect, pub rule: &'static str }`, `pub enum Dialect { Rust, Ecma }`. `Rust` is compiled once (lazily) with the `regex` crate (feature `regex`), `Ecma` with regress and the `u` flag (feature `regress`); each variant exists only with its feature. JSON Schema's `pattern` is `source` verbatim. A value must pass `check` and `pattern` when both are set. `#[doc(hidden)] pub mod __private` re-exports `regex` and `regress` (each with its feature) for the derive.
- `pub enum Sides { All(f64), Each(Vec<(String, f64)>) }` with `pub struct SidesIn { pub keys: &'static [&'static str], pub range: RangeInclusive<f64> }` as its `Values` (alt-tab's `Spacing` uses `["left","right","top","bottom"]`, `Gap` uses `["x","y"]`).
- Patch output: CRLF input gives CRLF output (detect on input, convert after rendering); a `Float` with no fraction where the shape is `Float` is written as an integer (`48`).

- [ ] **Step 1: Write the tests:** `"ESC"` reads as `"Esc"` with `ignore_case`, and is an error without it; `"  "` fails `min_len = 1`; `HEX_COLOR` accepts `#ff8800`, rejects `#ff88`; pattern `^#[0-9a-fA-F]{6}$` accepts `#FF8800` and rejects `#ff88` with its `rule` as the message, once with `Dialect::Rust` and once with `Dialect::Ecma`; `\\d+` with `Dialect::Rust` accepts `"٣"` (Arabic-Indic digit) and with `Dialect::Ecma` rejects it (the dialects differ, as documented); and a field with both a check and a pattern fails when either fails; `Sides` reads `8` and `{ left = 2, top = 4 }` and rejects `{ middle = 1 }` and `{ left = 999 }` outside the range; `crlf_stays_crlf` (a CRLF file with a multi-line string, one value patched: no `\n` without a preceding `\r` in the output); `bom_stays`; `whole_float_written_as_integer` (`48.0` → `size = 48`, read back as `48.0`).
- [ ] **Step 2: Run** `cargo nextest run -p beals-config --features regex,regress`. Expected: the new tests fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the Step 2 command. Expected: all pass.
- [ ] **Step 5: Commit** `feat(beals-config): case-insensitive choices, text rules, Sides, CRLF and whole floats`.

### Task 5: Lenient read (about 1 day)

**Files:** Modify `file.rs`, `file_type.rs`, `shape.rs`.

**Interfaces:**
- `pub enum Mode<'a> { Strict, Lenient { on_problem: Option<&'a dyn Fn(&Diagnostic) -> OnProblem> } }` (`Default` is `Strict`); `pub enum OnProblem { UseDefault, Fail }`.
- `ConfigFile::read_with(text: &str, mode: &Mode) -> Result<Parsed<Self>, Vec<Diagnostic>>`; `read(text)` is `read_with(text, &Mode::Strict)`. `Parsed { value, problems: Vec<Diagnostic> }` (rename of `warnings`).
- Lenient rules: a bad defaulted field takes its default and its error becomes a warning ending in `", so using <default as TOML>"`; a struct that cannot be read takes its `default` expression; a bad item of a `Vec<T>` is dropped; an `Entry<T>` item that cannot be read becomes `Entry::Raw`. Not valid TOML: `Err` in both modes.
- `pub enum Entry<T> { Read(T), Raw(Raw) }`, `pub struct Raw { pub value: Value, pub text: String }` (`text` is the item's exact text; `to_value` gives `value`, so a patch leaves it alone). `impl<T: FileType> FileType for Entry<T>`.
- `pub enum Unknown { Warn, Error }` on `TableShape` (default `Warn`); A: `unknown = error`.

- [ ] **Step 1: Write the tests:** `switch_delay_ms = 50000` (range `0..=5000`, default 300) strict: `Err` with one error; lenient: value 300 and one warning ending `", so using 300"`; a `Vec` item with a bad field dropped, others kept; an `Entry` list keeps the bad item as `Raw` with its exact text; `unknown = error` turns an `Entry` item with an unknown key raw; hook returning `Fail` for paths starting `telemetry` makes the read `Err` while a bad value elsewhere still falls back; broken TOML is `Err` in lenient mode.
- [ ] **Step 2: Run** `cargo nextest run -p beals-config lenient`. Expected: fail.
- [ ] **Step 3: Implement** with a lenient flag on `ReadCx` and L/'s `ReadCx::leniently`.
- [ ] **Step 4: Run** `cargo nextest run -p beals-config`. Expected: all pass; strict results unchanged.
- [ ] **Step 5: Commit** `feat(beals-config): lenient reading mode`.

### Task 6: Lenient save (about 2.5 days)

**Files:** Modify `file.rs`, `patch/mod.rs`, `patch/list.rs`; create `tests/alt_tab.rs`, `tests/fixtures/alt-tab.toml`.

**Interfaces:**
- `ConfigFile::patch_with(&self, text: &str, mode: &Mode) -> Result<Saved, PatchError>`; `patch(text)` is strict as today. `pub struct Saved { pub text: String, pub untouched: Vec<KeyPath> }`.
- Lenient: `old` is the lenient read of `text` (raw items as their `Raw::value`); the result is accepted when its lenient read equals `self.as_loaded()` and its problems are a subset (by path and message) of the old ones. Strict: unchanged (`PatchError::Unreadable` on any error).

- [ ] **Step 1: Write the fixture and tests.** `alt-tab.toml`: header comment, five sections, three `[[shortcut]]` (the middle one raw: unknown `action`), `rule.cel` on one, two `[[label]]`, `[[overlay.element]]` with one bad `kind`, a `Spacing` table, CRLF line endings. Test types modelled on AT/config.rs and AT/config/options.rs, declared with A. Tests: `edit_an_option_keeps_everything_else` (one line differs, CRLF kept); `raw_shortcut_survives_reorder_and_delete` (Review Focus 2); `append_label_to_a_file_with_problems` (earlier bytes unchanged, `untouched` lists the raw shortcut and bad element); `strict_refuses_the_same_file` (`PatchError::Unreadable`).
- [ ] **Step 2: Run** `cargo nextest run -p beals-config --test alt_tab`. Expected: fail.
- [ ] **Step 3: Implement**, using the Task 0 results for `rule.cel` and `element = []`.
- [ ] **Step 4: Run** `cargo nextest run -p beals-config`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(beals-config): lenient save around unreadable parts`.

### Task 7: Merge with rules, any-TOML shape, draft text (about 2.5 days)

**Files:** Modify `merge.rs`, `shape.rs`, `patch/mod.rs`; create `tests/cli_rules.rs`.

**Interfaces:**
- `Shape::Any` (any TOML; tables merged key by key, everything else one value; the patcher treats each value as opaque).
- `pub struct MergeRules { pub conflicts: Conflicts, pub deletions: Deletions }`, `pub enum Conflicts { DraftWins, KeepCurrent }`, `pub enum Deletions { Apply, Report }` (`Default`: `DraftWins`, `Apply`).
- `pub fn merge(base: &Value, draft: &Value, current: &Value, shape: &Shape, rules: &MergeRules) -> Merged`; `pub struct Merged { pub value: Value, pub notes: Vec<MergeNote> }`; `pub struct MergeNote { pub path: KeyPath, pub kind: NoteKind }`; `pub enum NoteKind { Conflict, StaysDeleted, Removed }` (same meanings as CLI/mod.rs's `NoteKind`).
- `rebase<T: FileType>(base, draft, current) -> Option<(T, Vec<MergeNote>)>` (now with notes).
- `pub fn patch_from(text: &str, old: &Value, new: &Value, shape: &Shape, new_text: Option<&str>) -> Result<String, PatchError>` (`patch` is `patch_from(.., None)`): a key added by the patch takes its comment and formatting from `new_text` when it has the same key path.

- [ ] **Step 1: Write the tests** in `tests/cli_rules.rs`, one per row of the TOML merge rules table in `docs/superpowers/specs/2026-12-12-beals-cli-template-design.md`, using `Shape::Any`, `KeepCurrent`, `Report` and the template text as `new_text`. Take the inputs and expected texts from CLI/toml.rs's tests where they exist. Plus: draft-wins conflict gives a `Conflict` note; L/'s merge tests still pass.
- [ ] **Step 2: Run** `cargo nextest run -p beals-config --test cli_rules`. Expected: fail.
- [ ] **Step 3: Implement.** Reuse CLI/toml.rs's `keep_closing_comments` idea for comments under the last table only if a test needs it.
- [ ] **Step 4: Run** `cargo nextest run -p beals-config`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(beals-config): merge rules, notes, any-TOML shape and draft text`.

### Task 8: `#[derive(FileType)]` (about 2.5 days)

**Files:** Create `crates/beals-config-derive/*`, `crates/beals-config/tests/derive.rs`; modify `crates/beals-config/src/lib.rs`, root `Cargo.toml` (`syn = "3"`, `quote = "1"`, `proc-macro2 = "1"`, `darling = "0.24"`).

**Interfaces:**
- Produces: `#[derive(FileType)]`, generating `FileType` (and `FileFields` for structs) directly, not via `file_struct!`. Generated code names items through `::beals_config::`.
- Struct attributes: `#[file(default = expr, id_key = "..", kind_key = "..", unknown = "error", short_form = "..", rename_all = "..", ignored("key" = "why", ..), title/group/icon/custom/wants = "..")]`.
- Field attributes: `#[file(rename = "..", required, flatten, sized, secret = "..", with = expr (a custom FieldKind), range = a..=b, values = expr, min_len = n, check = path, pattern = "..", ecma_pattern = "..", rule = "..", ignore_case, default = expr, fixed, missing_is_default, order = path, exactly_one, own_section, inline, title/group/icon/custom/wants = "..")]`. `Option<T>` is optional. Docs come from `///`; a first line `# Title` sets `labels.title`. Defaults come from `Default` unless `default =` is given.
- Enums: unit enums become `Choice` (variant names via `rename_all`, default `snake_case`, `#[file(rename = "..")]`, `ignore_case` on the enum); data enums with `#[file(tag = "..")]` become `Tagged`.
- Errors: an unknown attribute, `range` on a non-number, or `optional` on a non-`Option` is a `syn::Error` spanned on that attribute. `pattern` is parsed with regex-syntax and `ecma_pattern` with regress at expansion (an invalid pattern is an error on the literal); without the matching feature, the attribute is the error "`pattern` needs beals-config's `regex` feature: features = [\"regex\"]" (or `ecma_pattern` / `regress`), as garde does.
- Feature `json-schema` (turned on by beals-config's): also emits `impl JsonSchema` via Task 9's `schema_for`. Features `regex` and `regress` (turned on by beals-config's): allow `pattern` and `ecma_pattern`; the derive depends on regex-syntax and regress respectively for the expansion-time check.

- [ ] **Step 1: Write the tests** in `tests/derive.rs` (with `json-schema` on): re-declare the test types of `tests/common`, `tests/pcpanel.rs` and `tests/alt_tab.rs` with the derive in a module each; for each pair, `format!("{:?}", A::shape()) == format!("{:?}", B::shape())` and both read every fixture to equal values and problems. Add a struct using every field attribute.
- [ ] **Step 2: Run** `cargo nextest run -p beals-config --features json-schema --test derive`. Expected: compile errors.
- [ ] **Step 3: Implement** the derive: darling structs for the attributes (a small `FromMeta` newtype for `range`), `syn::Error`/darling's accumulator for errors.
- [ ] **Step 4: Run** `cargo nextest run --workspace --all-features`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(beals-config-derive): derive FileType`.

### Task 9: `json-schema` feature (about 0.75 days)

**Files:** Create `src/schema.rs`, `tests/fixtures/schema.json`.

**Interfaces:**
- `pub fn schema_for<T: FileType>() -> schemars::Schema` (draft 2020-12; `Named` shapes become `$defs` references; ranges, choices with descriptions, `required`, defaults, labels as `x-title`, `x-group`, `x-icon`, `x-custom`, `x-wants`; `Pattern.source` as `pattern`; other checks only in `description`).
- `#[macro_export] macro_rules! impl_json_schema { ($ty:ty) => { .. } }` for hand-written `FileType` types. `pub use schemars` re-export (under `#[doc(hidden)] pub mod __private`).

- [ ] **Step 1: Write the test** `schema_is_current`: `schema_for::<AltTabSettings>()` (the Task 6 test type) serialised with `serde_json::to_string_pretty` equals `tests/fixtures/schema.json`; with `BEALS_CONFIG_UPDATE_SCHEMA=1` it rewrites the file (CRLF-normalised, as L/ipc/schema.rs:418-435 does). And a derived type embedded in a `#[derive(JsonSchema)]` struct compiles and references it.
- [ ] **Step 2: Run** with the env var once, inspect the file, then without it. Expected: pass.
- [ ] **Step 3: Commit** `feat(beals-config): JSON Schema from the shape`.

### Task 10: `files` feature (about 0.5 days)

**Files:** Create `src/files.rs`; modify `Cargo.toml` (`beals-files = { path = "../beals-files", optional = true }`; dev: `beals-files` with `testing`).

**Interfaces:**
- `pub fn load<T: ConfigFile>(fs: &impl beals_files::Fs, path: &Path, mode: &Mode) -> io::Result<Loaded<T>>`; `pub struct Loaded<T> { pub read: Result<Parsed<T>, Vec<Diagnostic>>, pub bytes: Option<Vec<u8>> }` (`bytes: None`: no file; reads as the type's default).
- `pub fn save<T: ConfigFile>(fs: &impl beals_files::Fs, path: &Path, base: &T, draft: &T, seen: Option<&[u8]>, mode: &Mode, private: bool) -> Result<SavedFile<T>, SaveError>`; `pub struct SavedFile<T> { pub value: T, pub bytes: Vec<u8>, pub notes: Vec<MergeNote>, pub untouched: Vec<KeyPath> }`; `pub enum SaveError { Io(io::Error), Patch(PatchError), Unmergeable, Busy }` (`Busy`: still changing after 3 attempts).
- Loop: patch `draft` into `seen`'s text; `fs.replace(path, seen, Some(new), private)`; on `Replaced::Changed` re-read, `rebase(base, draft, current)`, patch into the current text, retry.

- [ ] **Step 1: Write the tests** with `TestFs`: plain save; a hand edit between load and save is merged (both edits in the result, a note when both touched one key); the file deleted in between is recreated with the draft; `Busy` when `before` changes the file on every attempt.
- [ ] **Step 2: Run** `cargo nextest run -p beals-config --features files`. Expected: fail, then pass after Step 3.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Commit** `feat(beals-config): files feature, safe save with merge and retry`.

### Task 11: README, tasks, final check (about 0.5 days)

**Files:** Create `crates/beals-config/README.md` (doc-tested); modify `mise.toml` `[tasks.features]`, `CLAUDE.md` (the `features` row), `docs/superpowers/plans/2026-12-15-beals-config-followups.md`.

- [ ] **Step 1: README** with doc-tested examples: declaring a settings type with the derive, strict and lenient reading, patching, `schema_for`, `files::save`.
- [ ] **Step 2: Extend `features`** with `cargo check -p beals-config --no-default-features --all-targets`, then `--features json-schema`, `--features files`, `--features regex` and `--features regress`, and `cargo check -p beals-config-derive --all-targets`. Update the CLAUDE.md row to "each beals-files and beals-config feature builds alone".
- [ ] **Step 3: Run** `mise run lint` then `mise run test`. Expected: clean and green.
- [ ] **Step 4: Follow-ups file:** add "Delete A once the apps use B", "Switch the beals CLI's `merge_toml` to `Shape::Any`", and anything deferred during the build.
- [ ] **Step 5: Commit** `docs(beals-config): README, feature checks, follow-ups`. Push a branch for CI only if the user asks; the user cuts the tag.

## Self-review

- Spec coverage: port from lghub-rs with A (T1); six PCPanel-rs options (T2); labels, `check_field`, dirty paths (T3); text rules, case-insensitive choices, Sides, CRLF, BOM, whole floats (T4); strict/lenient read with hooks, `Entry`, unknown-key choice (T5); lenient save (T6); merge with notes, any-TOML, deletion rule, draft text, CLI rules table (T7); derive and A-vs-B (T8); `json-schema` (T9); `files` (T10); README, each feature alone (T11, T1 Step 5); spike (T0); `ConfigFile` hooks kept (T1). Not covered: nothing in scope. Switching the apps and the CLI is out of scope, as in the spec.
- Estimate: about 16 days, in line with the spec's 15 to 16.5.
