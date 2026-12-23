//! JSON Schema (draft 2020-12) from a type's shape, so that it can't disagree with the reader.
//!
//! A [`Shape::Named`] becomes an entry in `$defs` and a reference to it. Ranges, `required`,
//! defaults, a table's `unknown` and the choices with their descriptions are the schema's own
//! keywords. Labels are `x-title`, `x-group`, `x-icon`, `x-custom` and `x-wants`, and hints are
//! `x-advanced`, `x-hidden`, `x-keywords`, `x-unit`, `x-step`, `x-placeholder` and `x-item-title`. A string's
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

            fn schema_id() -> ::std::borrow::Cow<'static, str> {
                // Not just the name: two types can have one.
                ::std::borrow::Cow::Borrowed(::std::any::type_name::<$ty>())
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
    /// Which type made each definition of a generator (by address): the address of its `shape`
    /// function, and the body it made once it has one. An entry counts only while the definition is
    /// still that body, so a generator that took the address of an old one (or a definition that
    /// schemars made under the same name) isn't mistaken for it.
    static OWNERS: RefCell<HashMap<(usize, String), Owner>> = RefCell::new(HashMap::new());
}

struct Owner {
    function: usize,
    /// `None` while the body is being made: the definition is the placeholder.
    body: Option<Json>,
}

/// The reference to the definition `name`.
fn reference(generator: &SchemaGenerator, name: &str) -> String {
    let path = &generator.settings().definitions_path;
    let path = path.trim_start_matches('#').trim_end_matches('/');
    format!("#{path}/{name}")
}

/// Whether `json` has the reference `to` in it.
fn mentions(json: &Json, to: &str) -> bool {
    match json {
        Json::String(text) => text == to,
        Json::Array(items) => items.iter().any(|item| mentions(item, to)),
        Json::Object(entries) => entries.values().any(|entry| mentions(entry, to)),
        _ => false,
    }
}

/// `json` with the reference `from` changed to `to`.
fn renamed(json: &Json, from: &str, to: &str) -> Json {
    match json {
        Json::String(text) if text == from => Json::String(to.to_owned()),
        Json::Array(items) => {
            Json::Array(items.iter().map(|item| renamed(item, from, to)).collect())
        }
        Json::Object(entries) => Json::Object(
            entries
                .iter()
                .map(|(key, entry)| (key.clone(), renamed(entry, from, to)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The name of the definition for the named shape `shape`, which it has when this returns.
/// Types of the same name each get their own: `Name`, `Name_2`, and so on in order of first use.
///
/// A type is told apart by the address of its `shape` function. The derive and the macros make it
/// a function that isn't copied, but a hand-written one (a closure) can have several addresses in
/// a release build, so a body that comes out the same as an earlier definition of the name (with
/// its own name read as that one's) is dropped and the earlier one used. The schema is then the
/// same in every build, except when the types contain each other: the copy stays, which is equal
/// and not wrong.
fn definition(generator: &mut SchemaGenerator, name: &str, shape: fn() -> Shape) -> String {
    let generator_id = std::ptr::from_ref(&*generator) as usize;
    let function = shape as usize;
    // The finished definitions of this name that aren't this type's, to compare with.
    let mut earlier = Vec::new();
    let mut number = 1;
    let candidate = loop {
        let candidate = if number == 1 {
            name.to_owned()
        } else {
            format!("{name}_{number}")
        };
        number += 1;
        let Some(existing) = generator.definitions().get(&candidate) else {
            break candidate;
        };
        let ours = OWNERS.with_borrow(|owners| {
            owners
                .get(&(generator_id, candidate.clone()))
                .is_some_and(|owner| {
                    owner.function == function
                        && owner
                            .body
                            .as_ref()
                            .map_or(*existing == Json::Bool(false), |body| body == existing)
                })
        });
        if ours {
            return candidate;
        }
        earlier.push(candidate);
    };
    let key = (generator_id, candidate.clone());
    OWNERS.with_borrow_mut(|owners| {
        owners.insert(
            key.clone(),
            Owner {
                function,
                body: None,
            },
        );
    });
    let before: Vec<String> = generator.definitions().keys().cloned().collect();
    // A placeholder first, so that a shape that contains itself stops here.
    generator
        .definitions_mut()
        .insert(candidate.clone(), Json::Bool(false));
    let body = Json::Object(node(generator, &shape()));

    // The same as an earlier one of the name? Not if another definition made meanwhile refers to
    // this one: it would be left pointing at nothing.
    let this = reference(generator, &candidate);
    let added = generator
        .definitions()
        .iter()
        .filter(|(added, _)| **added != candidate && !before.contains(added));
    let is_used = added.into_iter().any(|(_, json)| mentions(json, &this));
    let same = earlier.into_iter().find(|earlier| {
        let to = reference(generator, earlier);
        generator.definitions().get(earlier) == Some(&renamed(&body, &this, &to))
    });
    if let (false, Some(same)) = (is_used, same) {
        generator.definitions_mut().remove(&candidate);
        OWNERS.with_borrow_mut(|owners| owners.remove(&key));
        return same;
    }
    generator
        .definitions_mut()
        .insert(candidate.clone(), body.clone());
    OWNERS.with_borrow_mut(|owners| {
        owners.insert(
            key,
            Owner {
                function,
                body: Some(body),
            },
        );
    });
    candidate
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
            shape.check_shipped();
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
            if let Some(all_keys) = options.all_keys {
                let mut properties = Map::new();
                for key in all_keys() {
                    let Some(shape) = (keys.value_for)(&key, value) else {
                        panic!(
                            "`all_keys` lists `{key}`, which the map's own rule refuses: {}",
                            keys.rule
                        )
                    };
                    let property = node(generator, &shape);
                    properties.insert(key, Json::Object(property));
                }
                schema.insert("properties".into(), Json::Object(properties));
                schema.insert("additionalProperties".into(), Json::Bool(false));
            } else {
                let value = node(generator, value);
                schema.insert("additionalProperties".into(), Json::Object(value));
            }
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
            schema.insert("$ref".into(), json!(reference(generator, &name)));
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
        hints,
    } = labels;
    let texts = [
        ("x-title", title.as_deref()),
        ("x-group", *group),
        ("x-icon", *icon),
        ("x-custom", *custom),
        ("x-wants", *wants),
        ("x-unit", hints.unit),
        ("x-placeholder", hints.placeholder),
        ("x-item-title", hints.item_title),
    ];
    for (key, text) in texts {
        if let Some(text) = text {
            schema.insert(key.into(), json!(text));
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layout;

    fn field(name: &'static str, shape: Shape) -> Field {
        Field {
            name,
            doc: String::new(),
            shape,
            presence: Presence::Required,
            labels: Labels::default(),
            layout: Layout::Auto,
        }
    }

    fn table(fields: Vec<Field>) -> Shape {
        Shape::Table(TableShape {
            fields,
            ..TableShape::default()
        })
    }

    // Two functions that make the same shape: what one type's `shape` can be in a release build.
    fn flag_one() -> Shape {
        table(vec![field("flag", Shape::Bool)])
    }
    fn flag_two() -> Shape {
        table(vec![field("flag", Shape::Bool)])
    }
    fn number() -> Shape {
        table(vec![field("number", Shape::Bool)])
    }

    fn tree_one() -> Shape {
        let item = Box::new(Shape::Named("Tree", tree_one));
        table(vec![field("children", list(item))])
    }
    fn tree_two() -> Shape {
        let item = Box::new(Shape::Named("Tree", tree_two));
        table(vec![field("children", list(item))])
    }
    fn list(item: Box<Shape>) -> Shape {
        Shape::List {
            item,
            id_key: None,
            kind_key: None,
            fixed: false,
            shipped: None,
            variants: None,
        }
    }

    fn definitions(schema: &Json) -> Vec<String> {
        schema["$defs"]
            .as_object()
            .map_or_else(Vec::new, |defs| defs.keys().cloned().collect())
    }

    #[test]
    fn one_type_with_two_shape_functions_has_one_definition() {
        let shape = table(vec![
            field("a", Shape::Named("Item", flag_one)),
            field("b", Shape::Named("Item", flag_two)),
            field("c", Shape::Named("Item", number)),
            field("d", Shape::Named("Item", flag_two)),
        ]);
        let value = root(&shape).to_value();
        let refs = ["a", "b", "c", "d"].map(|key| value["properties"][key]["$ref"].clone());
        let (item, other) = (json!("#/$defs/Item"), json!("#/$defs/Item_2"));
        assert_eq!(refs, [item.clone(), item.clone(), other, item]);
        assert_eq!(definitions(&value), ["Item", "Item_2"]);
    }

    #[test]
    fn a_type_that_contains_itself_is_one_definition_whichever_function_makes_it() {
        let shape = table(vec![
            field("a", Shape::Named("Tree", tree_one)),
            field("b", Shape::Named("Tree", tree_two)),
        ]);
        let value = root(&shape).to_value();
        assert_eq!(definitions(&value), ["Tree"]);
        assert_eq!(value["properties"]["b"]["$ref"], "#/$defs/Tree");
        let children = &value["$defs"]["Tree"]["properties"]["children"];
        assert_eq!(children["items"]["$ref"], "#/$defs/Tree");
    }
}
