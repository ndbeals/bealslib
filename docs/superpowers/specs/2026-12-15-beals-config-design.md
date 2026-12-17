# beals-config: design

2026-12-15. Status: approved 2026-12-15. Candidate #5 in [candidates.md](../../candidates.md).

## Intent

PCPanel-rs and lghub-rs each hold a copy of the same TOML settings code: a patcher that turns a settings change into a minimal edit of the user's hand-written file, a typed file schema with line-numbered diagnostics, and a three-way merge of GUI edits onto a file hand-edited since. The core files are identical; the copies drift in their app-specific additions. alt-tab solves the same problem differently (serde and schemars, a ~250-line in-place editor, a loader that never fails), and the beals CLI has a fourth TOML merge (`crates/beals/src/merge/toml.rs`, `merge_toml`).

`beals-config` holds one copy. All three apps will move onto it (separate, later requests). alt-tab moves by rewriting its settings in the new derive, so the crate must do everything alt-tab's settings do today.

Division of labour with candidate #3: beals-config decides what is inside a TOML file and produces new file text; `beals-files` (already built and merged) moves bytes on disk and knows nothing about TOML.

## Goals

- Two crates in the bealslib workspace: `crates/beals-config` and `crates/beals-config-derive` (a derive must live in its own crate). One tag covers both.
- **Always on:** the shape model and `FileType` trait, the reader (strict and lenient modes), the patcher, the three-way merge, the "any TOML" shape with a conflict rule, the `file_struct!`/`file_enum!` macros (A), and `#[derive(FileType)]` (B). Dependencies: toml_edit, strsim, and the derive crate.
- **Optional features, both off by default** (so binaries that don't need them don't grow):
  - `json-schema`: JSON Schema from the shape, through schemars.
  - `files`: a one-file load and save loop on top of beals-files.
- Covers everything in [What alt-tab needs](#what-alt-tab-needs) and [PCPanel-rs's six options](#pcpanel-rss-six-options).
- Pure Rust; builds and passes its tests on Windows, Linux and macOS with no OS-specific code of its own.
- MIT, in this public repo; apps use a git dependency with a tag. Not published to crates.io.
- The crate holds no app names or app types.

## Non-goals

- Switching PCPanel-rs, lghub-rs, alt-tab or the beals CLI. Each is a later request.
- Config version migrations (no app has them). A `version` key stays possible but optional.
- The multi-file save with rollback and the config store actor (PCPanel-rs `transaction.rs`, `core.rs`): app-specific, stays in the apps.
- Domain rules, which stay in alt-tab: shortcut conflict detection and the `off` list, telemetry consent safety, `fix_widths` and other cross-field resets, CEL and template compiling, label id allocation and name uniqueness.
- Settings widgets, problem wording, `--check-config` output and the docs table text. beals-config gives the apps the data (fields, labels, diagnostics); the words and pixels are the apps'.
- Pretty error rendering (annotate-snippets and similar). Apps format diagnostics.

## Anti-goals

- **A save that changes what the user didn't ask to change.** Comments, key order, blank lines, unknown keys, BOM and line endings survive a patch. Every patched text is read back before it is returned.
- **Lenient behaviour by accident.** Strict is the default; lenient is a conscious opt-in.
- **A JSON Schema that disagrees with the reader.** Both come from the shape.
- **Different files after an app switches.** Given the same old file and the same change, the crate must produce the text the apps' own patcher produces today (see Done when).

## Approaches

Each decision was made in conversation on 2026-12-15.

| Decision | Options | Chosen, and why |
|---|---|---|
| Starting copy | PCPanel-rs (more features) or lghub-rs (generic) | **lghub-rs**, with PCPanel-rs's extras added back as general options. lghub-rs's `patch/mod.rs`, `layout.rs`, `shape.rs` and `file_type.rs` are the generic versions. |
| How apps declare settings | A: `file_struct!` macro; B: `#[derive(FileType)]`; C: serde and schemars only (alt-tab today); D: schemars converted into the shape | **A and B together.** A is ported as is so the core is proven first. Apps then move to B, and A is deleted later. B generates the trait impls directly (not by expanding to A), so deleting A doesn't touch B. C has no spans and stops at the first error. D was dropped once alt-tab chose to rewrite in B. |
| Strict and lenient | One behaviour, or a mode per app | **A mode per app, strict by default.** Lenient is opt-in, with optional hooks. Reading is one pipeline whose end differs; lenient saving needs extra patcher work that strict mode never uses. |
| JSON Schema | Derive emits `impl JsonSchema` built from the shape; or an attribute macro that adds `#[derive(JsonSchema)]` and `#[schemars(..)]` attributes | **From the shape.** One source of truth, and hand-written `FileType` types get a schema for free. schemars still does the building, references, drafts and output. (A derive cannot add attributes to its struct; only an attribute macro can.) |
| PCPanel-rs's extras | General shape options and attributes; or a layout hook trait the app implements | **General options.** Other apps can use them, and merge and JSON Schema can see them. A hook would reach deep into the patcher. |
| The beals CLI's `merge_toml` | Keep separate; or build it on beals-config | **Build it on beals-config.** beals-config gets an "any TOML" shape, a conflict rule with a report, a deletion rule, and new keys written from the draft's text, so the CLI's merge becomes a thin layer and its own toml_edit comment code goes. All of that is built now; the CLI's switch is a follow-up and must pass the CLI's existing merge tests. |
| Saving | Leave the glue to each app; or an opt-in `files` feature | **`files` feature, off by default.** Every app writes the same read, patch, compare-and-swap, merge-and-retry loop today. |

## Where the code comes from

Paths below are under `crates/lghub-config/src` and `crates/pcpanel-config/src` in the two apps. A diff with app names normalised (2026-12-15) found:

| Files | Difference | Resolution |
|---|---|---|
| `patch/trivia.rs` (1,324 lines), `patch/list.rs`, `node.rs`, `value.rs` | Identical | Copy once |
| `diagnostic.rs` | One doc comment | Copy once |
| `patch/mod.rs`, `patch/layout.rs`, `shape.rs`, `file_type.rs` | lghub-rs is generic. PCPanel-rs adds ~350 lines: action lists, light ordering, "missing map entry means defaults", the `trim` pair, `secret` fields, `Percent`/`Color`/`ColorA`/`CurveId` types, layout special cases for looks and rule `set` | Start from lghub-rs; add the six options below. App types stay in the apps. |
| `shape.rs` `KeyKind` | Each app has its own key kinds (lghub-rs `Id/Name/Stage/Button`, importing `lghub_core`) | Becomes a validator function on map shapes |
| `file_type.rs` `ReadCx` | PCPanel-rs carries the panel `model` | No app context in `ReadCx`; an app that needs context passes it through its own `FieldKind`/`Values` |
| `files/mod.rs` `ConfigFile` | Requires `version`; `patch` refuses a file with any error (`Self::read` then `PatchError::Unreadable`) | `version` optional. Strict mode keeps the refusal; lenient mode patches around (below). |
| `merge.rs` | Same rules; PCPanel-rs adds built-in curves and missing-is-default (1,002 lines vs 469) | lghub-rs's version, plus missing-is-default from the map option |
| `shape.rs` docs | Field docs come from schemars (`Docs::of::<T: JsonSchema>`) | The derive reads `///` comments directly; the core no longer needs schemars |

The `ConfigFile` hooks the apps override stay as trait methods, so test types (and later the apps) can carry their own logic: `values_to_patch`, `as_loaded`, and PCPanel-rs's `clean_diagnostics`. PCPanel-rs's `redact.rs` (scrubbing secrets from problem reports) is not part of this crate; it belongs with the problem-report candidate. My call.

Tests that move (app types replaced by small test types): `tests/patching.rs`, `tests/roundtrip.rs` (proptest), `tests/toml_edit_behaviour.rs`, the unit tests in `patch/trivia.rs`, `merge.rs` and `file_type.rs`. Where PCPanel-rs's tests cover its extras, take those too.

alt-tab's code (`crates/alt-tab-core/src/config.rs`, `config/options.rs`, `config/document.rs`, `settings/model.rs`) is not ported; it defines requirements. An audit of it is in [research/beals-config/alt-tab-audit.md](../../research/beals-config/alt-tab-audit.md) and summarised below.

## The parts

### Shape and `FileType`

The shape describes a file's structure: tables, maps, lists (with an optional id key and kind key), tagged tables, choices, scalars with ranges, one-of, named types. Each field has a name, doc, default or presence (required, optional, defaulted, flatten, empty-default) and labels. `FileType` gives a type's shape, its value, and reading it back from a node with diagnostics. A, B and hand-written impls all produce this trait.

### Reader: strict and lenient

One pipeline. Parse, then walk the shape and collect every problem: line, column, key path, message, severity, never the value itself (values may be secrets), with did-you-mean suggestions for unknown keys.

- **Strict (default):** any error makes the read fail with every diagnostic, as lghub-rs does today.
- **Lenient (opt-in):** a bad value falls back to its default with a problem ("must be X, so using D"); a bad list item is dropped and the rest kept; the read always returns a value plus its problems. A read hook sees each problem and can turn it back into a failure for chosen settings (for example alt-tab's telemetry consent).
- **Lists in lenient mode: the app chooses per list.** A plain `Vec<T>` drops a bad item with a problem. An "entry or raw" element type (named by the builder, say `Entry<T>`) keeps a bad item as its raw text, in file order, so the app can show it read-only and pass it back unchanged; the patcher keeps raw items byte for byte at their place among their neighbours. alt-tab's `[[shortcut]]` and `[[overlay.element]]` use the second (today's `Form::Raw`). My call.
- **Unknown keys: a per-type choice.** A warning (the default, as in lghub-rs) or an error (alt-tab: in an "entry or raw" list, the item becomes raw). My call.
- A file that is not valid TOML at all is unreadable in both modes; the app decides what to do (alt-tab keeps defaults and sets an `unreadable` flag).

### Patcher

`patch(text, old value, new value, shape)` changes only what differs. Comments move with their entries; unknown keys survive; it refuses with a line number rather than rearrange a layout it cannot edit safely; the result is read back.

- **Strict save:** refuses a file that has errors, as today.
- **Lenient save:** works from the file's own value. Parts that don't read are opaque and left byte for byte; the save refuses only if the parts it changed don't read back, or if it adds new errors. A save hook is told which parts were left untouched. This is what lets alt-tab keep unrepresentable shortcuts and bad overlay elements as read-only entries and still save, and append a `[[label]]` to a file with problems.
- Line endings: CRLF files stay CRLF (today's code normalises to LF and writes LF). BOM is kept.
- A float with no fraction is written as an integer (`48`, not `48.0`) where the shape accepts both.

### Three-way merge

`rebase(base, draft, current)`: what the GUI changed (base to draft) applied to what is on disk now (current). Rules as in lghub-rs's `merge.rs` header: one-sided changes win; on a two-sided change the draft wins; tables merge field by field, maps key by key, lists with ids item by item; anything else is one value; the result must read back or there is no result. New: the merge **reports** each place where both sides changed, so a GUI can say "your hand edit to X was replaced".

**Any-TOML shape and the CLI's rules.** Built now, so the beals CLI's template merge can sit on this crate (the CLI itself switches later):

- A shape that accepts any TOML: tables merged key by key, everything else one value.
- A conflict rule: "draft wins" (default) or "keep current and report".
- A deletion rule: "draft deletions apply" (default) or "draft deletions are only reported" (the CLI's "template removed a key: left alone, reported").
- The draft's text, optionally. When given, a key the merge adds is written with its comment and formatting from the draft's text (the CLI's "new key added, with its comment"); without it, the patcher writes new keys as today. So the merge and patch API accept text as well as values from the start.

### Declaring settings: A and B

- **A:** `file_struct!` and `file_enum!` ported from lghub-rs, generalised as above. A keeps taking docs (and `file_enum!`'s check against serde's names) from schemars, so A needs the `json-schema` feature; PCPanel-rs and lghub-rs already depend on schemars. A is temporary, so it gets no schemars-free path. My call.
- **B:** `#[derive(FileType)]` on structs, unit enums and tagged enums. It reads `///` docs (a leading `# Title` line becomes the title), `Default` for defaults (and per-field `default =` overrides), infers `optional` from `Option<T>`, and takes attributes for: file key rename and `rename_all`, kind (required, flatten, empty-default, secret, custom field kind), ranges and other values, text minimum length and pattern, case-insensitive choices, the six PCPanel-rs options, layout hints, and the labels below. A field missing a needed attribute is a compile error pointing at that field.
- A test (with `json-schema` on) declares the same types both ways and checks that A and B give the same shape and read the same files identically.

### Types from another crate

An app can keep its domain types in a core crate that doesn't depend on beals-config, and describe
them in its config crate. The orphan rule forbids `impl FileType for Dpi` there, but allows
`impl FileType<MyApp> for Dpi` when `MyApp` is local. So the traits take a *marker*:

```rust
pub struct MyApp; // once, in the config crate

file_enum!(Icon in MyApp { Material => "material", Lucide => "lucide" });
file_struct!(Settings in MyApp, default = Settings::default(), { delay_ms in 0..=5000, icon });
impl FileType<MyApp> for Dpi { /* by hand, as for a local type */ }

#[derive(Clone, Debug, PartialEq, Default, FileType)]
pub struct SettingsFile { #[file(flatten)] pub settings: Settings }
impl ConfigFile for SettingsFile {}
```

- **The marker** is a type parameter that defaults to `()`: `FileType<C = ()>`,
  `FileFields<C = ()>`, `Values<T, C = ()>` and `FieldKind<T, C = ()>`. Code for local types never
  names it. A field's marker is inferred, so a type can mix fields with and without one.
- **Built-in types implement the traits for `()` only**, never for every `C`. Otherwise
  `u16::from_node(..)` is ambiguous, in apps without a marker too. `Vec<T>` and `Entry<T>` pass their
  item's marker on, and so do the field kinds.
- **`ConfigFile`, `patch`, `rebase`, `load`, `save` and `schema_for` don't have one**, so a whole file
  is a local type: a struct whose only field is the foreign one, with `flatten`, or a newtype
  (`struct SettingsFile(pub Settings);`, which the derive reads as that field flattened). The file's type
  description, labels and `unknown` are then the local struct's.
- **Maps** stay a `FieldKind` of the app's own, which can be generic over the marker.
- **Descriptions** come from the core crate's doc comments, as with A: the core type derives
  `JsonSchema` when the `json-schema` feature is on.

What Rust can't rule out is a compile error that says what to do:

| Mistake | Error |
|---|---|
| A type described with two markers, then used | `E0283`, which lists both impls. Remove one: an app has one marker |
| A foreign type nobody described | `E0277`, with a note that shows the marker and the macros |
| A foreign type used as a whole file | `E0277`, with a note that shows the `flatten` struct |

Not chosen: one `Values` adapter per type (more code in the app, and no `flatten`), deriving in the
core crate (it would link beals-config), a mirror copy of each struct, a second trait with a blanket
impl (a coherence error, `E0119`), and a marker on `ConfigFile` (`load::<T>` would need a second type
argument everywhere).

### Labels for UI and docs

Fields and tables carry: title, description, group, icon, custom widget name, and "what a good value looks like". alt-tab's settings pages and its `docs/config.md` tables are built from these by the app. A helper checks one field's candidate value (alt-tab's `Field::accepts`), and a helper lists the paths that differ between two values (alt-tab's dirty count and diff).

### `json-schema` feature (off by default)

`schema_for::<T>()` builds a whole file's JSON Schema from its shape, using schemars's types and generator. With the feature on, `beals-config` turns on the same feature in `beals-config-derive`, which then also emits `impl JsonSchema` from the shape, so config types embed in apps' other schemars schemas (such as their IPC schemas). schemars is reached through a re-export, so apps don't add it themselves. Hand-written `FileType` types get the impl from a one-line macro. Custom validators appear only as description text.

### `files` feature (off by default)

One file's load and save on top of `beals_files::Fs`: read the file, patch in the change, `Fs::replace` expecting the bytes that were read; on `Replaced::Changed`, re-read, three-way merge, patch and try again (bounded number of attempts). Works in strict and lenient modes. Multi-file saves stay in the apps.

## What alt-tab needs

Already covered by the port: defaults, ranges, enums as choices (including documented variants, which panic in alt-tab today), unknown keys with suggestions, BOM, tagged lists such as `[[shortcut]]` with `action`, leaving default-equal keys out, comments kept on edit, no renumbering of other tables, f32 default noise, refusing to overwrite a changed file (improved by the merge).

Additions (all in Goals): lenient read and lenient save; labels on fields and tables; text minimum length and pattern (alt-tab's `Color` is `^#RRGGBB$`); case-insensitive choices that give back the canonical spelling; "a number or a table by side" (`Spacing`/`Gap`, with a per-field range) as a provided value kind; CRLF kept; whole floats written as integers; a map whose keys are checked by a function and which must have exactly one entry, written as a dotted key (`rule.cel` inside `[[shortcut]]`).

Nested structure alt-tab's file has, which tests must cover: `[[shortcut]]` (no id, tagged, order matters), `shortcut.rule.<lang>`, `[[label]]` (unique `id` and `name`), `[[overlay.element]]` under `[overlay]` (tagged by `kind`), five fixed section tables.

## PCPanel-rs's six options

| Option | Behaviour | Where |
|---|---|---|
| Missing means default | A missing map entry equals one with all defaults; an all-default entry is not written | Map option; the merge honours it |
| Secret field | Never read or written in this file; finding the key is an error that says which file and key it belongs in | Field kind |
| Fixed-position list | Items never move or get matched (`trim = [a, b]`) | List option |
| Key order | New map entries go in an order given by a function (PCPanel-rs: panel order) | Map option |
| Layout hints | "own section" (looks get `[overlay.looks.<id>]`) and "inline" (a rule's `set` stays one line) | Field attribute |
| Short form | A table that may be written as just one of its fields (`actions = [..]` or `actions = { run = true, actions = [..] }`), keeping its form unless it has to change | Table option |

## Libraries

Chosen after a comparison by a Sonnet subagent (2026-12-15; facts from crates.io, docs and issue trackers, not verified by compiling; report in [research/beals-config/libraries.md](../../research/beals-config/libraries.md)).

- **toml_edit** 0.25 (what the apps use). The only maintained crate that edits TOML in place. Known open issues to cover with tests: CRLF with multi-line strings comes back mixed (#1213); dotted-key spelling can change on round-trip (#1214). Spans exist only before `into_mut()`.
- **toml_parser** (same project) to report every syntax error rather than the first: allowed if the builder judges it worth it.
- **strsim** for suggestions (what the apps use).
- **syn**, **quote**, **proc-macro2** for the derive.
- **schemars** 1.x, optional (`json-schema`).
- **beals-files**, optional (`files`), as a path dependency in the workspace.
- **proptest** as a dev-dependency (the round-trip tests use it).

Not adopted: taplo (no release in 19 months, immutable tree), tombi (not published), facet (not at 1.0; revisit later), confique and figment (loaders without comment-preserving edits), serde_path_to_error and serde_ignored (the shape walk covers them), miette, annotate-snippets and ariadne (rendering is the apps' job; ariadne's repository is archived).

## Constraints

- Layout follows the workspace template: Rust version from `rust-toolchain.toml`, `[lints] workspace = true`, shared dependencies in the root `[workspace.dependencies]`. No `unsafe` is expected.
- Other sessions work in this repo (candidate #4 has an approved plan). Build in a worktree; edit the root `Cargo.toml`, `Cargo.lock`, `mise.toml` and CLAUDE.md only as this crate needs, and merge when no other session is changing them.
- The `mise run features` task checks each beals-files feature alone; extend it to beals-config's `json-schema` and `files` (alone and with no features).
- Light process: tests move from the apps; no new test framework. Compile-error tests for the derive (trybuild) are not required; my call.

## Testing and CI

- **Spike first** (throwaway, before the port settles): confirm with toml_edit and the lghub-rs patcher the cases the alt-tab audit could not verify: a dotted `rule.cel` inside a `[[shortcut]]` block, the comment above the first `[[block]]`, `element = []` versus a missing key, BOM round-trip and CRLF. The results decide small parts of the lenient-save and CRLF work.
- The moved tests pass. Each alt-tab addition and each of the six options gets at least one test.
- CI (already in the repo) runs `mise run test` on Windows, Linux and macOS.

## Done when

- The crates build and their tests pass on Windows, Linux and macOS in CI, with no features, with each feature alone, and with all features.
- The moved patching tests reproduce the apps' expected output text, using test types shaped like lghub-rs's and PCPanel-rs's files (PCPanel-rs's through the six options). This is what keeps files unchanged when the apps switch.
- A test type shaped like alt-tab's settings file (sections, `[[shortcut]]` with raw entries, `[[label]]`, `[[overlay.element]]`, `Spacing`) reads leniently, saves around a bad entry leaving it byte for byte, and keeps CRLF.
- A and B give the same shape and readings for the same types.
- With `json-schema`, a test type's schema matches a golden file (regenerated by an environment variable, as the apps do).
- With `files`, a save against a file changed in between merges and retries, tested with beals-files' `TestFs` (its `testing` feature, as a dev-dependency).
- The any-TOML shape with "keep current and report", "deletions only reported" and the draft's text passes every row of the beals CLI's TOML merge rules table (`2026-12-12-beals-cli-template-design.md`), as tests in beals-config: new key added with its comment, yours kept and reported on a conflict, your deletion stays deleted, a template removal left in place and reported. The CLI itself is not changed.
- A README shows declaring a settings type with the derive, strict and lenient reading, patching, and the two features.

## What was built differently

- `schema_for::<T>()` covers one type; `schema_for_file::<T>()` does a whole file and adds the required `version`.
- `Value` has a `Datetime`. It compares by spelling (`Z` and `+00:00` differ).
- A lenient save refuses any change inside a field that fell back, and `untouched` names that field, not the bad key in it. The user fixes it by hand.
- A lenient read is still an error when a top-level table can't be read.
- A `Secret` that isn't its default can't be patched or checked: the app splits secrets out before saving.
- `files::load` reads a missing file from `version = N` (or empty text), with no `Default` bound.

## Known limits

- A file that is not valid TOML cannot be patched in either mode.
- toml_edit's open issues above; the crate inherits them until upstream fixes them.
- Custom validators appear in JSON Schema only as description text.
- The `files` loop has the same race as beals-files: a change between the compare and the rename is not detected.
- macOS and Linux are covered by CI only.

## Estimate

About 15 to 16.5 days of agent work: port and de-app the core with A (2.5), derive with all attributes (2.5), lenient save (2.5), lenient read (1), labels and helpers (1), small alt-tab rules (1), the six options (1.75), any-TOML shape with the CLI's rules and draft text (2 to 2.5), `json-schema` (0.75), `files` (0.5), merge port (0.5).

## Left to the builder

Module layout, error types, exact names, the hook signatures, attribute syntax for the derive, the order labels are stored in, whether to use toml_parser, how the schema is assembled with schemars's API, the retry limit in `files`, the README text.
