# beals-gui slice 1: UI hints in beals-config

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-01-config-hints-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md).

## Intent

A settings page needs a few facts that a shape doesn't have: which fields are for experts, a number's unit and step,
other words to find a field by. They go where the labels are, so a settings struct stays the one description.

## What it adds

`Labels` gets one more field, `hints: Hints`:

| Hint | Derive | Means | JSON Schema |
|---|---|---|---|
| `advanced: bool` | `advanced` | shown only when the page is asked for advanced settings | `x-advanced: true` |
| `hidden: bool` | `hidden` | never on a page; still in the file, its schema and docs | `x-hidden: true` |
| `keywords: &'static [&'static str]` | `keywords("a", "b")` | other words that a search finds it by | `x-keywords: [..]` |
| `unit: Option<&'static str>` | `unit = "ms"` | shown after a number | `x-unit` |
| `step: Option<f64>` | `step = 0.05` | what one step of a number control adds | `x-step` |
| `placeholder: Option<&'static str>` | `placeholder = ".."` | shown in an empty input | `x-placeholder` |

- **For fields only.** A struct's or enum's own labels take none of them.
- **On a `flatten` field and a newtype's field**, `advanced` and `hidden` go on every field it brings, as a layout does. The
  other four are errors there: they are about one field.
- **Labels on a flattened field no longer touch its first field's hints.** They still replace its labels, as before.
- **Errors when compiling:** any hint on a `secret` field (it isn't in the shape); `step` or `unit` on a bool, `String` or
  `Vec`; a step that isn't a number above 0; `keywords` without a list.
- `file_struct!` takes no hints (it is to be deleted, see the follow-ups). Types that use it, such as PCPanel-rs's, get
  theirs from the GUI crate by path (slice 6).
- Which control draws a field is `custom`, as now. It is no hint.

## What breaks

- `Labels` no longer has `Eq` (a step is an `f64`). `PartialEq` stays.
- A `Labels { .. }` that names every field needs `..Labels::default()`. None of the three apps has one.

## Left out

- A title for each variant of a choice: `Shape::Choice` has only names and descriptions. The GUI makes "all_at_once" into
  "All at once". If an app needs its own words, that is a change of `Shape::Choice`.
- Showing a field only when another has some value. No app's page needs it in data; PCPanel-rs does it in code.

## Done when

The derive gives each hint, the errors above point at the attribute, the schema has the `x-` keys, a golden schema without
hints doesn't change, and the README has an example that runs as a doc test.
