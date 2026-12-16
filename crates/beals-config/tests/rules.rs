//! Small value rules: case-insensitive choices, text rules, `Sides`, line endings and whole floats.

#[cfg(any(feature = "regex", feature = "regress"))]
use beals_config::{Dialect, Pattern};
use beals_config::{
    FileType, KeyPath, Node, ReadCx, Severity, Shape, Sides, SidesIn, StrCheck, StrRule, Value,
    check_field, file_struct, patch, read_choice, read_choice_ignoring_case,
};
#[cfg(feature = "json-schema")]
use schemars::JsonSchema;

// ---- Choices ----

/// The node of `key` in a one-line file.
fn node_of(text: &str) -> Node {
    let Node {
        kind: beals_config::NodeKind::Table(mut entries),
        ..
    } = Node::parse(text).unwrap()
    else {
        panic!("not a table");
    };
    entries.remove(0).1
}

const KEYS: [(&str, u8); 2] = [("Esc", 1), ("Enter", 2)];

#[test]
fn choices_read_in_any_case_give_the_canonical_spelling() {
    let node = node_of("key = \"ESC\"\n");
    let mut cx = ReadCx::new();
    assert_eq!(read_choice_ignoring_case(&node, &mut cx, KEYS), Some(1));
    assert_eq!(cx.into_diagnostics(""), []);

    let mut cx = ReadCx::new();
    assert_eq!(read_choice(&node, &mut cx, KEYS), None);
    let diagnostics = cx.into_diagnostics("key = \"ESC\"\n");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, Severity::Error);
    assert!(!diagnostics[0].message.contains("ESC"));
}

#[test]
fn an_exact_choice_beats_one_in_another_case() {
    let node = node_of("key = \"b\"\n");
    let mut cx = ReadCx::new();
    let choices = [("B", 1), ("b", 2)];
    assert_eq!(read_choice_ignoring_case(&node, &mut cx, choices), Some(2));
}

#[test]
fn choices_are_checked_in_the_case_their_shape_says() {
    let choices = vec![("Esc", String::new()), ("Enter", String::new())];
    let shape = |ignore_case| Shape::Choice {
        choices: choices.clone(),
        ignore_case,
    };
    let check = |shape: &Shape, text: &str| {
        check_field(shape, &KeyPath::default(), &Value::Str(text.into()))
    };
    assert!(check(&shape(true), "ESC").is_ok());
    assert!(check(&shape(true), "Tab").is_err());
    assert!(check(&shape(false), "ESC").is_err());
    assert!(check(&shape(false), "Esc").is_ok());
}

// ---- Text ----

fn text_problem(rule: &StrRule, text: &str) -> Option<String> {
    let shape = Shape::Str(rule.clone());
    let found = check_field(&shape, &KeyPath::default(), &Value::Str(text.into()));
    found.err().map(|found| {
        assert_eq!(found.len(), 1);
        found[0].message.clone()
    })
}

#[test]
fn text_must_have_its_minimum_length_after_trimming() {
    let rule = StrRule {
        min_len: 1,
        ..StrRule::ANY
    };
    assert!(text_problem(&rule, "  ").is_some());
    assert!(text_problem(&rule, "").is_some());
    assert_eq!(text_problem(&rule, " a "), None);
}

#[test]
fn hex_colors() {
    let rule = StrRule::checked(StrCheck::HEX_COLOR);
    assert_eq!(text_problem(&rule, "#ff8800"), None);
    assert_eq!(
        text_problem(&rule, "#ff88").as_deref(),
        Some(StrCheck::HEX_COLOR.rule)
    );
}

#[cfg(any(feature = "regex", feature = "regress"))]
fn pattern_rule(source: &'static str, dialect: Dialect) -> StrRule {
    StrRule {
        pattern: Some(Pattern {
            source,
            dialect,
            rule: "use # and six hex digits",
        }),
        ..StrRule::ANY
    }
}

#[cfg(any(feature = "regex", feature = "regress"))]
#[track_caller]
fn assert_hex_pattern(dialect: Dialect) {
    let rule = pattern_rule("^#[0-9a-fA-F]{6}$", dialect);
    assert_eq!(text_problem(&rule, "#FF8800"), None);
    assert_eq!(
        text_problem(&rule, "#ff88").as_deref(),
        Some("use # and six hex digits")
    );
}

#[cfg(feature = "regex")]
#[test]
fn a_rust_pattern() {
    assert_hex_pattern(Dialect::Rust);
}

#[cfg(feature = "regress")]
#[test]
fn an_ecma_pattern() {
    assert_hex_pattern(Dialect::Ecma);
}

#[cfg(all(feature = "regex", feature = "regress"))]
#[test]
fn the_dialects_differ_on_digits() {
    let arabic_indic_three = "\u{663}";
    let rust = pattern_rule(r"\d+", Dialect::Rust);
    let ecma = pattern_rule(r"\d+", Dialect::Ecma);
    assert_eq!(text_problem(&rust, arabic_indic_three), None);
    assert!(text_problem(&ecma, arabic_indic_three).is_some());
    assert_eq!(text_problem(&ecma, "42"), None);
}

#[cfg(feature = "regex")]
#[test]
fn a_check_and_a_pattern_both_have_to_pass() {
    let mut rule = pattern_rule("^#f", Dialect::Rust);
    rule.check = Some(StrCheck::HEX_COLOR);
    assert_eq!(text_problem(&rule, "#ff8800"), None);
    assert_eq!(
        text_problem(&rule, "#ee8800").as_deref(),
        Some("use # and six hex digits")
    );
    assert_eq!(
        text_problem(&rule, "#ff88").as_deref(),
        Some(StrCheck::HEX_COLOR.rule)
    );
}

#[test]
fn a_rule_is_a_field_s_values() {
    let rule = StrRule {
        min_len: 2,
        ..StrRule::ANY
    };
    let read = |text: &str| {
        let mut cx = ReadCx::new();
        let value = beals_config::Values::read(&rule, &node_of(text), &mut cx);
        (value, cx.into_diagnostics(text).len())
    };
    assert_eq!(read("a = \"ab\"\n"), (Some("ab".to_owned()), 0));
    assert_eq!(read("a = \" b \"\n"), (None, 1));
}

// ---- Sides, whole floats and line endings ----

/// A widget with a number, a number or sides, and some text.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Widget {
    /// Its name.
    name: String,
    /// Its size.
    size: f32,
    /// The space around it.
    gap: Sides,
}

file_struct!(Widget, default = Widget {
    name: String::new(),
    size: 1.0,
    gap: Sides::All(0.0),
}, {
    name,
    size in 0.0..=100.0,
    gap in SidesIn { keys: &["left", "right", "top", "bottom"], range: 0.0..=50.0 },
});

fn read_widget(text: &str) -> Result<Widget, Vec<String>> {
    let node = Node::parse(text).unwrap();
    let mut cx = ReadCx::new();
    let widget = Widget::from_node(&node, &mut cx);
    let messages = cx.into_diagnostics(text).into_iter().map(|d| d.message);
    widget.ok_or_else(|| messages.collect())
}

fn gap(text: &str) -> Result<Sides, Vec<String>> {
    read_widget(text).map(|widget| widget.gap)
}

#[test]
fn sides_are_a_number_or_a_table_of_them() {
    assert_eq!(gap("gap = 8\n"), Ok(Sides::All(8.0)));
    assert_eq!(gap("gap = 0.5\n"), Ok(Sides::All(0.5)));
    assert_eq!(
        gap("gap = { left = 2, top = 4.5 }\n"),
        Ok(Sides::Each(vec![("left".into(), 2.0), ("top".into(), 4.5)]))
    );
    assert_eq!(gap("size = 3\n"), Ok(Sides::All(0.0)));
}

#[test]
fn sides_outside_what_is_allowed_are_errors() {
    for text in [
        "gap = { middle = 1 }\n",
        "gap = { left = 999 }\n",
        "gap = 999\n",
        "gap = -1\n",
        "gap = \"8\"\n",
        "gap = { left = \"2\" }\n",
    ] {
        let found = gap(text).unwrap_err();
        assert!(!found.is_empty(), "{text}");
        assert!(
            found
                .iter()
                .all(|m| !m.contains("999") && !m.contains("middle")),
            "{found:?}"
        );
    }
}

#[test]
fn the_shape_of_sides_checks_values_too() {
    let shape = Widget::shape();
    let check = |gap: Value| {
        let value = Value::Table(vec![("gap".to_owned(), gap)]);
        check_field(&shape, &KeyPath::default(), &value)
    };
    assert!(check(Value::Float(8.0)).is_ok());
    assert!(check(Value::Int(8)).is_ok());
    assert!(check(Value::Table(vec![("left".into(), Value::Float(2.0))])).is_ok());
    assert!(check(Value::Table(vec![("middle".into(), Value::Float(2.0))])).is_err());
    assert!(check(Value::Table(vec![("left".into(), Value::Float(99.0))])).is_err());
    assert!(check(Value::Float(99.0)).is_err());
}

/// The text after changing `from` to `to`.
fn patched(text: &str, change: impl FnOnce(&mut Widget)) -> String {
    let old = read_widget(text).unwrap();
    let mut new = old.clone();
    change(&mut new);
    patch(text, &old.to_value(), &new.to_value(), &Widget::shape()).unwrap()
}

#[test]
fn whole_float_written_as_integer() {
    let text = "size = 12.5\n";
    let out = patched(text, |w| w.size = 48.0);
    assert_eq!(out, "size = 48\n");
    assert_eq!(read_widget(&out).unwrap().size, 48.0);
    assert_eq!(patched(text, |w| w.size = 48.5), "size = 48.5\n");
    // A new key, and sides that become one number.
    assert_eq!(
        patched("name = \"a\"\n", |w| w.size = 7.0),
        "name = \"a\"\nsize = 7\n"
    );
    assert_eq!(
        patched("gap = { left = 2 }\n", |w| w.gap = Sides::All(8.0)),
        "gap = 8\n"
    );
    assert_eq!(
        patched("gap = 8\n", |w| w.gap =
            Sides::Each(vec![("top".into(), 4.0)])),
        "gap = { top = 4 }\n"
    );
}

const MULTI_LINE: &str = "name = \"\"\"\none\ntwo\n\"\"\"\n# kept\nsize = 3\n";

#[test]
fn crlf_stays_crlf() {
    let crlf = MULTI_LINE.replace('\n', "\r\n");
    let out = patched(&crlf, |w| w.size = 4.0);
    assert_eq!(
        out,
        MULTI_LINE
            .replace("size = 3", "size = 4")
            .replace('\n', "\r\n")
    );
    assert!(!out.replace("\r\n", "").contains('\n'));
    // A new multi-line string too.
    let out = patched(&crlf, |w| w.name = "a\nb".into());
    assert!(!out.replace("\r\n", "").contains('\n'), "{out:?}");
    assert_eq!(read_widget(&out).unwrap().name, "a\nb");
    // LF stays LF.
    assert_eq!(
        patched(MULTI_LINE, |w| w.size = 4.0),
        MULTI_LINE.replace("size = 3", "size = 4")
    );
}

#[test]
fn bom_stays() {
    let with_mark = format!("\u{feff}{MULTI_LINE}");
    let out = patched(&with_mark, |w| w.size = 4.0);
    assert_eq!(out, with_mark.replace("size = 3", "size = 4"));
    let crlf = with_mark.replace('\n', "\r\n");
    let out = patched(&crlf, |w| w.size = 4.0);
    assert_eq!(out, crlf.replace("size = 3", "size = 4"));
}
