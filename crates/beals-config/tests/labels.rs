//! Labels on fields and tables, `check_field` and `changed_paths`.

use beals_config::{
    FileFields, FileType, KeyPath, KeyRule, MapOptions, Presence, Seg, Severity, Shape, ValidIds,
    Value, changed_paths, check_field, file_struct,
};
#[cfg(feature = "json-schema")]
use schemars::JsonSchema;

/// A setting with labels.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Timing {
    /// How long to wait.
    delay: i32,
    /// Whether it's on.
    enabled: bool,
    /// Where it logs.
    target: String,
    /// The secret's place.
    token: String,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            delay: 10,
            enabled: true,
            target: String::new(),
            token: String::new(),
        }
    }
}

file_struct!(Timing, default = Timing::default(), labels = { title: "Timing", icon: "clock" }, {
    delay labels = { title: "Delay", group: "Timing", icon: "timer", custom: "slider", wants: "a small number" } in 1..=50,
    enabled,
    target labels = { group: "Output" },
    token: secret in "app.token in secrets.toml",
});

/// One part.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Part {
    /// Its id.
    id: String,
    /// Its size.
    size: i32,
}

file_struct!(Part, default = Part::default(), id_key = "id", {
    id: required in ValidIds,
    size in 0..=100,
});

/// The inner table.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Inner {
    /// Value b.
    b: i32,
    /// Value c.
    c: i32,
}

file_struct!(Inner, default = Inner::default(), { b in 0..=10, c in 0..=10 });

/// A table of tables and lists.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Outer {
    /// The inner table.
    a: Inner,
    /// The parts.
    labels: Vec<Part>,
    /// Plain numbers: one value.
    plain: Vec<i32>,
}

file_struct!(Outer, default = Outer::default(), { a, labels, plain });

fn fields<T: FileFields>() -> Vec<beals_config::Field> {
    T::fields()
}

fn table_of<T: FileType>() -> beals_config::TableShape {
    match T::shape() {
        Shape::Named(_, shape) => match shape() {
            Shape::Table(table) => table,
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn key(names: &[&str]) -> KeyPath {
    KeyPath(
        names
            .iter()
            .map(|name| Seg::Key((*name).to_owned()))
            .collect(),
    )
}

fn path_texts(paths: &[KeyPath]) -> Vec<String> {
    paths.iter().map(ToString::to_string).collect()
}

#[test]
fn labels_read_back_from_the_shape() {
    let [delay, enabled, target] = &fields::<Timing>()[..] else {
        panic!("the secret has no field");
    };
    let labels = &delay.labels;
    assert_eq!(labels.title.as_deref(), Some("Delay"));
    assert_eq!(labels.group, Some("Timing"));
    assert_eq!(labels.icon, Some("timer"));
    assert_eq!(labels.custom, Some("slider"));
    assert_eq!(labels.wants, Some("a small number"));
    assert_eq!(enabled.labels, beals_config::Labels::default());
    assert_eq!(target.labels.group, Some("Output"));
    assert_eq!(target.labels.title, None);
    // Labels don't change what the field is.
    assert_eq!(delay.presence, Presence::Default(Value::Int(10)));
    let table = table_of::<Timing>();
    assert_eq!(table.labels.title.as_deref(), Some("Timing"));
    assert_eq!(table.labels.icon, Some("clock"));
}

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

#[test]
fn a_shape_says_what_it_is_for_a_value() {
    let table = Value::Table(vec![("b".into(), Value::Int(1))]);
    let shape = Shape::OneOf(vec![Shape::Bool, Inner::shape()]);
    assert!(matches!(shape.for_value(&Value::Bool(true)), Shape::Bool));
    let found = shape.for_value(&table);
    let names = found.fields_for(&table).expect("a table");
    assert_eq!(names.iter().map(|f| f.name).collect::<Vec<_>>(), ["b", "c"]);
    // Nothing fits text.
    let text = Value::Str("x".into());
    assert!(matches!(shape.for_value(&text), Shape::OneOf(_)));
    assert!(Shape::Bool.fields_for(&text).is_none());
}

#[test]
fn labels_group_is_inherited_from_the_field_before() {
    let table = table_of::<Timing>();
    let groups: Vec<_> = (0..table.fields.len()).map(|i| table.group(i)).collect();
    assert_eq!(groups, [Some("Timing"), Some("Timing"), Some("Output")]);
    let plain = table_of::<Inner>();
    assert_eq!(plain.group(1), None);
    assert_eq!(plain.group(9), None);
}

#[test]
fn labels_check_field_rejects_a_value_out_of_range() {
    let shape = Shape::Int(1..=50);
    let path = key(&["daemon", "delay"]);
    assert_eq!(check_field(&shape, &path, &Value::Int(7)), Ok(()));
    let errors = check_field(&shape, &path, &Value::Int(5000)).unwrap_err();
    let [found] = &errors[..] else {
        panic!("{errors:?}");
    };
    assert_eq!(found.path, path);
    assert_eq!(found.severity, Severity::Error);
    assert!(found.message.contains("1 to 50"), "{found:?}");
    assert!(!found.message.contains("5000"), "{found:?}");
    let wrong = check_field(&shape, &path, &Value::Str("x".into())).unwrap_err();
    assert!(
        wrong[0].message.contains("expected a whole number"),
        "{wrong:?}"
    );
}

#[test]
fn labels_check_field_follows_tables_and_lists() {
    let shape = Outer::shape();
    let path = KeyPath::default();
    let table = |entries: Vec<(&str, Value)>| {
        Value::Table(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        )
    };
    let part = |id: &str| table(vec![("id", Value::Str(id.into())), ("size", Value::Int(5))]);
    let good = table(vec![
        ("a", table(vec![("b", Value::Int(1)), ("c", Value::Int(2))])),
        ("labels", Value::List(vec![part("one")])),
        ("plain", Value::List(vec![Value::Int(3)])),
    ]);
    assert_eq!(check_field(&shape, &path, &good), Ok(()));
    let bad = table(vec![
        (
            "a",
            table(vec![("b", Value::Int(11)), ("x", Value::Int(2))]),
        ),
        ("labels", Value::List(vec![part("one"), part("Bad Id")])),
    ]);
    let errors = check_field(&shape, &path, &bad).unwrap_err();
    let found: Vec<_> = errors.iter().map(|d| d.path.to_string()).collect();
    assert_eq!(found, ["a.b", "a.x", "labels[1].id"]);
    assert!(
        errors.iter().all(|d| !d.message.contains("Bad Id")),
        "{errors:?}"
    );
}

#[test]
fn labels_changed_paths_gives_the_one_changed_field() {
    let shape = Outer::shape();
    let old = Outer::default();
    let mut new = old.clone();
    new.a.b = 4;
    assert_eq!(
        changed_paths(&old.to_value(), &new.to_value(), &shape),
        [key(&["a", "b"])]
    );
    assert_eq!(changed_paths(&old.to_value(), &old.to_value(), &shape), []);
}

#[test]
fn labels_changed_paths_compares_lists_with_ids_item_by_item() {
    let shape = Outer::shape();
    let part = |id: &str, size| Part {
        id: id.into(),
        size,
    };
    let old = Outer {
        labels: vec![part("a", 1), part("b", 2), part("c", 3)],
        plain: vec![1, 2],
        ..Outer::default()
    };
    let item = |i| KeyPath(vec![Seg::Key("labels".into()), Seg::Index(i)]);
    let changed = |new: Outer| changed_paths(&old.to_value(), &new.to_value(), &shape);

    let mut new = old.clone();
    new.labels[1].size = 9;
    assert_eq!(changed(new), [item(1)]);

    // Added at the end, and a removed item at its old place.
    let mut new = old.clone();
    new.labels.push(part("d", 4));
    assert_eq!(changed(new), [item(3)]);
    let mut new = old.clone();
    new.labels.remove(0);
    assert_eq!(changed(new), [item(0)]);

    // Moved items: the list is one value. So is a list without ids.
    let mut new = old.clone();
    new.labels.swap(0, 2);
    assert_eq!(path_texts(&changed(new)), ["labels"]);
    let mut new = old.clone();
    new.plain.push(3);
    assert_eq!(path_texts(&changed(new)), ["plain"]);
}

#[test]
fn labels_check_field_takes_a_date_only_as_any_toml() {
    let path = key(&["when"]);
    let date = Value::Datetime("1979-05-27".parse().unwrap());
    assert_eq!(check_field(&Shape::Any, &path, &date), Ok(()));
    let errors = check_field(&Shape::Int(1..=50), &path, &date).unwrap_err();
    let [found] = &errors[..] else {
        panic!("{errors:?}");
    };
    assert_eq!(
        found.message,
        "expected a whole number, found a date or time"
    );
}

#[test]
fn labels_check_field_wants_exactly_one_entry_where_the_map_says_so() {
    let shape = Shape::Map {
        keys: KeyRule::ANY,
        value: Box::new(String::shape()),
        options: MapOptions {
            exactly_one: true,
            ..MapOptions::default()
        },
    };
    let path = key(&["shortcut", "rule"]);
    let rule = |keys: &[&str]| {
        let entry = |key: &&str| ((*key).to_owned(), Value::Str("secret".into()));
        Value::Table(keys.iter().map(entry).collect())
    };
    assert_eq!(check_field(&shape, &path, &rule(&["cel"])), Ok(()));
    for keys in [&[][..], &["cel", "lua"]] {
        let errors = check_field(&shape, &path, &rule(keys)).unwrap_err();
        let [found] = &errors[..] else {
            panic!("{errors:?}");
        };
        assert_eq!(found.path, path);
        // The same words as reading it from a file.
        assert_eq!(found.message, "must have exactly one entry");
    }
}
