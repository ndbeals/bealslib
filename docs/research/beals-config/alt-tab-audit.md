# alt-tab settings vs lghub-config (beals-config port)

Paths: **AC** = ../alt-tab/crates/alt-tab-core/src, **AU** = ../alt-tab/crates/alt-tab-ui/src/settings, **LC** = ../lghub-rs/crates/lghub-config/src. Cover: Y = covered, P = partly covered, N = not covered.

## Nested structure in alt-tab's file
- `[[shortcut]]`: a list of tables with no id, tagged by `action` (`switch` / `toggle-label`). Order matters, because the first one wins a conflict (AC/config.rs:115-130).
- `shortcut.rule`: a map whose key is a user-chosen language (`rule.cel`). It must have exactly one entry, written as a dotted key (AC/config.rs:121,334-338).
- `[[label]]`: a list of tables with ids. `id` (u32) and `name` must both be unique (AC/config.rs:262-300).
- `[[overlay.element]]`: a list under the `[overlay]` section, tagged by `kind` (text/icon/labels). Each kind allows its own keys and ranges (AC/card.rs:136-145,227-300).
- `Spacing`/`Gap`: untagged, either a number or `{left,right,top,bottom}` / `{x,y}` (AC/spacing.rs:6-35).
- Five fixed section tables (AC/config/options.rs:29-36).

## Inventory
| Capability | alt-tab does | lghub-config | beals-config needs |
|---|---|---|---|
| **Declaration & schema** ||||
| Types and defaults | serde + `Default` impls (options.rs:105-125,263-290) | Y: Presence::Default (LC/shape.rs:92-99), file_struct default= (file_type.rs:144-151) | derive reads `Default` |
| Docs | schemars description (options.rs:493-498) | Y, but via schemars `Docs::of` (shape.rs:180-248) | derive takes `///` directly, so schemars goes |
| Ranges | `range(min,max)` (options.rs:65-99) | Y: `in a..=b` (file_type.rs:313-321,821-921) | `#[config(range=..)]` |
| Text min length | `length(min=1)`, trimmed (options.rs:211,309,433-434) | N: StrKind has Any/Id/Color only (shape.rs:55-59) | `StrKind::NonEmpty` or min_len |
| Pattern / colour | Color `^#RRGGBB$` + x-wants (options.rs:157-190) | P: StrKind::Color exists (shape.rs:58), lghub's format not checked | generic `Str{pattern}` or keep Color |
| Enum choices | kebab-case enums (options.rs:139-155) | Y: Choice, file_enum! (shape.rs:26; file_type.rs:268-291) | derive on unit enums |
| Case-insensitive choice + canonical spelling | Key accepts any case (AC/keys.rs:170-173), `spelled()` (options.rs:416-424) | N: read_choice matches exactly (file_type.rs:734) | `ignore_case` flag on Choice; return the canonical value |
| Generated choice list (64 keys) | Key's JsonSchema enum (keys.rs:149-168) | P: hand-written FileType + Choice | custom `FileType`, allowed today |
| Documented variants | not possible: oneOf panics (options.rs:580) | Y: Choice docs (shape.rs:26) | none (improves on alt-tab) |
| x-group, x-icon, x-custom, x-wants | schemars extend (options.rs:46,65,306; keys.rs:165) | N: Field is name/doc/shape/presence (shape.rs:81-88); TableShape has no doc | `attrs: &[(&str,&str)]` on Field and TableShape |
| Titles (`# Title` doc, -ms/-seconds rule) | options.rs:500-512,528,541 | N | derive splits off a `# ` first line; title() stays in app |
| Section title/description/icon | type doc on struct (options.rs:38-47,194-198) | N: no table-level doc | TableShape gets doc/title/attrs |
| Spacing "number or table by side" with per-field range | x-spacing + extend min/max (spacing.rs:105-128; layout.rs:21-40) | P: Shape::OneOf (shape.rs:48) + custom Values (file_type.rs:293-298) | `SpacingIn(range)` Values; UI recognises Named("Spacing") |
| f32 default noise | options.rs:522-525; model.rs:544-552 | Y: shortest_f64 (file_type.rs:923-930) | none |
| Whole floats written as `48` | model.rs:165-168,546-552 | N: writes TomlValue f64, so `48.0` (patch/layout.rs:363) | write integral Float as Int |
| `version` key | none | forced by ConfigFile (files/mod.rs:45-46,143-194) | make it optional |
| lghub-only kinds | none | KeyKind Id/Name/Stage/Button, ProfileId, lghub_core (shape.rs:12-15,63-72; file_type.rs:768) | make KeyKind a validator fn and drop these |
| **Reading & validation** ||||
| Loader never fails; bad value falls back to its default with a problem | options.rs:597-643 ("must be X, so using D") | N: errors fail the file (file_type.rs:124-125; files/mod.rs:50-69); `leniently` exists (file_type.rs:57-68) | lenient mode: Defaulted becomes leniently + default + "so using D" |
| Bad list item dropped, the rest kept | labels and elements (config.rs:294-297; card.rs:207-216) | P: `leniently` per item, read_list fails as a whole (file_type.rs:658-672) | lenient read_list |
| Problems list | `Vec<String>` (config.rs:76) | Y and better: Diagnostic with line/column/path (diagnostic.rs:60-69) | the app formats the messages |
| Unreadable flag, defaults on broken TOML | config.rs:79-80,148-197 | P: Node::parse Err (node.rs:83) | app wrapper |
| BOM | config.rs:177 | Y: patch/mod.rs:32-48 | none |
| Unknown keys | options.rs:625-629; config.rs:216-218 | Y: with "did you mean" (file_type.rs:638-654) | none |
| Conflicting shortcuts turned off, `off` indexes | config.rs:222-246,346-367 | N (domain) | app pass after reading; path Seg::Index gives the index |
| Telemetry consent safety | config.rs:89-104,250-259 | N (domain) | app, checking diagnostic paths under `telemetry` |
| Cross-field check (fix_widths) | options.rs:587-594,635-641 | N | app post-check, or a derive `check = fn` hook |
| **Editing & saving** (AC/config/document.rs) ||||
| Shortcut list: Switch/ToggleLabel edits | 10-23,551-611 | Y: Tagged + list matching by LCS/kind (patch/list.rs:12-17) | none |
| Entries the form can't show kept read-only (Raw) | 21-22,337-349,490-537 | N: an item must read cleanly, ConfigFile::patch refuses files with errors and checks the result (files/mod.rs:82,90-93) | **patch over Value built from the file**, with opaque items |
| Elements kept as raw tables so bad ones stay editable | 28-34,269-335 | N (same cause) | same |
| Option edit keeps its comment | 238-258 | Y: Patcher (patch/mod.rs:1-5; trivia.rs:17) | none |
| Header comment, each shortcut's own comment | 148-183 | P: comments_above (trivia.rs:60-76) | test the `[[ ]]` case |
| Position renumbering | 193-237,448-484 | Y by design: text patch, so other tables don't move | none |
| CRLF preserved | 77,260-262 | N: normalize turns CRLF into LF and output stays LF (node.rs:53-59) | detect CRLF, put it back after the patch |
| add_label appends `[[label]]`, earlier bytes untouched, next id | 394-446 | P: the patcher appends list blocks, but refuses files with errors | lenient append, or keep in app |
| `element = []` vs missing | 291-297 | not checked | test |
| Default-equal keys left out (outside-click) | 567-573 | Y: minimal (patch/layout.rs:70-104) | none |
| Atomic save | config.rs:161-173 | N (lghub files are in memory only, files/mod.rs:1-2) | stays in app |
| **Editor model** (AC/settings/model.rs) ||||
| Dirty, unsaved_count, diff | 277-317 | N | `Value` diff → paths (small) |
| Revert | 413-418 | trivial | none |
| Refuse save if file changed on disk | 508-521 | Y and better: 3-way `rebase` (merge.rs:36-41) | offer merge, keep the overwrite prompt |
| Shown value: edit, else file if good, else default | 150-161 | P: needs per-field lenient read | lenient read gives this |
| **UI & docs** ||||
| sections(), Section, Field, Kind | options.rs:342-389,465-583 | P: Shape walk can build this | small adapter in app over Shape |
| Field::accepts / wants | options.rs:391-454 | P: read through Node::from_value (node.rs:93) | helper `check_field(path,value)` |
| Widgets per Kind, x-custom renderer | AU/options.rs:23-146; AU/shell.rs:228-235 | N (UI) | stays in app |
| docs/config.md table test | options.rs:645-678,916-938 | N | app keeps it, built over the adapter |
| **Other** ||||
| RuleSource `rule.<lang>` | AC/rules/mod.rs:24-28; document.rs:586-611 | P: Map needs a generic key kind plus an exactly-one rule | Map with a validator fn; check dotted-key patching |
| Template `text`, CEL compile | card.rs:295; config.rs:334-344 | N (domain) | custom FileType via parse_str |

## (a) Gaps, ranked by effort
1. **Patching files that contain invalid or unrepresentable items** (Raw shortcuts, bad elements, add_label on a file with problems): patch from the file's own Value, treat items that don't read as opaque and unchanged, and relax the read-back check to "no new errors". About 2-3 days.
2. **Derive macro** (struct, unit enum, tagged enum, attrs for range/kind/rename/group/icon/custom/wants/title; docs from `///`): about 2-3 days.
3. **Lenient read mode** (per-field default fallback with "so using D", per-item drop, never fails): about 1 day.
4. **Metadata on Field and TableShape** (title, doc, group, icon, custom, wants): about 0.5 day.
5. **De-lghub the port** (KeyKind becomes a validator fn, optional `version`, drop ProfileId, lghub_core and schemars): about 0.5 day.
6. **Spacing Values and UI recognition**, **field check helper**, **Value diff helper**: about 0.5 day.
7. **Case-insensitive Choice with canonical spelling**: about 2 hours.
8. **Str min length and pattern**: about 3 hours.
9. **Keep CRLF on patch**: about 2 hours.
10. **Write whole floats as integers**: about 1 hour.

## (b) Keep in the app
- Shortcut conflicts, check_keys and the `off` list: they depend on the key machine and the reverse modifier.
- Telemetry consent and looks_like_telemetry: a privacy policy, not a format rule.
- fix_widths and other cross-field resets: app semantics.
- CEL compile, Template parse, per-kind element ranges, label name uniqueness and id allocation: domain rules. They plug in through custom FileType/Values.
- Problem wording, `--check-config`, the tray text, docs/config.md generation: user-facing words.
- Settings widgets, the theme custom renderer, "Per side" UI, atomic save, reload that keeps the old shortcuts when the file is unreadable.

## (c) Not verified
- How lghub's patcher handles the header comment above the first `[[block]]`.
- How it writes an empty list of `[[tables]]` (`element = []`).
- Whether it patches dotted `rule.cel` inside a `[[shortcut]]` block (it refuses dotted keys in inline tables, patch/mod.rs:577).
- Whether the reader rejects duplicate ids.
- lghub's Color format.
- alt-tab-ui widgets other than options.rs and field.rs (cards.rs, appearance.rs, simple_view.rs).
- graphify wasn't on the Bash PATH (mise isn't either). I ran it by its full path for one query per repo, then used grep.
