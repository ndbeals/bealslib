//! The JSON Schema made from a shape: a golden file, versions, and derived types inside other
//! schemas.
#![cfg(feature = "json-schema")]

mod common;

use std::path::Path;

use beals_config::{ConfigFile, FileType, Sides, impl_json_schema, schema_for, schema_for_file};
use schemars::JsonSchema;
use serde_json::json;

use common::ProfileFile;
use common::alt_tab::Settings;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/schema.json");

fn text_of(schema: &schemars::Schema) -> String {
    serde_json::to_string_pretty(schema).expect("a schema is JSON") + "\n"
}

#[test]
fn schema_is_current() {
    let fresh = text_of(&schema_for::<Settings>());
    let path = Path::new(FIXTURE);
    // BEALS_CONFIG_UPDATE_SCHEMA=1 rewrites the file instead of comparing.
    if std::env::var_os("BEALS_CONFIG_UPDATE_SCHEMA").is_some() {
        std::fs::write(path, &fresh).expect("the fixture can be written");
    } else {
        let committed = std::fs::read_to_string(path)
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
        match node.kind {
            beals_config::NodeKind::Bool(value) => Some(Plain(value)),
            _ => {
                cx.wrong_type(node, "true or false");
                None
            }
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
