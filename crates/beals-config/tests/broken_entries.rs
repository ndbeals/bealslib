//! Map entries that the reader dropped, as `ReadCx::leniently` does: one that the app saves is written in its stead,
//! and the others don't hold up a change beside them.

use std::collections::BTreeMap;

use beals_config::{
    ConfigFile, FileType, KeyRule, MapOptions, Node, PatchError, ReadCx, Shape, Value, patch,
    read_map,
};

#[derive(Clone, Debug, Default, PartialEq)]
struct Looks(BTreeMap<String, Look>);

impl FileType for Looks {
    fn shape() -> Shape {
        Shape::Map {
            keys: KeyRule::ID,
            value: Box::new(Look::shape()),
            options: MapOptions::default(),
        }
    }

    fn to_value(&self) -> Value {
        let entries = self.0.iter();
        Value::Table(entries.map(|(k, v)| (k.clone(), v.to_value())).collect())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        let entries = read_map(node, cx, |key, value, cx| {
            Some(cx.leniently(|cx| {
                if (KeyRule::ID.value_for)(&key.name, &Shape::Any).is_none() {
                    cx.error(&key.span, KeyRule::ID.rule);
                    return None;
                }
                Some((key.name.clone(), Look::from_node(value, cx)?))
            }))
        })?;
        Some(Looks(entries.into_iter().flatten().collect()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Look {
    size: i64,
    name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Settings {
    a: i64,
    looks: Looks,
}

impl ConfigFile for Settings {}

fn look(size: i64) -> Look {
    Look { size, name: None }
}

/// Saves the text's settings with `size` for the look `id`.
#[track_caller]
fn check(text: &str, id: &str, size: i64, expected: &str) {
    let mut settings = Settings::read(text).unwrap().value;
    settings.looks.0.insert(id.to_owned(), look(size));
    let written = settings
        .patch(text)
        .unwrap_or_else(|error| panic!("{error:?}\n{text}"));
    assert_eq!(written, expected);
    assert_eq!(Settings::read(&written).unwrap().value, settings);
}

#[test]
fn a_good_entry_replaces_a_broken_one() {
    check(
        "a = 1 # one\n\n# the big one\n[looks.x]\nsize = \"big\"\nname = \"X\"\n\n# mine\n[looks.y]\nsize = 1\n",
        "x",
        5,
        "a = 1 # one\n\n# the big one\n[looks.x]\nsize = 5\n\n# mine\n[looks.y]\nsize = 1\n",
    );
    // With the tables in it.
    check(
        "[looks.x]\nsize = 1\n\n[looks.x.name]\nz = 1\n\n[looks.y]\nsize = 1\n",
        "x",
        5,
        "[looks.x]\nsize = 5\n\n[looks.y]\nsize = 1\n",
    );
}

#[test]
fn a_good_entry_replaces_a_broken_one_beside_a_new_one() {
    let text = "a = 1\n\n[looks.b]\nsize = \"big\"\n\n[looks.d]\nsize = 1\n";
    let mut settings = Settings::read(text).unwrap().value;
    for (id, size) in [("a", 1), ("b", 2), ("c", 3)] {
        settings.looks.0.insert(id.to_owned(), look(size));
    }
    let written = settings.patch(text).unwrap();
    assert_eq!(Settings::read(&written).unwrap().value, settings);
    assert_eq!(
        written,
        "a = 1\n\n[looks.a]\nsize = 1\n\n[looks.b]\nsize = 2\n\n[looks.c]\nsize = 3\n\n[looks.d]\nsize = 1\n"
    );
}

#[test]
fn a_good_entry_replaces_a_broken_one_in_a_line() {
    check(
        "[looks]\nx = { size = \"big\" } # mine\ny = { size = 1 }\n",
        "x",
        5,
        "[looks]\nx = { size = 5 } # mine\ny = { size = 1 }\n",
    );
    check(
        "looks = { x = 3, y = { size = 1 } } # mine\n",
        "x",
        5,
        "looks = { x = { size = 5 }, y = { size = 1 } } # mine\n",
    );
}

#[test]
fn a_good_entry_replaces_broken_dotted_keys() {
    let text = "[looks]\nx.size = \"big\"\ny.size = 1\n";
    let mut settings = Settings::read(text).unwrap().value;
    settings.looks.0.insert("x".to_owned(), look(5));
    let written = settings.patch(text).unwrap();
    assert_eq!(Settings::read(&written).unwrap().value, settings);
    assert!(written.contains("y.size = 1\n"), "{written}");
    assert!(!written.contains("big"), "{written}");
}

#[test]
fn an_entry_of_defaults_replaces_a_broken_one() {
    let text = "[looks.x]\nsize = \"big\"\n";
    check(text, "x", 0, "[looks.x]\n");
}

#[test]
fn a_broken_entry_stays_beside_a_change() {
    let text = "[looks.x]\nsize = \"big\" # why\n\n[looks.y]\nsize = 1\n";
    check(text, "y", 2, &text.replace("size = 1", "size = 2"));
}

#[test]
fn a_key_that_is_not_allowed_stays_beside_a_change() {
    let text = "[looks.\"a b\"]\nsize = 1 # why\n\n[looks.y]\nsize = 1\n";
    let changed = "[looks.\"a b\"]\nsize = 1 # why\n\n[looks.y]\nsize = 2\n";
    check(text, "y", 2, changed);
    check(text, "z", 3, &format!("{text}\n[looks.z]\nsize = 3\n"));

    let text = "[looks]\n\"a b\" = { size = 1 }\ny = { size = 1 }\n";
    let changed = "[looks]\n\"a b\" = { size = 1 }\ny = { size = 2 }\n";
    check(text, "y", 2, changed);
}

#[test]
fn a_key_that_is_not_allowed_is_not_saved() {
    let text = "[looks.\"a b\"]\nsize = 1\n";
    let mut settings = Settings::read(text).unwrap().value;
    settings.looks.0.insert("a b".to_owned(), look(5));
    assert!(matches!(
        settings.patch(text),
        Err(PatchError::Layout { .. })
    ));
}

#[test]
fn patch_replaces_what_the_old_value_lacks() {
    let shape = Shape::Map {
        keys: KeyRule::ID,
        value: Box::new(Shape::Int(0..=9)),
        options: MapOptions::default(),
    };
    let table = |value| Value::Table(vec![("x".to_owned(), Value::Int(value))]);
    let old = Value::Table(Vec::new());
    let patched = patch("x = \"big\" # why\n", &old, &table(5), &shape);
    assert_eq!(patched.unwrap(), "x = 5 # why\n");
}
