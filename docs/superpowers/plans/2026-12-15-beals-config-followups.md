# beals-config follow-ups

## Spike results

Scratch test (not committed) of lghub-rs's `patch` code (`patch/`, `node.rs`, `value.rs`, `diagnostic.rs`, `check.rs` copied, a minimal `shape.rs`) against toml_edit 0.25.21. None of it breaks the plan.

- (a) OK. Editing `rule.cel` in the second `[[shortcut]]` gives `rule.cel = "c == \"3\""`. Editing the first keeps its trailing `# why`. Removing `rule.cel` removes only that line. A new sibling `rule.note` is added as a dotted key (`rule.note = "added"`) under the same block. Nothing else in the text changes.
- (b) OK with L/'s own `Doc` layer, not with toml_edit alone. toml_edit puts the whole comment run above the first block, header included, into that block's prefix (`"# file header\n\n# about one\n"`). L/'s `patch` keeps a comment that touches the block with the block and a comment after a blank line with the file: deleting the first block gives `# file header\n\n# about two\n[[shortcut]]...`; inserting before it gives the new block first and `# about one` still above the old one. When the comment touches the first block (`# file header\n[[shortcut]]`) it counts as the block's, so inserting before it moves it down with the block and the text starts with a blank line (cosmetic; only seen when the file has no root keys).
- (c) OK. Read: `element = []` is `List([])`, a missing key is absent, and the two values are not equal. Write with `Presence::Optional`: missing to `[]` writes `element = []`; `[]` to missing removes the line; `[]` unchanged stays. Write with `Presence::Default(List([]))`: missing to `[]` writes nothing; a `dflt = []` already in the file is kept when unchanged, and is removed when the new value omits it. So a field that must tell `[]` from missing has to be `Optional`, not `Default([])`.
- (d) OK. toml_edit parses a BOM text without error, but `to_string` drops the BOM (round trip is not exact). L/'s `patch` strips the BOM before parsing and puts it back: unchanged and edited output both start with exactly one BOM.
- (e) Handled, but toml_edit alone mangles it (toml_edit #1213 confirmed). On CRLF input, `to_string` gives LF for every line ending except those inside the multi-line string, which stay CRLF (`"version = 1\nbody = \"\"\"\r\nline1\r\nline2\r\n\"\"\"\n..."`), and setting a string that holds `\r\n` writes `a\\r\nb` (escaped CR, bare LF). L/'s `patch` normalises to LF first, so its output has no CR at all (the multi-line string reads back as `line1\nline2\n`). Task 4 can put CRLF back with `out.replace('\n', "\r\n")`: on the spike's input, `normalize(text)` then LF to CRLF equals the original text exactly, and the normalised text round-trips through toml_edit unchanged. This works because `normalize` leaves no stray CR.

## Deferred during the build

- Task 1: `serde_json` is an optional dependency of `beals-config` itself, not in the root `[workspace.dependencies]`.
- Task 1: `Pattern` and `Dialect` exist from Task 1 (no feature gate yet); Task 4 gates the variants.
- Task 1: test data uses generic Windows paths (`C:\Games\...`, `C:\scripts`). The path guard added on main (`.githooks/`) may flag them at merge; mark them `path-ok` or list them in `.githooks/allow-paths`.
- Task 1: one test name in `tests/patching.rs` was changed from a personal name to `Kim's "cs"` (input and expected text) for CLAUDE.md's no-personal-details rule.
- Task 1: `ConfigFile` handles `VERSION` itself in `read`, `patch` and `check`; Task 9's `schema_for` must add `version` by hand.
- Task 2: `MapOptions.exactly_one` still has no behaviour. Task 1's interface said Task 2 gives the options behaviour, but it isn't one of the six and no later task names it. Task 6 (`rule.cel`) is the likely owner.
- Task 2: as in PCPanel-rs, a new list whose items have a kind key is written over several lines when it has more than one item or holds such a list (`Tree::is_multi_line`). That now applies to every list with a kind key, so alt-tab's tagged lists will get it too.
- Task 2: `file_struct!` (A) has no syntax for a field's `layout`, a table's `short_form`, a fixed list or map options. The PCPanel-like test types set them by hand, and set a field's layout with a test-only `Laid` field kind. The derive (Task 8) has attributes for all of them.
- Task 2: `TableShape.doc` is always empty from `file_struct!`: `Docs` has no type-level lookup.
- Task 2: `Secret`'s message no longer names PCPanel-rs's `secrets.toml`: the field's text names the place and the file (`` `obs.password` in secrets.toml ``), so the message is P/'s with the text dropped in.
- Task 2: `MapOptions.order` sorts a map's keys whether or not `missing_is_default` is set; P/ sorted only maps whose missing entries are defaults.
- Task 2: `tests/fixtures/device.toml` (copied from P/) has `C:\scripts\tv_on.ps1` where P/ has a personal drive, and `C:\Program Files\...`: generic Windows paths for the path guard, as in Task 1.
- Task 2: a value whose `Secret` field isn't its default can't be patched or checked: it reads back as the default, so `patch` gives `Mismatch` and `check` gives the not-savable error. Apps split secrets out before saving, as P/ does.
- Task 2 review: `tests/common/pcpanel.rs`, `tests/pcpanel.rs` and test data (`obs`, `mqtt`, `discord`, `home_assistant`, `model = "mini"` in `patch/trivia.rs`) carry app-flavoured names; the plan names `tests/pcpanel.rs`. Rename to neutral names before publishing.
- Ruling: `MapOptions.exactly_one` behaviour is built in Task 6 (`rule.cel`).
- Task 3: `check_field` doesn't check a string's `pattern` (Task 4 compiles patterns), id uniqueness in a list, or `MapOptions.exactly_one`; its diagnostics have line 1, column 1, and an unknown key is always an error.
- Task 3: `changed_paths` treats a missing key and a key with its default as different, and reports a list with ids whose shared items moved as one change at the list.
- Task 3: `file_struct!` labels sit after the kind and before `in` (`delay labels = { title: "Delay" } in 1..=50`); a `secret` field's labels are ignored, and a `flatten` field's go on its first field.
- Task 4: `ConfigFile::patch` still normalises to LF before patching, so a CRLF file comes back as LF there; only the free `patch` keeps CRLF. Fixing it means changing Task 1's `everything_else_in_the_file_stays` (it expects `normalize(text)`), so it was left for a ruling.
- Task 4: `file_enum!` has no `ignore_case` form (its variants must equal their snake_case names anyway); the derive (Task 8) builds `Shape::Choice { ignore_case: true }` and reads with `read_choice_ignoring_case`.
- Task 4: `Sides` has a hand-written `JsonSchema` (number or object of numbers) under `json-schema`, so it compiles in derived types; Task 9 may refine it (`x-sides`, per-key range).
- Task 4: `Shape::resolve` now matches scalars by kind (bool, number, string/choice) instead of treating every scalar as string-like, so a `OneOf` that has a number form resolves.
- Task 4: a pattern that isn't valid panics on first use; the derive (Task 8) checks it at expansion.
- Task 4: an invalid hand-written `Pattern` panics on first use (the derive checks patterns at expansion, hand-written types are not checked).
- Ruling (Task 4 -> 6): CRLF must stay CRLF through `ConfigFile::patch` too. Task 6 changes it and edits only the CRLF cases of Task 1's `everything_else_in_the_file_stays` (it expected the L/ behaviour, LF out).
- Task 5: a lenient read whose top-level table can't be read (say a required key is missing) is still `Err`: `ConfigFile` has no default to fall back on. A struct falls back to its default only where it's a field with a default.
- Task 5: in lenient mode, `Required`, `Optional`, `Flatten` and `Secret` fields and map entries don't fall back: their error fails the table that holds them, which is then dropped, kept raw, or falls back where it's a defaulted field. `sized` falls back to `{}`.
- Task 5: inside a `Vec` item or `Entry`, a bad defaulted field falls back like anywhere else, so the item is kept; only an item that still can't be read is dropped or raw.
- Task 5: `Raw.value` has a date or time as an empty string (`Value` has none). `Raw.text` has LF line endings.
- Task 5: `ConfigFile::check` (strict) fails on a value with an `Entry::Raw` item; `patch` still reads strictly. Both are Task 6's.
- Task 5: the lenient hook sees every warning (unknown keys too), after `clean_diagnostics`; one it fails keeps its ", so using …" text.
- Task 5: a version that's missing, bad or too new still fails a lenient read.
- Task 6: `patch_with`'s "no new problems" check ignores list indexes in paths (deleting an item moves the problems of those after it), and counts each old problem once; a problem that moves to another item with the same message still passes.
- Task 6: `ConfigFile::check` still reads strictly, so a value holding an `Entry::Raw` item fails it; apps with raw items save with `patch_with` in lenient mode.
- Task 6: a plain `Vec` whose bad item a lenient read dropped can't be patched once that list changes (`PatchError::Layout`: the old value has fewer items than the file). Lists that must survive edits use `Entry`.
- Task 6: `check_field` and `merge` don't know `MapOptions.exactly_one`; only reading (`read_map_with`) and the patcher (dotted key) do.
- Task 6: a new field in a `[[block]]` goes after the nearest earlier field in shape order, and a tagged variant's fields start with its tag, so a new `rule.cel` lands after `keys`, not after `action`, when the file has `keys` first.
- Task 6: alt-tab's `show-delay-ms` is `u64`; `u64` isn't a `Number` yet, so the test type uses `u32`.
- Ruling (Task 6): the lenient-save 'problems are a subset of the old ones' check compares paths without list indexes and counts each old problem once. Reason: deleting an earlier item shifts the raw item's index. Limit: a new problem with the same message at another index passes.
- Task 6: `ConfigFile::check` is strict, so a value holding `Entry::Raw` fails it (it has no file text).
- Task 6: `tests/fixtures/.gitattributes` keeps the CRLF fixture CRLF in git.
- Task 7: `Shape::Any` sees a date or time as an empty string (`Value` has none), so a template's change to one is never merged or written. The CLI switch needs `Value` to hold them.
- Task 7: there's no public text-to-`Value` conversion; `tests/cli_rules.rs` has its own. The CLI switch to `Shape::Any` needs one (crate-internal `file::value_of` exists).
- Task 7: "the patcher treats each value as opaque" is read as: an `Any` list is matched like a list without ids (equal items, then by position) and edited in place, so comments on its items stay. Making `Any` items opaque in `list::plan`'s sense would drop the comments that the `[[bin]]` half of the CLI's `replacing_tables_keeps_comments` (ported) keeps.
- Task 7: `patch_from` copies nothing inside a list (any `Seg::Index` in the path), nor a table the draft writes as dotted keys; those get `patch`'s own text.
- Task 7: the CLI's `keep_closing_comments` wasn't ported: its exact-text tests pass with the `Doc`'s own section endings. the table half of `replacing_tables_keeps_comments` (template changes a table's form) and `inline_table_in_app` weren't ported; the CLI's `detail` text ("a: kept 1") has no equivalent, since notes carry only a path and a kind.
- Task 7: under `DraftWins`, the draft's change to a key deleted by hand brings it back with a `Conflict` note (not `StaysDeleted`), and the draft's deletion of a key changed by hand deletes it with a `Conflict` note. Lists with ids now note each item's conflicts at `Seg::Index` (its index in `current`, else in the draft).
- Task 7: `Deletions::Report` makes `merge` walk into tables that only the draft changed, to keep what the draft deleted inside them; typed tables that must be one value (tagged variants, choices) still take the draft's whole.
- Task 7 review: `Value` has no date/time variant, so with `Shape::Any` dates read as empty strings. Unchanged dates are kept byte for byte, but (1) a template's change to a date is invisible, (2) a hand-changed date is silently overwritten if the template turns that key into a string, (3) a date added by the template is written as `""` unless `new_text` supplies it (and nothing inside lists or dotted tables is copied), (4) dates inside a changed list are written as `""`. Fix before switching the CLI's `merge_toml` to `Shape::Any` (add a date variant to `Value`).
- Task 7 review: `patch` and `patch_from` always end the text with a newline, even when nothing changed. Callers (Task 10's save) must skip patching when the merged value equals the current value.
