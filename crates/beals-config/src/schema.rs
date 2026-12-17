//! JSON Schema (draft 2020-12) from a type's shape, so that it can't disagree with the reader.
//!
//! A [`Shape::Named`] becomes an entry in `$defs` and a reference to it. Ranges, `required`,
//! defaults, a table's `unknown` and the choices with their descriptions are the schema's own
//! keywords. Labels are `x-title`, `x-group`, `x-icon`, `x-custom` and `x-wants`. A string's
//! `pattern` is the pattern's source as it is, whichever its dialect (JSON Schema expects ECMA-262).
//! Every other check is only text in `description`: JSON Schema can't say it.

use std::cell::RefCell;
use std::collections::HashMap;

use schemars::generate::SchemaSettings;
use schemars::{Schema, SchemaGenerator};
use serde_json::{Map, Value as Json, json};

use crate::{
    ConfigFile, Field, FileType, Labels, Presence, Shape, StrRule, TableShape, Unknown, Value,
};

/// The JSON Schema of a whole file of type `T`, with its definitions in `$defs`. A `version`
/// isn't in it: use [`schema_for_file`] for a [`ConfigFile`] that has one.
#[must_use]
pub fn schema_for<T: FileType>() -> Schema {
    root(&T::shape())
}

/// Like [`schema_for`], with the required `version` field first if `T::VERSION` has one.
#[must_use]
pub fn schema_for_file<T: ConfigFile>() -> Schema {
    root(&crate::file::file_shape::<T>())
}

fn root(shape: &Shape) -> Schema {
    let mut generator = SchemaSettings::draft2020_12().into_generator();
    let meta_schema = generator.settings().meta_schema.clone();
    let mut object = node(&mut generator, shape);
    if let Some(meta_schema) = meta_schema {
        object.insert("$schema".into(), Json::String(meta_schema.into_owned()));
    }
    let generator_id = std::ptr::from_ref(&generator) as usize;
    OWNERS.with_borrow_mut(|owners| owners.retain(|(id, _), _| *id != generator_id));
    let definitions = generator.take_definitions(false);
    if !definitions.is_empty() {
        object.insert("$defs".into(), Json::Object(definitions));
    }
    Schema::from(object)
}

/// The schema of `T` inside another schema: named shapes go in `generator`'s definitions.
#[doc(hidden)]
pub fn schema_in<T: FileType>(generator: &mut SchemaGenerator) -> Schema {
    Schema::from(node(generator, &T::shape()))
}

/// Whether `T` is a [`Shape::Named`], which is a reference already, so an entry of its own in the
/// definitions would only repeat the one the shape makes.
#[doc(hidden)]
#[must_use]
pub fn is_named<T: FileType>() -> bool {
    matches!(T::shape(), Shape::Named(..))
}

/// The last name in a path, from the text of a type.
#[doc(hidden)]
#[must_use]
pub fn short_name(ty: &str) -> String {
    ty.rsplit("::").next().unwrap_or(ty).trim().to_owned()
}

/// Implements [`schemars::JsonSchema`] from the [`FileType::shape`] of a hand-written
/// [`FileType`], so that it can be in a type that derives `JsonSchema`. (`#[derive(FileType)]`
/// does this itself.)
#[macro_export]
macro_rules! impl_json_schema {
    ($ty:ty) => {
        impl $crate::__private::schemars::JsonSchema for $ty {
            fn schema_name() -> ::std::borrow::Cow<'static, str> {
                ::std::borrow::Cow::Owned($crate::__private::short_name(stringify!($ty)))
            }

            fn inline_schema() -> bool {
                $crate::__private::is_named::<$ty>()
            }

            fn json_schema(
                generator: &mut $crate::__private::schemars::SchemaGenerator,
            ) -> $crate::__private::schemars::Schema {
                $crate::__private::schema_in::<$ty>(generator)
            }
        }
    };
}

// ---- Shapes ----

thread_local! {
    /// Which type has each definition of a generator (by address), as its `shape` function's
    /// address: a name that two types share is told apart by it.
    static OWNERS: RefCell<HashMap<(usize, String), usize>> = RefCell::new(HashMap::new());
}

/// The name of the definition for the named shape `shape`, which it has when this returns.
/// Types of the same name each get their own: `Name`, `Name_2`, and so on in order of first use.
///
/// shortcut: a type's identity is the address of its `shape` function, which the language doesn't
/// promise is unique, so a type that has two could get a second, equal definition; upgrade to
/// `TypeId` if `Shape::Named` ever carries one.
fn definition(generator: &mut SchemaGenerator, name: &str, shape: fn() -> Shape) -> String {
    let generator_id = std::ptr::from_ref(&*generator) as usize;
    let owner = shape as usize;
    for number in 1.. {
        let candidate = if number == 1 {
            name.to_owned()
        } else {
            format!("{name}_{number}")
        };
        let key = (generator_id, candidate.clone());
        let defined = generator.definitions().contains_key(&candidate);
        let taken = OWNERS.with_borrow(|owners| owners.get(&key).copied());
        match (defined, taken) {
            (true, Some(taken)) if taken == owner => return candidate,
            // Another type's, or one schemars made.
            (true, _) => continue,
            (false, _) => {}
        }
        OWNERS.with_borrow_mut(|owners| owners.insert(key, owner));
        // A placeholder first, so that a shape that contains itself stops here.
        let definitions = generator.definitions_mut();
        definitions.insert(candidate.clone(), Json::Bool(false));
        let body = node(generator, &shape());
        let definitions = generator.definitions_mut();
        definitions.insert(candidate.clone(), Json::Object(body));
        return candidate;
    }
    unreachable!("the numbers don't run out")
}

fn node(generator: &mut SchemaGenerator, shape: &Shape) -> Map<String, Json> {
    let mut schema = Map::new();
    match shape {
        Shape::Bool => {
            schema.insert("type".into(), json!("boolean"));
        }
        Shape::Int(range) => {
            schema.insert("type".into(), json!("integer"));
            // The ends of the whole type say nothing, and JSON can't hold them exactly.
            if *range.start() != i64::MIN {
                schema.insert("minimum".into(), json!(range.start()));
            }
            if *range.end() != i64::MAX {
                schema.insert("maximum".into(), json!(range.end()));
            }
        }
        Shape::Float(range) => {
            schema.insert("type".into(), json!("number"));
            for (key, end) in [("minimum", range.start()), ("maximum", range.end())] {
                if end.is_finite() && end.abs() < f64::MAX {
                    schema.insert(key.into(), json!(end));
                }
            }
        }
        Shape::Str(rule) => return string(rule),
        Shape::Choice {
            choices,
            ignore_case,
        } => {
            let entry = |(name, doc): &(&str, String)| {
                let mut entry = Map::new();
                entry.insert("const".into(), json!(name));
                if !doc.is_empty() {
                    entry.insert("description".into(), json!(doc));
                }
                entry
            };
            match choices.as_slice() {
                [one] => schema = entry(one),
                _ if choices.iter().all(|(_, doc)| doc.is_empty()) => {
                    let names: Vec<_> = choices.iter().map(|(name, _)| name).collect();
                    schema.insert("enum".into(), json!(names));
                }
                _ => {
                    let entries: Vec<_> = choices.iter().map(entry).map(Json::Object).collect();
                    schema.insert("oneOf".into(), Json::Array(entries));
                }
            }
            if *ignore_case {
                describe(&mut schema, "Any case is accepted.");
            }
        }
        Shape::List { item, .. } => {
            schema.insert("type".into(), json!("array"));
            schema.insert("items".into(), Json::Object(node(generator, item)));
        }
        Shape::Table(shape) => return table(generator, shape),
        Shape::Map {
            keys,
            value,
            options,
        } => {
            schema.insert("type".into(), json!("object"));
            let value = node(generator, value);
            schema.insert("additionalProperties".into(), Json::Object(value));
            let mut text = vec![keys.rule];
            if options.exactly_one {
                // What `read_map_with` checks. Whether the map may be missing is its field's
                // `required`, not this.
                schema.insert("minProperties".into(), json!(1));
                schema.insert("maxProperties".into(), json!(1));
                text.push("It must have exactly one entry.");
            }
            describe(&mut schema, &text.join(". "));
        }
        Shape::Tagged { variants, .. } => {
            let variants = variants
                .iter()
                .map(|(_, variant)| table(generator, variant));
            schema.insert(
                "oneOf".into(),
                Json::Array(variants.map(Json::Object).collect()),
            );
        }
        Shape::OneOf(shapes) => {
            let shapes = shapes.iter().map(|shape| node(generator, shape));
            schema.insert(
                "anyOf".into(),
                Json::Array(shapes.map(Json::Object).collect()),
            );
        }
        Shape::Named(name, shape) => {
            let name = definition(generator, name, *shape);
            let path = generator.settings().definitions_path.clone();
            let path = path.trim_start_matches('#').trim_end_matches('/');
            schema.insert("$ref".into(), json!(format!("#{path}/{name}")));
        }
        Shape::Any => {}
    }
    schema
}

fn string(rule: &StrRule) -> Map<String, Json> {
    let mut schema = Map::new();
    schema.insert("type".into(), json!("string"));
    if rule.min_len > 0 {
        schema.insert("minLength".into(), json!(rule.min_len));
    }
    let mut text = Vec::new();
    if let Some(check) = &rule.check {
        text.push(check.rule);
    }
    if let Some(pattern) = &rule.pattern {
        text.push(pattern.rule);
        // Verbatim, even for the Rust dialect: fine for simple patterns, and `ecma_pattern` is for
        // when it matters.
        schema.insert("pattern".into(), json!(pattern.source));
    }
    describe(&mut schema, &text.join(". "));
    schema
}

fn table(generator: &mut SchemaGenerator, table: &TableShape) -> Map<String, Json> {
    let mut schema = Map::new();
    schema.insert("type".into(), json!("object"));
    let mut properties = Map::new();
    let mut required = Vec::new();
    for field in &table.fields {
        let property = field_schema(generator, field);
        properties.insert(field.name.to_owned(), Json::Object(property));
        if field.presence == Presence::Required {
            required.push(field.name);
        }
    }
    schema.insert("properties".into(), Json::Object(properties));
    if !required.is_empty() {
        schema.insert("required".into(), json!(required));
    }
    if table.unknown == Unknown::Error {
        schema.insert("additionalProperties".into(), Json::Bool(false));
    }
    describe(&mut schema, &table.doc);
    labels(&mut schema, &table.labels);
    schema
}

fn field_schema(generator: &mut SchemaGenerator, field: &Field) -> Map<String, Json> {
    let mut schema = node(generator, &field.shape);
    describe(&mut schema, &field.doc);
    labels(&mut schema, &field.labels);
    if let Presence::Default(value) = &field.presence {
        schema.insert("default".into(), json_of(value));
    }
    schema
}

/// Puts `doc` before the description the schema has, if it has one.
fn describe(schema: &mut Map<String, Json>, doc: &str) {
    if doc.is_empty() {
        return;
    }
    let text = match schema.get("description").and_then(Json::as_str) {
        Some(old) => format!("{doc}\n\n{old}"),
        None => doc.to_owned(),
    };
    schema.insert("description".into(), Json::String(text));
}

fn labels(schema: &mut Map<String, Json>, labels: &Labels) {
    let Labels {
        title,
        group,
        icon,
        custom,
        wants,
    } = labels;
    let texts = [
        ("x-title", title.as_deref()),
        ("x-group", *group),
        ("x-icon", *icon),
        ("x-custom", *custom),
        ("x-wants", *wants),
    ];
    for (key, text) in texts {
        if let Some(text) = text {
            schema.insert(key.into(), json!(text));
        }
    }
}

fn json_of(value: &Value) -> Json {
    match value {
        Value::Bool(b) => json!(b),
        Value::Int(n) => json!(n),
        Value::Float(f) => serde_json::Number::from_f64(*f).map_or(Json::Null, Json::Number),
        Value::Str(text) => json!(text),
        Value::Datetime(value) => json!(value.to_string()),
        Value::List(items) => Json::Array(items.iter().map(json_of).collect()),
        Value::Table(entries) => Json::Object(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), json_of(value)))
                .collect(),
        ),
    }
}
