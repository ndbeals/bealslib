//! The JSON Schema made from a shape: a golden file, versions, and derived types inside other
//! schemas.
#![cfg(feature = "json-schema")]

mod common;

use std::path::Path;

use beals_config::{ConfigFile, FileType, Sides, impl_json_schema, schema_for, schema_for_file};
use schemars::JsonSchema;
use serde_json::json;

use common::ProfileFile;
use common::shortcuts::Settings;

fn text_of(schema: &schemars::Schema) -> String {
    serde_json::to_string_pretty(schema).expect("a schema is JSON") + "\n"
}

#[test]
fn schema_is_current() {
    let fresh = text_of(&schema_for::<Settings>());
    let path =
        Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("tests/fixtures/schema.json");
    // BEALS_CONFIG_UPDATE_SCHEMA=1 rewrites the file instead of comparing.
    if std::env::var_os("BEALS_CONFIG_UPDATE_SCHEMA").is_some() {
        std::fs::write(&path, &fresh).expect("the fixture can be written");
    } else {
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        // Compared as JSON, not as text: another crate in the workspace can turn on serde_json's
        // preserve_order, which changes the key order of the output but not what it says.
        let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).ok();
        assert!(
            parse(&committed).is_some() && parse(&committed) == parse(&fresh),
            "schema.json is stale: BEALS_CONFIG_UPDATE_SCHEMA=1"
        );
    }
}

#[test]
fn a_file_with_a_version_requires_it() {
    let schema = schema_for_file::<ProfileFile>().to_value();
    assert_eq!(
        schema["properties"]["version"]["maximum"],
        json!(ProfileFile::VERSION.expect("it has a version"))
    );
    assert!(
        schema["required"]
            .as_array()
            .is_some_and(|required| required.contains(&json!("version")))
    );
    let without = schema_for::<ProfileFile>().to_value();
    assert!(without["properties"]["version"].is_null());
}

// ---- Inside another schema ----

/// A recursive type, so that its shape is a named one.
#[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
struct Branch {
    /// How big it is.
    #[file(range = 1..=5, default = 1)]
    size: u8,
    /// What's under it.
    children: Vec<Branch>,
}

/// A type with a shape of its own, written by hand.
#[derive(Clone, Debug, PartialEq)]
struct Plain(bool);

impl FileType for Plain {
    fn shape() -> beals_config::Shape {
        beals_config::Shape::Bool
    }

    fn to_value(&self) -> beals_config::Value {
        beals_config::Value::Bool(self.0)
    }

    fn from_node(node: &beals_config::Node, cx: &mut beals_config::ReadCx) -> Option<Self> {
        if let beals_config::NodeKind::Bool(value) = node.kind {
            Some(Plain(value))
        } else {
            cx.wrong_type(node, "true or false");
            None
        }
    }
}

impl_json_schema!(Plain);

#[derive(JsonSchema)]
#[allow(dead_code)]
struct Host {
    branch: Branch,
    more: Vec<Branch>,
    plain: Plain,
    sides: Sides,
}

#[test]
fn a_derived_type_can_be_in_a_schemars_struct() {
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Host>()
        .to_value();
    let reference = json!({ "$ref": "#/$defs/Branch" });
    assert_eq!(schema["properties"]["branch"], reference);
    assert_eq!(schema["properties"]["more"]["items"], reference);
    let branch = &schema["$defs"]["Branch"]["properties"];
    assert_eq!(branch["size"]["maximum"], json!(5));
    // Its own children are the same definition.
    assert_eq!(branch["children"]["items"], reference);
    assert_eq!(schema["$defs"]["Plain"]["type"], "boolean");
    assert!(schema["$defs"]["Sides"]["anyOf"].is_array());
}

// ---- Patterns ----

/// A string with a pattern of the given dialect, written by hand.
#[allow(unused_macros)]
macro_rules! pattern_type {
    ($name:ident, $dialect:expr) => {
        #[derive(Clone, Debug, PartialEq)]
        struct $name;

        impl FileType for $name {
            fn shape() -> beals_config::Shape {
                beals_config::Shape::Str(beals_config::StrRule {
                    pattern: Some(beals_config::Pattern {
                        source: "^[a-z]+$",
                        dialect: $dialect,
                        rule: "use lower case letters",
                    }),
                    ..beals_config::StrRule::ANY
                })
            }

            fn to_value(&self) -> beals_config::Value {
                beals_config::Value::Str(String::new())
            }

            fn from_node(_: &beals_config::Node, _: &mut beals_config::ReadCx) -> Option<Self> {
                None
            }
        }
    };
}

#[cfg(feature = "regex")]
pattern_type!(RustText, beals_config::Dialect::Rust);
#[cfg(feature = "regress")]
pattern_type!(EcmaText, beals_config::Dialect::Ecma);

#[cfg(feature = "regex")]
#[test]
fn a_rust_pattern_is_the_schemas_pattern_as_it_is() {
    let schema = schema_for::<RustText>().to_value();
    assert_eq!(schema["pattern"], "^[a-z]+$");
    assert_eq!(schema["description"], "use lower case letters");
}

#[cfg(feature = "regress")]
#[test]
fn an_ecma_pattern_is_the_schemas_pattern() {
    assert_eq!(schema_for::<EcmaText>().to_value()["pattern"], "^[a-z]+$");
}

// ---- Integers ----

/// The integer types a file can hold.
#[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
struct Numbers {
    /// Unsigned.
    big: u64,
    /// Signed.
    signed: i64,
    /// A size.
    size: usize,
    /// Limited.
    #[file(range = 1..=100)]
    limited: u64,
}

#[test]
fn wide_integers_have_the_bounds_a_file_can_hold() {
    let schema = schema_for::<Numbers>().to_value();
    let properties = &schema["$defs"]["Numbers"]["properties"];
    // The top of the type isn't in the schema: the file's own limit is the same as the type's.
    assert_eq!(properties["big"]["type"], "integer");
    assert_eq!(properties["big"]["minimum"], json!(0));
    assert_eq!(properties["big"].get("maximum"), None);
    assert_eq!(properties["signed"]["type"], "integer");
    assert_eq!(properties["signed"].get("minimum"), None);
    assert_eq!(properties["signed"].get("maximum"), None);
    assert_eq!(properties["size"]["minimum"], json!(0));
    assert_eq!(properties["size"].get("maximum"), None);
    assert_eq!(properties["limited"]["minimum"], json!(1));
    assert_eq!(properties["limited"]["maximum"], json!(100));
}

// ---- A map with exactly one entry ----

#[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
struct Single {
    /// Exactly one.
    #[file(exactly_one)]
    one: common::unit::NamedMap<String>,
    /// Any number.
    many: common::unit::NamedMap<String>,
}

#[test]
fn a_map_with_exactly_one_entry_has_min_and_max_properties() {
    let schema = schema_for::<Single>().to_value();
    let properties = &schema["$defs"]["Single"]["properties"];
    assert_eq!(properties["one"]["minProperties"], json!(1));
    assert_eq!(properties["one"]["maxProperties"], json!(1));
    assert_eq!(properties["many"].get("minProperties"), None);
    assert_eq!(properties["many"].get("maxProperties"), None);
}

// ---- A map that lists its keys ----

/// A type that is a map of the keys `a` and `b`, written by hand.
macro_rules! listed_map {
    ($name:ident, $exactly_one:literal, $rule:literal, $value_for:expr) => {
        struct $name;

        impl FileType for $name {
            fn shape() -> beals_config::Shape {
                beals_config::Shape::Map {
                    keys: beals_config::KeyRule {
                        value_for: $value_for,
                        rule: $rule,
                    },
                    value: Box::new(beals_config::Shape::Bool),
                    options: beals_config::MapOptions {
                        exactly_one: $exactly_one,
                        all_keys: Some(|| vec!["a".to_owned(), "b".to_owned()]),
                        ..beals_config::MapOptions::default()
                    },
                }
            }

            fn to_value(&self) -> beals_config::Value {
                beals_config::Value::Table(Vec::new())
            }

            fn from_node(_: &beals_config::Node, _: &mut beals_config::ReadCx) -> Option<Self> {
                None
            }
        }
    };
}

/// `b` has a shape of its own.
fn a_or_b(key: &str, value: &beals_config::Shape) -> Option<beals_config::Shape> {
    match key {
        "a" => Some(value.clone()),
        "b" => Some(beals_config::Shape::Int(1..=2)),
        _ => None,
    }
}

listed_map!(AnyOfTwo, false, "a or b", a_or_b);
listed_map!(OneOfTwo, true, "a or b", a_or_b);
listed_map!(OnlyA, false, "only a", |key, value| (key == "a")
    .then(|| value.clone()));

#[test]
fn a_map_that_lists_its_keys_allows_no_others() {
    let any = schema_for::<AnyOfTwo>().to_value();
    let properties = json!({
        "a": { "type": "boolean" },
        "b": { "type": "integer", "minimum": 1, "maximum": 2 },
    });
    assert_eq!(any["properties"], properties);
    assert_eq!(any["additionalProperties"], json!(false));
    assert_eq!(any["description"], "a or b");
    // No key is required, and nothing limits how many there are.
    for absent in ["required", "minProperties", "maxProperties"] {
        assert_eq!(any.get(absent), None);
    }
    let one = schema_for::<OneOfTwo>().to_value();
    assert_eq!(one["properties"], properties);
    assert_eq!(one["additionalProperties"], json!(false));
    assert_eq!(one["minProperties"], json!(1));
    assert_eq!(one["maxProperties"], json!(1));
}

#[test]
#[should_panic(expected = "`all_keys` lists `b`, which the map's own rule refuses: only a")]
fn a_listed_key_that_the_rule_refuses_is_a_bug() {
    let _ = schema_for::<OnlyA>();
}

// ---- Types with the same name ----

mod first {
    #[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
    pub struct Item {
        /// A number.
        pub number: u8,
    }
}

mod second {
    #[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
    pub struct Item {
        /// A flag.
        pub flag: bool,
    }
}

#[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
struct Both {
    /// The first.
    one: first::Item,
    /// The other.
    two: second::Item,
    /// The first again.
    more: Vec<first::Item>,
}

#[test]
fn two_types_of_one_name_each_have_a_definition() {
    let schema = schema_for::<Both>().to_value();
    let properties = &schema["$defs"]["Both"]["properties"];
    assert_eq!(properties["one"]["$ref"], "#/$defs/Item");
    assert_eq!(properties["two"]["$ref"], "#/$defs/Item_2");
    // A type used twice has one definition.
    assert_eq!(properties["more"]["items"]["$ref"], "#/$defs/Item");
    let definitions = schema["$defs"].as_object().expect("definitions");
    let mut names: Vec<_> = definitions.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["Both", "Item", "Item_2"]);
    assert!(definitions["Item"]["properties"]["number"].is_object());
    assert!(definitions["Item_2"]["properties"]["flag"].is_object());
    // The same schema each time.
    assert_eq!(schema, schema_for::<Both>().to_value());
}

// ---- A generator that took the address of an old one ----

mod native {
    /// A type that only derives `JsonSchema`, with the same name as ours.
    #[derive(schemars::JsonSchema)]
    #[allow(dead_code)]
    pub struct Item {
        /// Text.
        pub text: String,
    }
}

#[derive(JsonSchema)]
#[allow(dead_code)]
struct HostOurs {
    ours: first::Item,
}

#[derive(JsonSchema)]
#[allow(dead_code)]
struct HostNative {
    theirs: native::Item,
    ours: first::Item,
}

fn new_generator() -> schemars::SchemaGenerator {
    schemars::generate::SchemaSettings::draft2020_12().into_generator()
}

#[test]
fn a_new_generator_at_an_old_ones_address_doesnt_take_its_definitions() {
    // One variable, so the second generator is where the first was.
    let mut generator = new_generator();
    let _ = generator.root_schema_for::<HostOurs>();
    generator = new_generator();
    let schema = generator.root_schema_for::<HostNative>().to_value();
    let ours = &schema["properties"]["ours"]["$ref"];
    let theirs = &schema["properties"]["theirs"]["$ref"];
    assert_ne!(ours, theirs, "{schema}");
    let name = |reference: &serde_json::Value| {
        reference
            .as_str()
            .map(|text| text.rsplit('/').next().unwrap_or("").to_owned())
    };
    let definition = |reference: &serde_json::Value| {
        schema["$defs"][name(reference).expect("a reference")].clone()
    };
    assert!(
        definition(ours)["properties"]["number"].is_object(),
        "{schema}"
    );
    assert!(
        definition(theirs)["properties"]["text"].is_object(),
        "{schema}"
    );
}

#[test]
fn hints_are_x_keywords_in_the_schema() {
    #[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
    struct Hinted {
        /// How long.
        #[file(
            advanced,
            unit = "ms",
            step = 0.5,
            placeholder = "none",
            keywords("wait")
        )]
        delay: f32,
        /// Not shown.
        #[file(hidden)]
        seen: bool,
        /// Each called by its text.
        #[file(item_title = "text")]
        notes: Vec<Note>,
        /// Plain.
        plain: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, beals_config::FileType)]
    struct Note {
        text: String,
    }
    let schema = schema_for::<Hinted>().to_value();
    let properties = &schema["$defs"]["Hinted"]["properties"];
    let delay = &properties["delay"];
    assert_eq!(delay["x-advanced"], json!(true));
    assert_eq!(delay["x-unit"], json!("ms"));
    assert_eq!(delay["x-step"], json!(0.5));
    assert_eq!(delay["x-placeholder"], json!("none"));
    assert_eq!(delay["x-keywords"], json!(["wait"]));
    assert_eq!(properties["notes"]["x-item-title"], json!("text"));
    assert_eq!(properties["seen"]["x-hidden"], json!(true));
    let plain = properties["plain"].as_object().expect("an object");
    assert!(plain.keys().all(|key| !key.starts_with("x-")), "{plain:?}");
}

// ---- Types that aren't named shapes ----

#[derive(Clone, Debug, PartialEq, beals_config::FileType)]
struct Pair<T> {
    /// Some.
    ones: Vec<T>,
}

impl<T> Default for Pair<T> {
    fn default() -> Self {
        Pair { ones: Vec::new() }
    }
}

#[derive(JsonSchema)]
#[allow(dead_code)]
struct HostPairs {
    small: Pair<u8>,
    text: Pair<String>,
}

#[test]
fn generic_types_with_one_name_are_told_apart_by_their_type() {
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<HostPairs>()
        .to_value();
    let small = &schema["properties"]["small"];
    let text = &schema["properties"]["text"];
    assert_ne!(small, text, "{schema}");
    let defined = |property: &serde_json::Value| {
        let reference = property["$ref"].as_str().expect("a reference");
        schema["$defs"][reference.rsplit('/').next().unwrap_or("")]["properties"]["ones"]["items"]["type"].clone()
    };
    assert_eq!(
        (defined(small), defined(text)),
        (json!("integer"), json!("string"))
    );
}
