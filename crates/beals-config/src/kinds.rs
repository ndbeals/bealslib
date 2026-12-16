//! Field kinds beyond the basic ones, such as [`Secret`].

use std::ops::RangeInclusive;

#[cfg(feature = "json-schema")]
use std::borrow::Cow;

use crate::{
    Field, FieldKind, FileType, KeyRule, Labels, Layout, MapOptions, Node, NodeKind, Presence,
    ReadCx, Seg, Severity, Shape, TableReader, TableShape, Unknown, Value, Values,
};

/// A field that isn't in the file: it always has its default. For a secret that's kept somewhere
/// else. The text says where it goes instead, naming the key in a general form with no real ids,
/// and the file, as in `` `server.password` in secrets.toml ``. A key with the field's name in a
/// file is an error that says so, and not an unknown key. The value is never read, and never in a
/// message.
pub struct Secret(pub &'static str);

impl<T> FieldKind<T> for Secret {
    fn describe(&self, _key: &'static str, _doc: &str, _default: &T, _out: &mut Vec<Field>) {}

    fn write(&self, _key: &'static str, _value: &T, _out: &mut Vec<(String, Value)>) {}

    fn read(
        &self,
        key: &'static str,
        default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T> {
        let message = format!(
            "secrets don't go in this file: move this to {} (it isn't used here)",
            self.0
        );
        let found = table.misplaced(key, cx, Severity::Error, &message);
        (!found).then_some(default)
    }
}

/// Space set as one number or side by side: `8` or `{ left = 2, top = 4 }`. A side left out is
/// up to the code that uses it. Use it with [`SidesIn`] to say which sides there are and what
/// range they're in.
#[derive(Clone, Debug, PartialEq)]
pub enum Sides {
    All(f64),
    /// In the file's order, each side once.
    Each(Vec<(String, f64)>),
}

/// The [`Values`] of a [`Sides`] field.
#[derive(Clone, Debug)]
pub struct SidesIn {
    /// The sides, such as `["left", "right", "top", "bottom"]` or `["x", "y"]`.
    pub keys: &'static [&'static str],
    pub range: RangeInclusive<f64>,
}

impl Values<Sides> for SidesIn {
    fn shape(&self) -> Shape {
        let side = |name| Field {
            name,
            doc: String::new(),
            shape: Shape::Float(self.range.clone()),
            presence: Presence::Optional,
            labels: Labels::default(),
            layout: Layout::Auto,
        };
        let table = TableShape {
            fields: self.keys.iter().copied().map(side).collect(),
            unknown: Unknown::Error,
            ..TableShape::default()
        };
        Shape::OneOf(vec![Shape::Float(self.range.clone()), Shape::Table(table)])
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<Sides> {
        read_sides(node, cx, Some(self.keys), &self.range)
    }
}

/// Any sides, in any range. Use [`SidesIn`] to limit them.
impl FileType for Sides {
    fn shape() -> Shape {
        let range = f64::MIN..=f64::MAX;
        let keys = KeyRule::ANY;
        let value = Box::new(Shape::Float(range));
        let map = Shape::Map {
            keys,
            value,
            options: MapOptions::default(),
        };
        Shape::OneOf(vec![Shape::Float(f64::MIN..=f64::MAX), map])
    }

    fn to_value(&self) -> Value {
        match self {
            Sides::All(size) => Value::Float(*size),
            Sides::Each(sides) => {
                let side = |(key, size): &(String, f64)| (key.clone(), Value::Float(*size));
                Value::Table(sides.iter().map(side).collect())
            }
        }
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Sides> {
        read_sides(node, cx, None, &(f64::MIN..=f64::MAX))
    }
}

/// Reads a number or a table of them. `keys` are the sides allowed, or `None` for any.
fn read_sides(
    node: &Node,
    cx: &mut ReadCx,
    keys: Option<&[&str]>,
    range: &RangeInclusive<f64>,
) -> Option<Sides> {
    let message = || format!("must be from {} to {}", range.start(), range.end());
    let number = |node: &Node, cx: &mut ReadCx| {
        let size = match node.kind {
            NodeKind::Float(size) => size,
            NodeKind::Int(size) => size as f64,
            _ => {
                cx.wrong_type(node, "a number");
                return None;
            }
        };
        if !range.contains(&size) {
            cx.error(&node.span, message());
            return None;
        }
        Some(size)
    };
    let NodeKind::Table(entries) = &node.kind else {
        return number(node, cx).map(Sides::All);
    };
    let mut sides = Vec::new();
    let mut ok = true;
    for (key, value) in entries {
        let seg = Seg::Key(key.name.clone());
        let side = cx.within(seg, |cx| {
            if keys.is_some_and(|keys| !keys.contains(&key.name.as_str())) {
                let keys = keys.unwrap_or_default().join("`, `");
                cx.error(&key.span, format!("not a side: use `{keys}`"));
                return None;
            }
            number(value, cx)
        });
        match side {
            Some(size) => sides.push((key.name.clone(), size)),
            None => ok = false,
        }
    }
    ok.then_some(Sides::Each(sides))
}

#[cfg(feature = "json-schema")]
impl schemars::JsonSchema for Sides {
    fn schema_name() -> Cow<'static, str> {
        "Sides".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": ["number", "object"],
            "additionalProperties": { "type": "number" }
        })
    }
}
