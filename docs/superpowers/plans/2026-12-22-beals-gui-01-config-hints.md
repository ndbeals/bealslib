# beals-gui slice 1: UI hints in beals-config, plan

> For agentic workers: use superpowers:executing-plans, inline, with no subagent per task. Steps are checkboxes.

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-01-config-hints.md`. Spec:
[slice 1](../specs/2026-12-22-beals-gui-01-config-hints-design.md), part of
[beals-gui](../specs/2026-12-22-beals-gui-design.md).

**Goal:** `#[file(advanced, unit = "ms", ..)]` reaches `Field.labels.hints` and the JSON Schema.

**Files:** `crates/beals-config/src/{shape,schema,file_type}.rs`, `crates/beals-config-derive/src/lib.rs`,
`crates/beals-config/tests/{derive,labels,schema}.rs`, `crates/beals-config/README.md`. Line numbers are those of `39b3bec`.

## Limits

- Work and commit only in the worktree `beals-gui` (branch `feat/beals-gui`). The apps beside the repo are read-only.
- Don't push, install, elevate, open windows, run `live_*` tests or set their variables. One heavy command at a time.
- Committed files hold only relative paths and no personal details. Never `--no-verify`.
- Subjects are `type(scope): summary`; the body says why. End messages with the attribution lines your session gives.
- If something here is wrong or doesn't compile as written, fix it the smallest way and say so in your report.

## Task 0: the documents

- [ ] Copy `00-overview-spec.md`, `01-config-hints-spec.md` and `01-config-hints-plan.md` from the scratchpad's `slices/` to the
  final paths each names. Commit: `docs(specs): beals-gui, and its slice 1`.

## Task 1: `Hints` in the shape

- [ ] In `shape.rs` (`Labels`, line 342), drop `Eq` from its derives, add `pub hints: Hints` as the last field, and after it:

```rust
/// What a settings page needs to know of a field besides its shape and labels. Only data: nothing in this crate
/// draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hints {
    /// For people who know what they're doing: a page shows it only when asked for such fields.
    pub advanced: bool,
    /// Never on a page. It's still in the file, its schema and its docs.
    pub hidden: bool,
    /// Other words that a search finds it by.
    pub keywords: &'static [&'static str],
    /// What a number counts, such as `ms`.
    pub unit: Option<&'static str>,
    /// What one step of a number's control adds or takes away.
    pub step: Option<f64>,
    /// What an empty input shows.
    pub placeholder: Option<&'static str>,
}
```

- [ ] `schema.rs:422` destructures `Labels`: add `hints`, and after the loop over `texts`:

```rust
    for (key, on) in [("x-advanced", hints.advanced), ("x-hidden", hints.hidden)] {
        if on {
            schema.insert(key.into(), json!(true));
        }
    }
    if !hints.keywords.is_empty() {
        schema.insert("x-keywords".into(), json!(hints.keywords));
    }
    if let Some(step) = hints.step {
        schema.insert("x-step".into(), json!(step));
    }
```

  `unit` and `placeholder` go in `texts` as `("x-unit", hints.unit)` and `("x-placeholder", hints.placeholder)`. Name the new
  keys in the module doc (line 5).
- [ ] `file_type.rs:339-341` (`file_struct!`) replaces the first field's labels. Keep its hints:

```rust
                    $(if let Some(first) = out.get_mut(before) {
                        let hints = ::std::mem::take(&mut first.labels.hints);
                        first.labels = $crate::file_struct!(@labels $($label: $value),*);
                        first.labels.hints = hints;
                    })?
```

- [ ] `tests/derive.rs:1280` and `:1322` build a full `Labels`: add `..Labels::default()`.
- [ ] The derive's `labels()` (`beals-config-derive/src/lib.rs:394`) also builds one: add
  `hints: ::beals_config::Hints::default(),`.
- [ ] `mise exec -- cargo nextest run -p beals-config -p beals-config-derive --all-features` passes: nothing has hints yet,
  and `schema_is_current` proves the schema is the same. Don't commit yet; the type is only useful with Task 2.

## Task 2: the derive

- [ ] **Tests first.** In `tests/derive.rs`, a new module after `mod newtype`:

```rust
mod hints {
    use beals_config::{Field, FileFields, FileType, Hints};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Timing {
        /// How long.
        #[file(unit = "ms", step = 5, keywords("wait", "pause"))]
        pub delay: u32,
        /// How see-through.
        #[file(advanced, step = 0.05, range = 0.0..=1.0)]
        pub opacity: f32,
        /// What it's called.
        #[file(placeholder = "Untitled")]
        pub name: String,
        /// Kept for the program.
        #[file(hidden)]
        pub seen: bool,
        /// Nothing special.
        pub plain: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Outer {
        #[file(flatten, advanced, title = "Timing")]
        pub timing: Timing,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Newtype(#[file(hidden)] pub Timing);

    fn hints(fields: &[Field], name: &str) -> Hints {
        let field = fields.iter().find(|field| field.name == name);
        field.expect("the field").labels.hints.clone()
    }

    #[test]
    fn a_field_has_the_hints_it_was_given() {
        let fields = Timing::fields();
        let delay = Hints {
            unit: Some("ms"),
            step: Some(5.0),
            keywords: &["wait", "pause"],
            ..Hints::default()
        };
        assert_eq!(hints(&fields, "delay"), delay);
        let opacity = Hints {
            advanced: true,
            step: Some(0.05),
            ..Hints::default()
        };
        assert_eq!(hints(&fields, "opacity"), opacity);
        assert_eq!(hints(&fields, "name").placeholder, Some("Untitled"));
        assert!(hints(&fields, "seen").hidden);
        assert_eq!(hints(&fields, "plain"), Hints::default());
    }

    #[test]
    fn a_flattened_field_gives_every_field_its_hints_and_keeps_theirs() {
        let fields = Outer::fields();
        assert!(fields.iter().all(|field| field.labels.hints.advanced));
        // The title replaces the first field's labels, not its hints.
        assert_eq!(fields[0].labels.title.as_deref(), Some("Timing"));
        assert_eq!(hints(&fields, "delay").unit, Some("ms"));
        assert!(Newtype::fields().iter().all(|field| field.labels.hints.hidden));
    }
}
```

  In `beals-config-derive/src/lib.rs`, add to the list in `other_mistakes_are_errors_at_them` (line 1589 on) these pairs of
  input and the text the error points at:

```rust
            ("struct S { #[file(step = 0)] a: u8 }", "0"),
            ("struct S { #[file(step = \"1\")] a: u8 }", "\"1\""),
            ("struct S { #[file(step = 1)] a: String }", "1"),
            ("struct S { #[file(unit = \"ms\")] a: bool }", "\"ms\""),
            ("struct S { #[file(unit = \"ms\")] a: Option<String> }", "\"ms\""),
            ("struct S { #[file(keywords = \"x\")] a: u8 }", "keywords"),
            ("struct S { #[file(flatten, unit = \"ms\")] a: T }", "\"ms\""),
            ("struct S(#[file(placeholder = \"x\")] T);", "\"x\""),
            ("struct S { #[file(secret = \"there\", advanced)] a: u8 }", "a"),
```

- [ ] `tests/derive.rs` doesn't compile ("Unknown field"). The list's pairs pass already, as that error points at the same
  text, so they prove something only once the attributes exist. Then, in the derive:
  - `FieldOpts` (line 166) gets `advanced: Flag`, `hidden: Flag`, `keywords: Option<Words>`, `unit: Option<LitStr>`,
    `step: Option<SpannedValue<Step>>`, `placeholder: Option<LitStr>`. They go straight in it, because darling takes only
    one `flatten` and `labels` has it.
  - Beside `Ignored` (line 239):

```rust
/// `keywords("word", ..)`.
struct Words(Vec<LitStr>);

impl FromMeta for Words {
    fn from_meta(item: &Meta) -> Result<Self> {
        let Meta::List(list) = item else {
            return Err(Error::custom("write `keywords(\"word\", ..)`").with_span(item));
        };
        let words = list.parse_args_with(Punctuated::<LitStr, Token![,]>::parse_terminated)?;
        Ok(Words(words.into_iter().collect()))
    }
}

/// A number above 0, with or without a decimal point.
struct Step(f64);

impl FromMeta for Step {
    fn from_value(value: &Lit) -> Result<Self> {
        let number = match value {
            Lit::Int(number) => number.base10_parse().ok(),
            Lit::Float(number) => number.base10_parse().ok(),
            _ => None,
        };
        number
            .filter(|number: &f64| number.is_finite() && *number > 0.0)
            .map(Step)
            .ok_or_else(|| Error::custom("a step is a number above 0").with_span(value))
    }
}
```

  - `FieldPlan` gets `hints: TokenStream`, the statements that set them, made in `plan_field` next to the layouts:

```rust
    let hints = hints(field, flatten, inner.unwrap_or(&field.ty), &ident, &mut errors);
```

```rust
/// Statements that put the field's hints in `__hints`; empty without any. Reports those that can't fit.
fn hints(
    field: &FieldOpts,
    flatten: bool,
    ty: &Type,
    ident: &Ident,
    errors: &mut darling::error::Accumulator,
) -> TokenStream {
    let step = field.step.as_ref();
    let words = field.keywords.as_ref().map(|Words(words)| words);
    let numeric = [
        ("unit", field.unit.as_ref().map(LitStr::span)),
        ("step", step.map(SpannedValue::span)),
    ];
    let of_one_field = [
        ("placeholder", field.placeholder.as_ref().map(LitStr::span)),
        ("keywords", words.map(|words| words.first().map_or(ident.span(), LitStr::span))),
    ];
    if flatten {
        for (name, span) in numeric.into_iter().chain(of_one_field) {
            if let Some(span) = span {
                let message = format!(
                    "`{name}` is for one field: set it in the flattened type (`advanced` and `hidden` can go here)"
                );
                errors.push(Error::custom(message).with_span(&span));
            }
        }
    } else if let Some(known @ ("a bool" | "text" | "a list")) = known_shape(ty) {
        for (name, span) in numeric {
            if let Some(span) = span {
                let message = format!("`{name}` is for a number, and this field is {known}");
                errors.push(Error::custom(message).with_span(&span));
            }
        }
    }
    let mut set = TokenStream::new();
    if field.advanced.is_present() {
        set.extend(quote!(__hints.advanced = true;));
    }
    if field.hidden.is_present() {
        set.extend(quote!(__hints.hidden = true;));
    }
    if let Some(words) = words {
        set.extend(quote!(__hints.keywords = &[#(#words),*];));
    }
    for (name, text) in [("unit", &field.unit), ("placeholder", &field.placeholder)] {
        if let Some(text) = text {
            let name = format_ident!("{name}");
            set.extend(quote!(__hints.#name = ::std::option::Option::Some(#text);));
        }
    }
    if let Some(Step(step)) = step.map(|step| &**step) {
        set.extend(quote!(__hints.step = ::std::option::Option::Some(#step);));
    }
    if field.secret.is_some() && !set.is_empty() {
        let message = "a `secret` isn't in the file, so a settings page can't show it: it has no hints";
        errors.push(Error::custom(message).with_span(ident));
    }
    set
}
```

  - `describe` (line 867). A field's labels must keep the hints of the field they go on, and the hints go on every field
    that this one described (one, unless it is flattened):

```rust
        // A flattened field's labels go on its first field; a secret has none.
        let labels = plan.labels.as_ref().map(|labels| {
            quote!(if let ::std::option::Option::Some(first) = __out.get_mut(__before) {
                let __hints = ::std::mem::take(&mut first.labels.hints);
                first.labels = #labels;
                first.labels.hints = __hints;
            })
        });
        let set = &plan.hints;
        let hints = (!set.is_empty()).then(|| {
            quote!(for field in &mut __out[__before..] {
                let __hints = &mut field.labels.hints;
                #set
            })
        });
```

    `#before` is also needed when `hints` is `Some`, and `#hints` goes after `#labels`.
  - The derive's doc comment: after "and the labels, as on a struct" in the field list, say
    `advanced`, `hidden`, `keywords("..", ..)`, `unit = ".."`, `step = n` and `placeholder = ".."` (see `Hints`), and that on a
    flattened field only the first two are allowed and go on each of its fields. Under "On a newtype", its field takes
    those two as well.
- [ ] The new tests pass, and so does everything else in the two crates (command in Task 1). If a `compile_fail` snapshot
  changed, rerun with `TRYBUILD=overwrite` and read the diff: only a list of known attribute names may change.
- [ ] Schema test, in `tests/schema.rs`:

```rust
#[test]
fn hints_are_x_keywords_in_the_schema() {
    #[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
    struct Hinted {
        /// How long.
        #[file(advanced, unit = "ms", step = 0.5, placeholder = "none", keywords("wait"))]
        delay: f32,
        /// Not shown.
        #[file(hidden)]
        seen: bool,
        /// Plain.
        plain: bool,
    }
    let schema = schema_for::<Hinted>().to_value();
    let properties = &schema["$defs"]["Hinted"]["properties"];
    let delay = &properties["delay"];
    assert_eq!(delay["x-advanced"], json!(true));
    assert_eq!(delay["x-unit"], json!("ms"));
    assert_eq!(delay["x-step"], json!(0.5));
    assert_eq!(delay["x-placeholder"], json!("none"));
    assert_eq!(delay["x-keywords"], json!(["wait"]));
    assert_eq!(properties["seen"]["x-hidden"], json!(true));
    let plain = properties["plain"].as_object().expect("an object");
    assert!(plain.keys().all(|key| !key.starts_with("x-")), "{plain:?}");
}
```

- [ ] `file_struct!` keeps the hints too. In `tests/labels.rs`:

```rust
#[test]
fn labels_on_a_flattened_field_keep_its_first_fields_hints() {
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Hinted {
        /// How long.
        #[file(unit = "ms")]
        delay: u32,
    }
    #[derive(Clone, Debug, Default, PartialEq)]
    #[cfg_attr(feature = "json-schema", derive(JsonSchema))]
    struct Host {
        /// Its timing.
        hinted: Hinted,
    }
    file_struct!(Host, default = Host::default(), { hinted: flatten labels = { title: "Timing" } });
    let labels = &fields::<Host>()[0].labels;
    assert_eq!(labels.title.as_deref(), Some("Timing"));
    assert_eq!(labels.hints.unit, Some("ms"));
}
```

- [ ] README: a section "What a settings page shows" before "## A JSON Schema", with the labels (`title`, `group`, `icon`,
  `custom`, `wants`) and the hints in one table, what `flatten` does with each, and an example that ends in an assert
  on `Settings::fields()` (needs `use beals_config::FileFields`). Say that nothing in this crate draws.
- [ ] Follow-ups: create `docs/superpowers/plans/2026-12-22-beals-gui-followups.md`, headed "beals-gui follow-ups", with a
  section "What an app notices" that has the two points of the spec's "What breaks".
- [ ] Check, one at a time:
  - `mise exec -- cargo nextest run -p beals-config -p beals-config-derive --all-features`
  - `mise exec -- cargo nextest run -p beals-config -p beals-config-derive`
  - `mise exec -- cargo test -q -p beals-config --all-features --doc`
  - `mise exec -- cargo clippy -p beals-config -p beals-config-derive --all-targets --all-features -- -D warnings`
  - `mise run fmt`, then `git diff --stat` shows only the files listed above.
- [ ] Commit: `feat(beals-config): hints for a settings page`. Body: a page needs to know what is for experts, a number's
  unit and step, and what to search by; kept beside the labels so that a struct stays the only description.

## Report

Tell @gui-planner: the commits, anything built differently from this plan, and what you learned about the derive that later
slices should know. Keep it short.
