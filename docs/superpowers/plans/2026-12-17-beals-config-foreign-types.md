# beals-config: types from another crate, Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A config crate can describe types that live in a core crate which doesn't depend on beals-config.

**Architecture:** `FileType`, `FileFields`, `Values` and `FieldKind` get a marker type parameter that defaults to `()`. Built-in types implement them for `()` only, so the compiler can infer each field's marker. Whole files stay local types.

**Tech Stack:** Rust (toolchain from `rust-toolchain.toml`), `macro_rules!`, the `beals-config-derive` proc macro. Tests run with nextest.

**Spec:** `docs/superpowers/specs/2026-12-15-beals-config-design.md`, "Types from another crate"

## Global Constraints

- Existing tests, the README examples and code for local types pass unchanged.
- No new third-party dependency. The fixture crate uses the workspace's `schemars`.
- Don't add a marker to `ConfigFile`, `Number`, `patch`, `rebase`, `load`, `save` or `schema_for`.
- Built-in types (`bool`, `String`, numbers, `Sides`) implement `FileType` for `()` only.
- Run one cargo command at a time, through `mise exec --`. Only relative paths in committed files.

## Review Focus

Each has a test in Task 1.

1. A bad foreign item in a `Vec`, read leniently, is dropped with a warning, and the rest is kept.
2. A hand-written impl for a foreign type calls `u16::from_node`, `u16::shape` and `.to_value()` without annotations.
3. A foreign field with the app's own values (`impl Values<Icon, MyApp> for ..`) works with `in` and `#[file(values = ..)]`.
4. The derive's shape options (`fixed`, `ignore_case`) work on foreign fields.
5. An unknown key in a whole file made with `flatten` is still reported.

---

### Task 1: The marker parameter

**Files:**
- Modify: `crates/beals-config/src/file_type.rs` (traits, impls, `file_struct!`, `file_enum!`)
- Modify: `crates/beals-config/src/file.rs` (`Entry<T>`), `crates/beals-config/src/tuned.rs`
- Modify: `crates/beals-config-derive/src/lib.rs` (three generated paths)
- Create: `crates/beals-config/tests/app-core/{Cargo.toml,src/lib.rs}` (a separate crate, or the types aren't foreign)
- Modify: `crates/beals-config/Cargo.toml`: dev-dependency `app-core = { path = "tests/app-core" }`
- Test: `crates/beals-config/tests/foreign.rs`

**Interfaces:**
- Produces:
  - `FileType<C = ()>`, `FileFields<C = ()>`, `Values<T, C = ()>`, `FieldKind<T, C = ()>`
  - `file_struct!(Type in Marker, default = .., { .. })`, `file_enum!(Type in Marker { .. })`
  - fixture `app_core::{Dpi, Icon, Daemon, Settings}`

- [ ] **Step 1: Create the fixture crate**

`publish = false`, `[lints] workspace = true`, one dependency: `schemars.workspace = true`. Every type derives `Clone, Debug, PartialEq, Default, JsonSchema`, and every type, field and variant has a doc comment (`Docs` panics without one):

- `Dpi { shift: u16 }`
- `Icon { Material (default), Lucide }`, serialised as `snake_case`; `Lucide`'s doc is `Thin lines.`
- `Daemon { delay_ms: u32, apps: Vec<String>, icon: Icon, dpi: Dpi, stages: Vec<Dpi>, maybe: Option<Dpi>, lights: BTreeMap<String, Dpi> }`
- `Settings { daemon: Daemon, gui: Dpi }`

- [ ] **Step 2: Write the failing tests in `tests/foreign.rs`**

Declare `struct MyApp;`, then: `impl FileType<MyApp> for Dpi` by hand with plain `u16` calls; `Icon` with `file_enum!`; `Daemon` with `file_struct!` (`delay_ms in 0..=5000, apps, icon, dpi, stages, maybe: optional, lights: custom in Map`); `Settings` with `{ daemon: flatten, gui }`. `Map` is a test-only `impl<C, V: FileType<C>> FieldKind<BTreeMap<String, V>, C>`, modelled on `MapKind` in `tests/derive.rs`. The whole file is `#[derive(FileType)] struct File { #[file(flatten)] settings: Settings }` with `VERSION = Some(1)`.

`TEXT` has `version = 1`, a comment, `delay_ms = 300`, `icon = "lucide"`, one `[[stages]]` with `shift = 7`, `[lights.logo]` with `shift = 9` and `[gui]` with `shift = 3`.

| Test | Asserts |
|---|---|
| `a_file_of_foreign_types_reads` | every value in `TEXT` is read; the keys left out have `Daemon::default()`'s values |
| `a_patch_changes_one_line` | `delay_ms` 300 to 400 gives `TEXT.replace("300", "400")` |
| `a_range_is_checked` | `"version = 1\ndelay_ms = 9999\n"` fails on line 2 |
| `a_bad_item_is_dropped_leniently` | two `[[stages]]`, one with `shift = "x"`: one stage is left, one problem |
| `an_unknown_key_is_reported` | `"version = 1\nnope = 1\n"` gives one warning at path `nope` |
| `a_local_derive_takes_foreign_fields` | a derived struct with `Icon`, `Dpi`, `Vec<Dpi>`, `Vec<Entry<Dpi>>`, `Option<Dpi>`, `sized`, `with = Map`, `fixed`, `ignore_case` and `required` fields (`must: Dpi`) reads `icon = "LUCIDE"`, `maybe = { shift = 2 }` and `must = { shift = 4 }`; without `must` it's an error |
| `a_derived_enum_takes_foreign_data` | `#[file(tag = "kind")]` with `Plain(Daemon)` and `Other { dpi: Dpi }`: each reads back from `Node::from_value(&value.to_value())` |
| `an_app_can_limit_a_foreign_type` | `impl Values<Icon, MyApp> for OnlyLucide`, used with `in` and with `values =`, refuses `"material"` |
| `descriptions_come_from_the_core_crate` (`json-schema`) | `schema_for_file::<File>()` contains `Thin lines.` |

- [ ] **Step 3: Run them to see them fail**

Run: `mise exec -- cargo nextest run -p beals-config --all-features --test foreign`
Expected: doesn't compile, `trait takes 0 generic arguments but 1 generic argument was supplied`

- [ ] **Step 4: Add the parameter**

Impl headers:

- `impl<C, T: FileType<C>> Values<T, C> for AnyValue`
- `impl<C, T: FileType<C>, V: Values<T, C>> FieldKind<T, C>` for `Defaulted<V>`, `Required<V>` and `EmptyDefault<V>`; the same for `Optional<V>` with `FieldKind<Option<T>, C>`
- `impl<C, T: FileFields<C>> FieldKind<T, C> for Flatten`
- `impl<C, T: FileType<C>> FileType<C>` for `Vec<T>` and `Entry<T>`
- `impl<T, C, V: Values<T, C>> Values<T, C> for Tuned<V>`

Every other impl stays as it is. Macros: take `$(in $ctx:ty)?` after `$ty:ident`, and add `(@ctx []) => { () }` and `(@ctx [$ctx:ty]) => { $ctx }` to `file_struct!`. Name the marker in each generated impl header and each `<.. as FileFields>` path, including the `write_fields` call in `to_value`. Derive: write `Values<#value_ty, _>` in the short form, and `FileFields<_>` in the two paths for a one-field variant.

- [ ] **Step 5: Run the crate's tests**

Run: `mise exec -- cargo nextest run -p beals-config --all-features`
Expected: all pass, with no change to an existing test

- [ ] **Step 6: Commit**, with the spec and this plan

`feat(config): describe types from another crate with a marker`

### Task 2: Errors that name the fix, and the docs

**Files:**
- Modify: `crates/beals-config/src/file_type.rs`, `crates/beals-config/src/file.rs` (attributes and rustdoc)
- Modify: `crates/beals-config/README.md`
- Modify: `docs/superpowers/plans/2026-12-15-beals-config-followups.md` (drop the foreign-types note)

**Interfaces:**
- Consumes: Task 1's traits, macro forms and `app_core` fixture

- [ ] **Step 1: Add the notes** with `#[diagnostic::on_unimplemented(note = "..")]`

- On `FileType`: `if {Self} is from another crate, declare \`pub struct MyApp;\` and describe the type with \`file_struct!(.. in MyApp, ..)\`, \`file_enum!(.. in MyApp ..)\` or \`impl FileType<MyApp> for {Self}\``
- On `ConfigFile`: `if {Self} is from another crate, put it in a local struct as its only field, with \`#[file(flatten)]\`, and implement \`ConfigFile\` for that`

- [ ] **Step 2: Check both notes by hand**

Temporarily add to `tests/foreign.rs` a derived struct with a field of a foreign type that isn't described, and a call to a `fn f<T: ConfigFile>()` with `Dpi`. Run `mise exec -- cargo check -p beals-config --test foreign`. Expected: two `E0277` errors, each with its note. Take the lines out again.

- [ ] **Step 3: Document it**

- README: a "Types from another crate" section after "Declaring a settings type", with the spec's example as a doc test that uses `app_core`. Say that an app has one marker, and what `E0283` means.
- Rustdoc: the marker on `FileType`, and the `in Marker` form on both macros.

- [ ] **Step 4: Run the final checks**, one at a time

`mise run lint`, `mise run test`, `mise run check-paths`, then `mise run graph`. Expected: all pass.

- [ ] **Step 5: Commit**

`docs(config): types from another crate; errors that name the fix`
