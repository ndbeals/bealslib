//! Lays out new text, and leaves out values that are the same as missing ones.

use toml_edit::{Key, Value as TomlValue};

use super::trivia::{NewSection, leading_space};
use crate::{Field, Presence, Shape, Value};

const MAX_WIDTH: usize = 100;

// ---- Shapes and defaults ----

/// The value of `key` in a table.
pub(crate) fn get<'a>(table: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Table(entries) = table else {
        return None;
    };
    let entry = entries.iter().find(|(name, _)| name == key);
    entry.map(|(_, value)| value)
}

/// What `shape` is for `value`. It's never [`Shape::Named`], and only [`Shape::OneOf`] if none of
/// its shapes fit.
pub(crate) fn resolve(shape: &Shape, value: &Value) -> Shape {
    let fits = |shape: &Shape| match value {
        Value::List(_) => matches!(shape, Shape::List { .. }),
        Value::Table(_) => matches!(
            shape,
            Shape::Table(_) | Shape::Map { .. } | Shape::Tagged { .. }
        ),
        Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_) => {
            matches!(shape, Shape::Choice(_) | Shape::Str(_))
        }
    };
    match shape {
        Shape::Named(_, shape) => resolve(&shape(), value),
        Shape::OneOf(shapes) => {
            let mut shapes = shapes.iter().map(|shape| resolve(shape, value));
            shapes.find(fits).unwrap_or_else(|| shape.clone())
        }
        _ => shape.clone(),
    }
}

/// The fields that `value` can have, if its keys are fixed. `shape` must be [resolved](resolve).
pub(crate) fn fields<'a>(shape: &'a Shape, value: &Value) -> Option<&'a [Field]> {
    match shape {
        Shape::Table(table) => Some(&table.fields),
        Shape::Tagged { tag, variants } => {
            let Some(Value::Str(name)) = get(value, tag) else {
                return None;
            };
            let variant = variants.iter().find(|(variant, _)| variant == name);
            variant.map(|(_, table)| &table.fields[..])
        }
        _ => None,
    }
}

/// The shape of `key` in `value`. `shape` must be [resolved](resolve).
fn entry_shape(shape: &Shape, value: &Value, key: &str) -> Option<Shape> {
    match fields(shape, value) {
        Some(fields) => {
            let field = fields.iter().find(|field| field.name == key);
            field.map(|field| field.shape.clone())
        }
        None => shape.map_value(key),
    }
}

/// `value` without anything that's the same as missing. That's also how to compare a value with a
/// default, because some defaults leave those out.
pub(super) fn minimal(value: &Value, shape: &Shape) -> Value {
    let shape = resolve(shape, value);
    match (value, &shape) {
        (Value::List(items), Shape::List { item, .. }) => {
            Value::List(items.iter().map(|value| minimal(value, item)).collect())
        }
        (Value::Table(entries), _) => {
            let fields = fields(&shape, value);
            let entry = |(key, value): &(String, Value)| {
                let (value, missing) = match (fields, &shape) {
                    (Some(fields), _) => match fields.iter().find(|field| field.name == key) {
                        Some(field) => {
                            let value = minimal(value, &field.shape);
                            let missing = is_default(&value, field);
                            (value, missing)
                        }
                        None => (value.clone(), false),
                    },
                    (None, Shape::Map { .. }) => match shape.map_value(key) {
                        Some(shape) => (minimal(value, &shape), false),
                        None => (value.clone(), false),
                    },
                    _ => (value.clone(), false),
                };
                (!missing).then(|| (key.clone(), value))
            };
            Value::Table(entries.iter().filter_map(entry).collect())
        }
        _ => value.clone(),
    }
}

/// Whether leaving out a field means the same as this [minimal] value.
pub(super) fn is_default(value: &Value, field: &Field) -> bool {
    match &field.presence {
        Presence::Default(default) => *value == minimal(default, &field.shape),
        Presence::Required | Presence::Optional => false,
    }
}

// ---- New values ----

/// Where a value goes.
#[derive(Clone)]
pub(super) struct Spot {
    /// The indentation of the line it starts on.
    pub indent: String,
    /// How much of that line is before it.
    pub before: usize,
    /// How much would be after it on that line, if it doesn't add any line breaks.
    pub after: usize,
}

impl Spot {
    /// A spot on a line of its own, after `head`, with `after` after it.
    pub fn after_head(head: &str, after: usize) -> Spot {
        Spot {
            indent: leading_space(head).to_owned(),
            before: width(head),
            after,
        }
    }

    /// A spot inside a value that's here. `before` and `after` are the parts of that value around
    /// it.
    pub fn inside(&self, before: &str, after: &str) -> Spot {
        let mut spot = match before.rsplit_once('\n') {
            Some((_, line)) => Spot::after_head(line, 0),
            None => Spot {
                indent: self.indent.clone(),
                before: self.before + width(before),
                after: 0,
            },
        };
        spot.after = if after.contains('\n') {
            1 // the comma
        } else {
            width(after) + self.after
        };
        spot
    }

    /// Whether `text` stays on one line here.
    pub fn fits(&self, text: &str) -> bool {
        !text.contains('\n') && self.before + width(text) + self.after <= MAX_WIDTH
    }
}

fn width(text: &str) -> usize {
    text.chars().count()
}

pub(super) fn key_text(key: &str) -> String {
    Key::new(key).to_string()
}

/// The text of a new value, which must be [minimal].
pub(super) fn value_text(value: &Value, shape: &Shape, spot: &Spot) -> String {
    Tree::new(value, shape).render(spot)
}

/// A new value whose scalars are already text.
enum Tree {
    Scalar(String),
    List(Vec<Tree>),
    Table(Vec<(String, Tree)>),
}

impl Tree {
    fn new(value: &Value, shape: &Shape) -> Tree {
        let shape = resolve(shape, value);
        match value {
            Value::List(items) => {
                let item = match &shape {
                    Shape::List { item, .. } => &**item,
                    other => other,
                };
                Tree::List(items.iter().map(|value| Tree::new(value, item)).collect())
            }
            Value::Table(entries) => {
                let entry = |(key, entry): &(String, Value)| {
                    let shape = entry_shape(&shape, value, key);
                    let tree = Tree::new(entry, shape.as_ref().unwrap_or(&Shape::Bool));
                    (key_text(key), tree)
                };
                Tree::Table(entries.iter().map(entry).collect())
            }
            Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_) => {
                Tree::Scalar(scalar_text(value))
            }
        }
    }

    fn one_line(&self) -> String {
        match self {
            Tree::Scalar(text) => text.clone(),
            Tree::List(items) => {
                let items: Vec<String> = items.iter().map(Tree::one_line).collect();
                format!("[{}]", items.join(", "))
            }
            Tree::Table(entries) if entries.is_empty() => "{}".to_owned(),
            Tree::Table(entries) => {
                let entry = |(key, tree): &(String, Tree)| format!("{key} = {}", tree.one_line());
                let entries: Vec<String> = entries.iter().map(entry).collect();
                format!("{{ {} }}", entries.join(", "))
            }
        }
    }

    fn render(&self, spot: &Spot) -> String {
        let one_line = self.one_line();
        let indent = &spot.indent;
        let line = |key: &str, tree: &Tree| {
            let head = format!("{indent}  {key}");
            let value = tree.render(&Spot::after_head(&head, 1));
            format!("{head}{value},\n")
        };
        let (open, lines, close) = match self {
            _ if spot.fits(&one_line) => return one_line,
            Tree::List(items) if !items.is_empty() => {
                let lines: String = items.iter().map(|tree| line("", tree)).collect();
                ('[', lines, ']')
            }
            Tree::Table(entries) if !entries.is_empty() => {
                let entries = entries.iter();
                let lines: String = entries
                    .map(|(key, tree)| line(&format!("{key} = "), tree))
                    .collect();
                ('{', lines, '}')
            }
            _ => return one_line,
        };
        format!("{open}\n{lines}{indent}{close}")
    }
}

// ---- New sections ----

/// Which new values in a table get headers of their own.
#[derive(Copy, Clone)]
pub(super) enum Form {
    /// Tables, and lists of records as `[[…]]` blocks.
    File,
    /// Tables. This is for inside a `[[…]]` block.
    Block,
    /// None. This is for inside an entry of a map, such as a mouse.
    Inline,
}

impl Form {
    /// The form for inside a block of a list that has this form.
    pub fn in_block(self) -> Form {
        match self {
            Form::File | Form::Block => Form::Block,
            Form::Inline => Form::Inline,
        }
    }

    /// The form for inside the tables in a table that has this form and this [resolved](resolve)
    /// shape.
    pub fn in_entries(self, shape: &Shape) -> Form {
        match shape {
            Shape::Map { .. } => Form::Inline,
            _ => self,
        }
    }
}

/// The sections for a new [minimal] value with this header name, or `None` if it goes in a line.
/// `form` is that of the table it's in, whose [resolved](resolve) shape is `parent`.
pub(super) fn new_sections(
    name: &str,
    value: &Value,
    shape: &Shape,
    form: Form,
    parent: &Shape,
) -> Option<Vec<NewSection>> {
    let inside = form.in_entries(parent);
    let is_record = |shape: &Shape| matches!(shape, Shape::Table(_) | Shape::Map { .. });
    // A value that has several forms never gets a header.
    match (form, value, &without_name(shape)) {
        (Form::File | Form::Block, Value::Table(_), shape) if is_record(shape) => {
            let mut sections = table_sections(format!("[{name}]\n"), name, value, shape, inside);
            // Only the tables inside it need headers.
            if sections.len() > 1 && sections[0].lines.is_empty() {
                sections.remove(0);
            }
            Some(sections)
        }
        (Form::File, Value::List(items), Shape::List { item, .. })
            if !items.is_empty() && is_record(&without_name(item)) =>
        {
            let block = |value| new_block(name, value, item, inside.in_block());
            Some(items.iter().flat_map(block).collect())
        }
        _ => None,
    }
}

/// The sections for a new [minimal] table in a list of `[[…]]` blocks with this name. `form` is
/// for inside it.
pub(super) fn new_block(name: &str, value: &Value, item: &Shape, form: Form) -> Vec<NewSection> {
    let shape = resolve(item, value);
    table_sections(format!("[[{name}]]\n"), name, value, &shape, form)
}

fn without_name(shape: &Shape) -> Shape {
    match shape {
        Shape::Named(_, shape) => without_name(&shape()),
        _ => shape.clone(),
    }
}

/// A table's section, then the ones for the tables inside it. `form` is for inside it.
fn table_sections(
    header: String,
    name: &str,
    value: &Value,
    shape: &Shape,
    form: Form,
) -> Vec<NewSection> {
    let mut lines = Vec::new();
    let mut inner = Vec::new();
    if let Value::Table(entries) = value {
        for (key, entry) in entries {
            let entry_shape = entry_shape(shape, value, key).unwrap_or(Shape::Bool);
            let key = key_text(key);
            let entry_name = format!("{name}.{key}");
            match new_sections(&entry_name, entry, &entry_shape, form, shape) {
                Some(sections) => inner.extend(sections),
                None => {
                    let head = format!("{key} = ");
                    let text = value_text(entry, &entry_shape, &Spot::after_head(&head, 0));
                    lines.push((head, text));
                }
            }
        }
    }
    let mut sections = vec![NewSection { header, lines }];
    sections.extend(inner);
    sections
}

// ---- Scalars ----

/// The text of a new string or number. Anything else is empty.
fn scalar_text(value: &Value) -> String {
    match value {
        Value::Bool(value) => value.to_string(),
        Value::Int(value) => value.to_string(),
        Value::Float(value) => TomlValue::from(*value).to_string(),
        Value::Str(text) if text.contains(['\\', '"']) && fits_literal(text) => {
            format!("'{text}'")
        }
        Value::Str(text) => format!("\"{}\"", escape(text, false)),
        Value::List(_) | Value::Table(_) => String::new(),
    }
}

/// The text of a string or number that replaces `old`. A string keeps its style if it can.
pub(super) fn replacement_text(old: &str, value: &Value) -> String {
    let Value::Str(text) = value else {
        return scalar_text(value);
    };
    let is_control = |c: char| c.is_ascii_control() && !matches!(c, '\t' | '\n');
    if let Some(old) = old.strip_prefix("'''")
        && !text.contains("'''")
        && !text.ends_with('\'')
        && !text.contains(is_control)
    {
        // The first line break isn't part of the string.
        let start = if old.starts_with('\n') || text.starts_with('\n') {
            "\n"
        } else {
            ""
        };
        format!("'''{start}{text}'''")
    } else if old.starts_with("'''") || old.starts_with("\"\"\"") {
        let start = if old[3..].starts_with('\n') || text.starts_with('\n') {
            "\n"
        } else {
            ""
        };
        format!("\"\"\"{start}{}\"\"\"", escape(text, true))
    } else if old.starts_with('\'') && fits_literal(text) {
        format!("'{text}'")
    } else if old.starts_with(['\'', '"']) {
        format!("\"{}\"", escape(text, false))
    } else {
        scalar_text(value)
    }
}

/// Whether `text` can be written as `'…'`.
fn fits_literal(text: &str) -> bool {
    !text.contains(|c: char| c == '\'' || (c.is_ascii_control() && c != '\t'))
}

/// `text` as it's written between `"`, or between `"""` if it can have line breaks.
fn escape(text: &str, line_breaks: bool) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' if line_breaks => out.push('\n'),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_ascii_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}
