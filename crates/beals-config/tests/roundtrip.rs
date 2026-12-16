//! Random files survive being created, read back and patched into each other. They're made from
//! the files' shapes, so every setting is tested.

use std::fmt::Debug;

mod common;

use beals_config::{
    ConfigFile, FileType, KeyRule, Node, Presence, ReadCx, Shape, StrCheck, StrRule, TableShape,
    Value, normalize,
};
use common::{BUTTON, MACRO_NAME, ProfileFile, STAGE, SettingsFile, Step};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

/// What the values depend on. Optional fields and map entries are there 60% of the time, so that
/// the settings deep in a mouse's table show up often.
#[derive(Copy, Clone)]
struct Make {
    /// How many more levels of lists and maps there can be, for a shape that can contain itself.
    levels: u32,
}

fn names(prefix: char, count: u8) -> Vec<String> {
    (1..=count).map(|n| format!("{prefix}{n}")).collect()
}

fn text() -> BoxedStrategy<String> {
    let characters = select(vec![
        'a', 'Z', '0', ' ', '\t', '\'', '"', '\\', '\r', '\n', '#', '=', ',', '[', '}', '@', 'é',
        'ゲ', '🎮', '\u{7f}', '\u{0}',
    ]);
    let characters = vec(characters, 0..6).prop_map(|text| text.into_iter().collect());
    prop_oneof![characters, "[a-z]{1,4}"].boxed()
}

impl Make {
    fn inside(self) -> Make {
        Make {
            levels: self.levels.saturating_sub(1),
        }
    }

    fn string(self, rule: &StrRule) -> BoxedStrategy<String> {
        match rule.check.map(|check| check.rule) {
            None => text(),
            Some(rule) if rule == StrCheck::ID.rule => "[a-z0-9_-]{1,3}"
                .prop_filter("a valid id", |id| (StrCheck::ID.valid)(id))
                .boxed(),
            Some(rule) if rule == StrCheck::HEX_COLOR.rule => "#[0-9a-f]{6}".boxed(),
            Some(rule) => panic!("no strings for {rule:?}"),
        }
    }

    fn value(self, shape: &Shape) -> BoxedStrategy<Value> {
        match shape {
            Shape::Bool => any::<bool>().prop_map(Value::Bool).boxed(),
            Shape::Int(range) => range.clone().prop_map(Value::Int).boxed(),
            Shape::Float(range) => {
                // A huge number is hundreds of digits long, which would make its list too long for
                // one line (see `MAKE`).
                let (min, max) = range.clone().into_inner();
                let (min, max) = (min.max(-1e9), max.min(1e9));
                let value = (0..=100u8).prop_map(move |n| min + (max - min) * f64::from(n) / 100.0);
                value.prop_map(Value::Float).boxed()
            }
            Shape::Str(rule) => self.string(rule).prop_map(Value::Str).boxed(),
            Shape::Choice { choices, .. } => {
                let names: Vec<&str> = choices.iter().map(|(name, _)| *name).collect();
                let name = select(names);
                name.prop_map(|name| Value::Str(name.to_owned())).boxed()
            }
            Shape::List { item, .. } => vec(self.inside().value(item), 0..=3)
                .prop_map(Value::List)
                .boxed(),
            Shape::Table(table) => self.table(table),
            Shape::Map { keys, .. } => self.map(shape, keys),
            Shape::Tagged { variants, .. } => {
                let tables = variants.iter().map(|(_, table)| table.clone());
                let table = select(tables.collect::<Vec<_>>());
                table.prop_flat_map(move |table| self.table(&table)).boxed()
            }
            Shape::OneOf(shapes) => {
                // Out of levels: only the shapes that can't contain themselves.
                let shapes = shapes.iter().filter(|shape| {
                    self.levels > 0 || !matches!(shape, Shape::List { .. } | Shape::Map { .. })
                });
                proptest::strategy::Union::new(shapes.map(|shape| self.value(shape))).boxed()
            }
            // `effect` decides whether there's an `rgb`.
            Shape::Named("Lighting", _) => {
                let effect = |name: &str| ("effect".to_owned(), Value::Str(name.to_owned()));
                let off = Value::Table(vec![effect("off")]);
                let colour = |rgb| ("rgb".to_owned(), Value::Str(rgb));
                let int = |name: &str, n: i64| (name.to_owned(), Value::Int(n));
                // Brightness is left out, or 100 (read the same, written without it), or less.
                let fixed = ("#[0-9a-f]{6}", proptest::option::of(1..=100i64)).prop_map(
                    move |(rgb, brightness)| {
                        let mut table = vec![effect("fixed"), colour(rgb)];
                        table.extend(brightness.map(|b| ("brightness".to_owned(), Value::Int(b))));
                        Value::Table(table)
                    },
                );
                let timing = move || (500..=20_000i64, 1..=100i64);
                let cycle = timing().prop_map(move |(period, brightness)| {
                    Value::Table(vec![
                        effect("cycle"),
                        int("period_ms", period),
                        int("brightness", brightness),
                    ])
                });
                let breathing =
                    ("#[0-9a-f]{6}", timing()).prop_map(move |(rgb, (period, brightness))| {
                        Value::Table(vec![
                            effect("breathing"),
                            colour(rgb),
                            int("period_ms", period),
                            int("brightness", brightness),
                        ])
                    });
                prop_oneof![Just(off), fixed, cycle, breathing].boxed()
            }
            // A button or step is a table with one key whose value must read, which its shape
            // can't say.
            Shape::Named("ButtonAction", _) => {
                let mut actions = vec![Value::Str("off".to_owned())];
                actions.extend(
                    [
                        ("mouse", "back"),
                        ("key", "ctrl+c"),
                        ("media", "play_pause"),
                        ("dpi", "cycle"),
                        ("profile", "previous"),
                        ("profile", "a1"),
                        ("macro", "a1"),
                        ("stop", "a2"),
                        ("tilt", "right"),
                    ]
                    .map(|(key, value)| one(key, Value::Str(value.to_owned()))),
                );
                actions.push(one("gshift", Value::Bool(true)));
                select(actions).boxed()
            }
            Shape::Named("Step", _) => {
                let step = |key: &str, value: &str| one(key, Value::Str(value.to_owned()));
                let steps = vec![
                    step("tap", "a"),
                    step("down", "ctrl+shift+escape"),
                    step("up", "w"),
                    one("wait", Value::Int(50)),
                    step("click", "middle"),
                    step("media", "mute"),
                ];
                let typed = text().prop_map(|text| one("text", Value::Str(text)));
                prop_oneof![select(steps), typed].boxed()
            }
            // `kind` decides which lists there are.
            Shape::Named("MacroDef", _) => {
                let steps = || self.value(&Vec::<Step>::shape());
                let kind = |name: &str| ("kind".to_owned(), Value::Str(name.to_owned()));
                let simple = (select(vec!["once", "while_held", "toggle"]), steps()).prop_map(
                    move |(name, steps)| {
                        Value::Table(vec![kind(name), ("steps".to_owned(), steps)])
                    },
                );
                let sequence =
                    (steps(), steps(), steps()).prop_map(move |(press, hold, release)| {
                        Value::Table(vec![
                            kind("sequence"),
                            ("press".to_owned(), press),
                            ("hold".to_owned(), hold),
                            ("release".to_owned(), release),
                        ])
                    });
                prop_oneof![simple, sequence].boxed()
            }
            Shape::Named(_, shape) => self.value(&shape()),
            Shape::Any => unreachable!("no test type has any TOML"),
        }
    }

    fn table(self, table: &TableShape) -> BoxedStrategy<Value> {
        let mut fields = Vec::new();
        for field in &table.fields {
            let value = match field.name {
                "version" => Just(Value::Int(1)).boxed(),
                _ => self.value(&field.shape),
            };
            let value = match field.presence {
                Presence::Required => value.prop_map(Some).boxed(),
                Presence::Optional | Presence::Default(_) => {
                    proptest::option::weighted(0.6, value).boxed()
                }
            };
            let name = field.name.to_owned();
            fields.push(value.prop_map(move |value| Some((name.clone(), value?))));
        }
        let table = fields.prop_map(|fields| Value::Table(fields.into_iter().flatten().collect()));
        table.boxed()
    }

    fn map(self, shape: &Shape, keys: &KeyRule) -> BoxedStrategy<Value> {
        let keys = match keys.rule {
            rule if rule == KeyRule::ID.rule => names('a', 3),
            rule if rule == MACRO_NAME.rule => vec!["spray".into(), "Reload burst".into()],
            rule if rule == BUTTON.rule => vec!["g1".into(), "g4".into(), "g16".into()],
            rule if rule == STAGE.rule => vec!["1".into(), "2".into(), "255".into()],
            rule => panic!("no keys for {rule:?}"),
        };
        let inside = self.inside();
        let mut entries = Vec::new();
        for key in keys {
            let value = inside.value(&shape.map_value(&key).expect("a valid key"));
            let entry = proptest::option::weighted(0.6, value);
            entries.push(entry.prop_map(move |value| Some((key.clone(), value?))));
        }
        let map = entries.prop_map(|entries| Value::Table(entries.into_iter().flatten().collect()));
        map.boxed()
    }

    fn file<T: ConfigFile + Debug>(self) -> impl Strategy<Value = T> {
        self.value(&T::shape()).prop_map(|value| {
            let mut cx = ReadCx::new();
            let file = T::from_node(&Node::from_value(&value), &mut cx);
            file.unwrap_or_else(|| panic!("{:#?}\n{value:#?}", cx.into_diagnostics("")))
        })
    }
}

fn one(key: &str, value: Value) -> Value {
    Value::Table(vec![(key.to_owned(), value)])
}

/// Each line of `text`, which can't have multi-line strings, gets a comment above it and one at its
/// end, such as `#above 3` and `#after 3`.
fn with_comments(text: &str) -> String {
    let mut out = String::new();
    for (i, line) in text.lines().enumerate() {
        if line.is_empty() {
            out.push('\n');
        } else {
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push_str(&format!("{indent}#above {i}.\n{line} #after {i}.\n"));
        }
    }
    out
}

fn read<T: ConfigFile>(text: &str) -> Result<T, TestCaseError> {
    let parsed = T::read(text);
    let parsed = parsed.map_err(|e| TestCaseError::fail(format!("{e:#?}\n{text}")))?;
    Ok(parsed.value)
}

fn patch<T: ConfigFile>(file: &T, text: &str) -> Result<String, TestCaseError> {
    let patched = file.patch(text);
    patched.map_err(|e| TestCaseError::fail(format!("{e:?}\n{text}")))
}

fn check<T: ConfigFile + Debug>(a: &T, b: &T) -> Result<(), TestCaseError> {
    let text = patch(a, "")?;
    prop_assert_eq!(&read::<T>(&text)?, a);
    prop_assert_eq!(&patch(a, &text)?, &text);

    let text = with_comments(&text);
    prop_assert_eq!(&read::<T>(&text)?, a);
    prop_assert_eq!(&patch(a, &text)?, &text);

    let patched = patch(b, &text)?;
    prop_assert_eq!(&read::<T>(&patched)?, b);
    // What's left can still be edited.
    let restored = patch(a, &patched)?;
    prop_assert_eq!(&read::<T>(&restored)?, a);

    // The two comments of each line either both stay, or are both deleted with what they're about.
    for i in 0..text.lines().count() {
        let count = |place: &str| patched.matches(&format!("#{place} {i}.\n")).count();
        let counts = (count("above"), count("after"));
        prop_assert!(
            counts == (0, 0) || counts == (1, 1),
            "line {i}: {counts:?}\n{text}\n{patched}"
        );
    }
    Ok(())
}

/// 64 cases, unless `PROPTEST_CASES` says otherwise.
fn config() -> ProptestConfig {
    let mut config = ProptestConfig::default();
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = 64;
    }
    config.failure_persistence = None;
    config
}

/// No shape contains itself now, so the levels don't cut anything short. A value on several lines that becomes a different kind of value is refused when it has
/// comments inside, because they'd have nowhere to go, and every line here has comments.
const MAKE: Make = Make { levels: 3 };

proptest! {
    #![proptest_config(config())]

    #[test]
    fn profile_files(a in MAKE.file::<ProfileFile>(), b in MAKE.file::<ProfileFile>()) {
        check(&a, &b)?;
    }

    #[test]
    fn settings_files(a in MAKE.file::<SettingsFile>(), b in MAKE.file::<SettingsFile>()) {
        check(&a, &b)?;
    }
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
