//! Random files survive being created, read back and patched into each other. They're made from
//! the files' shapes, so every setting is tested.

mod common;

use beals_config::testing::proptest::collection::vec;
use beals_config::testing::proptest::prelude::*;
use beals_config::testing::proptest::sample::select;
use beals_config::testing::proptest::strategy::ValueTree;
use beals_config::testing::proptest::test_runner::TestRunner;
use beals_config::testing::{RandomFiles, check_round_trip, config};
use beals_config::{
    ConfigFile, Field, FileType, Labels, Layout, Presence, Shape, StrCheck, StrRule, TableShape,
    Value, normalize,
};
use common::{ProfileFile, SettingsFile, Step, shortcuts, unit};

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

fn one(key: &str, value: Value) -> Value {
    Value::Table(vec![(key.to_owned(), value)])
}

/// The rules that the shapes of these files can't say.
fn make() -> RandomFiles {
    RandomFiles::new()
        // Macro names, buttons and DPI stages.
        .texts(["burst", "Reload burst", "g1", "g4", "g16", "1", "2", "255"])
        .named("Lighting", |_| lighting())
        .named("ButtonAction", |_| button())
        .named("Step", |_| step())
        .named("MacroDef", macro_def)
}

/// `effect` decides whether there's an `rgb`.
fn lighting() -> impl Strategy<Value = Value> {
    let table = |entries: &[(&str, Value)]| {
        let entry = |(key, value): &(&str, Value)| ((*key).to_owned(), value.clone());
        Value::Table(entries.iter().map(entry).collect())
    };
    let int = |n: i64| Value::Int(n);
    let off = table(&[("effect", text("off"))]);
    // Brightness is left out, or 100 (read the same, written without it), or less.
    let fixed = ("#[0-9a-f]{6}", proptest_option()).prop_map(move |(rgb, brightness)| {
        let mut entries = vec![("effect", text("fixed")), ("rgb", Value::Str(rgb))];
        entries.extend(brightness.map(|b| ("brightness", int(b))));
        table(&entries)
    });
    let timing = || (500..=20_000i64, 1..=100i64);
    let cycle = timing().prop_map(move |(period, brightness)| {
        table(&[
            ("effect", text("cycle")),
            ("period_ms", int(period)),
            ("brightness", int(brightness)),
        ])
    });
    let breathing = ("#[0-9a-f]{6}", timing()).prop_map(move |(rgb, (period, brightness))| {
        table(&[
            ("effect", text("breathing")),
            ("rgb", Value::Str(rgb)),
            ("period_ms", int(period)),
            ("brightness", int(brightness)),
        ])
    });
    prop_oneof![Just(off), fixed, cycle, breathing]
}

fn proptest_option() -> impl Strategy<Value = Option<i64>> {
    beals_config::testing::proptest::option::of(1..=100i64)
}

/// A button is a word, or a table with one key whose value must read.
fn button() -> impl Strategy<Value = Value> {
    let actions = [
        ("mouse", "back"),
        ("key", "ctrl+c"),
        ("media", "play_pause"),
        ("dpi", "cycle"),
        ("profile", "previous"),
        ("profile", "a1"),
        ("macro", "a1"),
        ("stop", "a2"),
        ("tilt", "right"),
    ];
    let actions = actions.map(|(key, value)| one(key, text(value)));
    let mut all = vec![text("off"), one("gshift", Value::Bool(true))];
    all.extend(actions);
    select(all)
}

fn step() -> impl Strategy<Value = Value> {
    let steps = vec![
        one("tap", text("a")),
        one("down", text("ctrl+shift+escape")),
        one("up", text("w")),
        one("wait", Value::Int(50)),
        one("click", text("middle")),
        one("media", text("mute")),
    ];
    prop_oneof![
        select(steps),
        any::<String>().prop_map(|typed| one("text", Value::Str(typed)))
    ]
}

/// `kind` decides which lists there are.
fn macro_def(files: &RandomFiles) -> impl Strategy<Value = Value> + use<> {
    let steps = files.value(&Vec::<Step>::shape());
    let entry = |key: &str, value: Value| (key.to_owned(), value);
    let simple = (select(vec!["once", "while_held", "toggle"]), steps.clone());
    let simple = simple.prop_map(move |(name, steps)| {
        Value::Table(vec![entry("kind", text(name)), entry("steps", steps)])
    });
    let sequence = vec(steps, 3).prop_map(move |lists| {
        let names = ["press", "hold", "release"].into_iter();
        let mut entries = vec![entry("kind", text("sequence"))];
        entries.extend(names.zip(lists).map(|(name, steps)| entry(name, steps)));
        Value::Table(entries)
    });
    prop_oneof![simple, sequence]
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn profile_files(a in make().files::<ProfileFile>(), b in make().files::<ProfileFile>()) {
        check_round_trip(&a, &b)?;
    }

    #[test]
    fn settings_files(a in make().files::<SettingsFile>(), b in make().files::<SettingsFile>()) {
        check_round_trip(&a, &b)?;
    }
}

/// A panel's files: lists with ids, maps with keys and an order of their own, a fixed pair, and actions that are one of
/// many tables.
fn make_panel() -> RandomFiles {
    RandomFiles::new()
        .texts(["k1", "k2", "s1", "l1", "logo", "root.gap", "bar.fill"])
        // Neither may be above the other.
        .field("trim", |_| {
            let pair = (0..=100i64, 0..=100i64);
            pair.prop_map(|(a, b)| Value::List(vec![Value::Int(a.min(b)), Value::Int(a.max(b))]))
        })
}

/// Gives each look a name of its own in the file. One that is only there by its `[[overlay.looks.a1.element]]` can't be
/// saved without elements (`PatchError::Mismatch`): see the follow-ups of beals-config.
fn with_named_looks(mut settings: Value) -> Value {
    fn get<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Value> {
        let Value::Table(entries) = value else {
            return None;
        };
        let found = entries.iter_mut().find(|(name, _)| name == key);
        found.map(|(_, value)| value)
    }
    let looks = get(&mut settings, "overlay").and_then(|overlay| get(overlay, "looks"));
    if let Some(Value::Table(looks)) = looks {
        for (id, look) in looks {
            let Value::Table(entries) = look else {
                continue;
            };
            entries.retain(|(key, _)| key != "name");
            entries.push(("name".to_owned(), text(id)));
        }
    }
    settings
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn panel_files(
        a in make_panel().files::<unit::DeviceFile>(),
        b in make_panel().files::<unit::DeviceFile>(),
    ) {
        check_round_trip(&a, &b)?;
    }

    #[test]
    fn panel_settings(
        a in make_panel().files_with::<unit::SettingsFile>(with_named_looks),
        b in make_panel().files_with::<unit::SettingsFile>(with_named_looks),
    ) {
        check_round_trip(&a, &b)?;
    }

    #[test]
    fn shortcut_settings(
        a in RandomFiles::new().files::<shortcuts::Settings>(),
        b in RandomFiles::new().files::<shortcuts::Settings>(),
    ) {
        check_round_trip(&a, &b)?;
    }
}

/// What the tests above rest on: every text given turns up, and two files have keys in common.
#[test]
fn the_random_files_use_every_text() {
    let mut runner = TestRunner::deterministic();
    let files = make().files::<ProfileFile>();
    let mut texts = String::new();
    let mut shared = 0;
    let mut last = Vec::new();
    for _ in 0..300 {
        let file = files.new_tree(&mut runner).unwrap().current();
        let names: Vec<String> = file.0.macros.keys().cloned().collect();
        shared += usize::from(names.iter().any(|name| last.contains(name)));
        last = names;
        texts += &file.patch("").unwrap();
    }
    for text in ["\"Reload burst\"", "burst", "g16", "255 = ", "a3"] {
        assert!(texts.contains(text), "{text}");
    }
    assert!(shared > 50, "{shared}");
}

#[test]
#[should_panic(expected = "use a lower-case letter")]
fn a_rule_that_no_text_fits_says_so() {
    let valid = |text: &str| text == "z!";
    let rule = "use a lower-case letter and an exclamation mark";
    let shape = Shape::Str(StrRule::checked(StrCheck { valid, rule }));
    // With one that fits, it's used.
    let mut runner = TestRunner::deterministic();
    let value = RandomFiles::new().texts(["no", "z!"]).value(&shape);
    let value = value.new_tree(&mut runner).unwrap().current();
    assert_eq!(value, text("z!"));
    let _ = RandomFiles::new().texts(["no"]).value(&shape);
}

/// A shape that contains itself ends.
#[test]
fn a_shape_that_contains_itself_has_an_end() {
    fn menu() -> Shape {
        let field = |name, shape| Field {
            name,
            doc: String::new(),
            shape,
            presence: Presence::Optional,
            labels: Labels::default(),
            layout: Layout::Auto,
        };
        let items = Shape::List {
            item: Box::new(Shape::Named("Menu", menu)),
            id_key: None,
            kind_key: None,
            fixed: false,
            shipped: None,
            variants: None,
        };
        Shape::Table(TableShape {
            fields: vec![
                field("items", items),
                field("next", Shape::Named("Menu", menu)),
            ],
            ..TableShape::default()
        })
    }
    fn depth(value: &Value) -> usize {
        match value {
            Value::Table(entries) => 1 + entries.iter().map(|(_, v)| depth(v)).max().unwrap_or(0),
            Value::List(items) => items.iter().map(depth).max().unwrap_or(0),
            _ => 0,
        }
    }
    let mut runner = TestRunner::deterministic();
    let menus = RandomFiles::new().levels(5).value(&menu());
    let mut make = || depth(&menus.new_tree(&mut runner).unwrap().current());
    let deepest = (0..200).map(|_| make()).max();
    assert!((3..=7).contains(&deepest.unwrap()), "{deepest:?}");
}

/// The fixture, with every kind of button, step and macro, reads and patches back to itself.
#[test]
fn the_fixture_round_trips() {
    let text = normalize(include_str!("fixtures/profile.toml"));
    let file = ProfileFile::read(&text)
        .unwrap_or_else(|d| panic!("{d:#?}"))
        .value;
    assert_eq!(file.patch(&text).unwrap(), text);
}
