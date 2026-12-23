//! Lays out new text, and leaves out values that are the same as missing ones.

use std::fmt::Write as _;

use toml_edit::{Key, Value as TomlValue};

use super::trivia::{NewSection, leading_space};
use crate::{Field, Layout, Presence, Shape, TableShape, Value};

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
    let fits = |shape: &Shape| {
        matches!(shape, Shape::Any)
            || match value {
                Value::List(_) => matches!(shape, Shape::List { .. }),
                Value::Table(_) => matches!(
                    shape,
                    Shape::Table(_) | Shape::Map { .. } | Shape::Tagged { .. }
                ),
                Value::Bool(_) => matches!(shape, Shape::Bool),
                Value::Int(_) | Value::Float(_) => matches!(shape, Shape::Int(_) | Shape::Float(_)),
                Value::Str(_) => matches!(shape, Shape::Choice { .. } | Shape::Str(_)),
                // No typed shape holds a date.
                Value::Datetime(_) => false,
            }
    };
    match shape {
        Shape::Named(_, shape) => resolve(&shape(), value),
        Shape::OneOf(shapes) => {
            let mut shapes = shapes.iter().map(|shape| resolve(shape, value));
            shapes.find(fits).unwrap_or_else(|| shape.clone())
        }
        Shape::Any if matches!(value, Value::List(_)) => Shape::List {
            item: Box::new(Shape::Any),
            id_key: None,
            kind_key: None,
            fixed: false,
            shipped: None,
            variants: None,
        },
        _ => {
            shape.check_shipped();
            shape.clone()
        }
    }
}

/// The two forms of a table that has a short form, if that's what `shape` is: the short field's
/// shape, and the table's.
pub(super) fn short_form(shape: &Shape) -> Option<(&Shape, &TableShape)> {
    match shape {
        Shape::OneOf(shapes) => match &shapes[..] {
            [short, Shape::Table(table)] if table.short_form.is_some() => Some((short, table)),
            _ => None,
        },
        _ => None,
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

/// The entries of `value` in the order for new text: as they are, except for a tag that its variant
/// doesn't put [first](TableShape::tag_after). That goes after the last field that comes before it
/// in the shape. `shape` must be [resolved](resolve).
fn ordered<'a>(
    entries: &'a [(String, Value)],
    shape: &Shape,
    value: &Value,
) -> Vec<&'a (String, Value)> {
    let mut ordered: Vec<_> = entries.iter().collect();
    let (Shape::Tagged { tag, .. }, Some(fields)) = (shape, fields(shape, value)) else {
        return ordered;
    };
    let place = |key: &str| fields.iter().position(|field| field.name == key);
    let tag_place = place(tag).unwrap_or(0);
    if tag_place == 0 {
        return ordered;
    }
    if let Some(at) = ordered.iter().position(|(key, _)| key == tag) {
        let entry = ordered.remove(at);
        let before = |(key, _): &&(String, Value)| place(key).is_some_and(|i| i < tag_place);
        let after = ordered.iter().rposition(before).map_or(0, |i| i + 1);
        ordered.insert(after, entry);
    }
    ordered
}

/// The shape of `key` in `value`. `shape` must be [resolved](resolve).
fn entry_shape(shape: &Shape, value: &Value, key: &str) -> Option<Shape> {
    entry_layout(shape, value, key).map(|(shape, _)| shape)
}

/// The shape and layout of `key` in `value`. A map's entries have [`Layout::Auto`]. `shape` must
/// be [resolved](resolve).
fn entry_layout(shape: &Shape, value: &Value, key: &str) -> Option<(Shape, Layout)> {
    match fields(shape, value) {
        Some(fields) => {
            let field = fields.iter().find(|field| field.name == key);
            field.map(|field| (field.shape.clone(), field.layout))
        }
        None => shape.map_value(key).map(|shape| (shape, Layout::Auto)),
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
                    (None, Shape::Map { options, .. }) => match shape.map_value(key) {
                        Some(shape) => {
                            let value = minimal(value, &shape);
                            let missing = options.missing_is_default && is_empty(&value);
                            (value, missing)
                        }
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

/// Whether leaving out `key`, which has `value` in `table`, means the same. `shape` is the table's, and must be
/// [resolved](resolve).
pub(super) fn can_be_missing(value: &Value, table: &Value, key: &str, shape: &Shape) -> bool {
    if let Some(fields) = fields(shape, table) {
        let mut fields = fields.iter();
        let field = fields.find(|field| field.name == key);
        return field.is_some_and(|field| is_default(&minimal(value, &field.shape), field));
    }
    let Shape::Map { options, .. } = shape else {
        return false;
    };
    let shape = shape.map_value(key);
    options.missing_is_default && shape.is_some_and(|shape| is_empty(&minimal(value, &shape)))
}

/// Whether `value` is a table with nothing in it.
pub(super) fn is_empty(value: &Value) -> bool {
    matches!(value, Value::Table(entries) if entries.is_empty())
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

/// A value's text on one line, as a new value would be written, for messages.
pub(crate) fn one_line_text(value: &Value, shape: &Shape) -> String {
    Tree::new(value, shape).one_line()
}

/// A new value whose scalars are already text.
enum Tree {
    Scalar(String),
    List {
        items: Vec<Tree>,
        /// Its items have a kind key, as actions do.
        is_tagged: bool,
    },
    Table {
        entries: Vec<(String, Tree)>,
        /// It's the table form of a [short form](TableShape::short_form), so its short field isn't
        /// a nested list.
        is_short_form: bool,
        /// It's any TOML, whose readers may not know TOML 1.1, so its `{ }` stays on one line.
        is_any: bool,
    },
}

impl Tree {
    fn new(value: &Value, shape: &Shape) -> Tree {
        let shape = resolve(shape, value);
        match value {
            Value::List(items) => {
                let (item, is_tagged) = match &shape {
                    Shape::List { item, kind_key, .. } => (&**item, kind_key.is_some()),
                    other => (other, false),
                };
                let items = items.iter().map(|value| Tree::new(value, item)).collect();
                Tree::List { items, is_tagged }
            }
            Value::Table(entries) => {
                let entry = |(key, entry): &(String, Value)| {
                    let shape = entry_shape(&shape, value, key);
                    let tree = Tree::new(entry, shape.as_ref().unwrap_or(&Shape::Bool));
                    (key_text(key), tree)
                };
                Tree::Table {
                    entries: ordered(entries, &shape, value)
                        .into_iter()
                        .map(entry)
                        .collect(),
                    is_short_form: matches!(&shape, Shape::Table(table) if table.short_form.is_some()),
                    is_any: matches!(shape, Shape::Any),
                }
            }
            Value::Bool(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Str(_)
            | Value::Datetime(_) => Tree::Scalar(scalar_text(value, &shape)),
        }
    }

    /// Whether it's a list of tagged items that isn't empty, or there's one inside it.
    fn has_tagged(&self) -> bool {
        match self {
            Tree::Scalar(_) => false,
            Tree::List { items, is_tagged } => {
                (*is_tagged && !items.is_empty()) || items.iter().any(Tree::has_tagged)
            }
            Tree::Table { entries, .. } => entries.iter().any(|(_, tree)| tree.has_tagged()),
        }
    }

    /// Whether it takes several lines even if it would fit on one.
    fn is_multi_line(&self) -> bool {
        match self {
            Tree::Scalar(_) => false,
            Tree::List { items, is_tagged } => {
                (*is_tagged && items.len() > 1) || items.iter().any(Tree::has_tagged)
            }
            Tree::Table {
                entries,
                is_short_form: true,
                ..
            } => entries.iter().any(|(_, tree)| tree.is_multi_line()),
            Tree::Table { .. } => self.has_tagged(),
        }
    }

    fn one_line(&self) -> String {
        match self {
            Tree::Scalar(text) => text.clone(),
            Tree::List { items, .. } => {
                let items: Vec<String> = items.iter().map(Tree::one_line).collect();
                format!("[{}]", items.join(", "))
            }
            Tree::Table { entries, .. } if entries.is_empty() => "{}".to_owned(),
            Tree::Table { entries, .. } => {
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
            _ if !self.is_multi_line() && spot.fits(&one_line) => return one_line,
            Tree::Table { is_any: true, .. } => return one_line,
            Tree::List { items, .. } if !items.is_empty() => {
                let lines: String = items.iter().map(|tree| line("", tree)).collect();
                ('[', lines, ']')
            }
            Tree::Table { entries, .. } if !entries.is_empty() => {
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
    /// None. This is for inside an entry of a map, such as a control.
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
    /// shape. `layout` is that of the field the table is in.
    pub fn in_entries(self, shape: &Shape, layout: Layout) -> Form {
        match (shape, layout) {
            (Shape::Map { .. }, Layout::OwnSection) => self,
            (Shape::Map { .. }, _) => Form::Inline,
            _ => self,
        }
    }
}

/// The sections for a new [minimal] value with this header name, or `None` if it goes in a line.
/// `layout` is that of its field. `form` is that of the table it's in, and `inside` the one for
/// inside the value, from [`Form::in_entries`] of that table.
pub(super) fn new_sections(
    name: &str,
    value: &Value,
    shape: &Shape,
    layout: Layout,
    form: Form,
    inside: Form,
) -> Option<Vec<NewSection>> {
    if layout == Layout::Inline || dotted(value, shape).is_some() {
        return None;
    }
    let is_record =
        |shape: &Shape| matches!(shape, Shape::Table(_) | Shape::Map { .. } | Shape::Any);
    let is_table = |value: &Value| matches!(value, Value::Table(_));
    let shape = match without_name(shape) {
        // A list of tables of any TOML gets `[[…]]` blocks, as a typed one does.
        Shape::Any if matches!(value, Value::List(items) if items.iter().all(is_table)) => {
            resolve(&Shape::Any, value)
        }
        shape => shape,
    };
    // A value that has several forms never gets a header.
    match (form, value, &shape) {
        (Form::File | Form::Block, Value::Table(_), shape) if is_record(shape) => {
            let header = format!("[{name}]\n");
            let mut sections = table_sections(header, name, value, shape, layout, inside);
            // Only the tables inside it need headers.
            if sections.len() > 1 && sections[0].lines.is_empty() {
                sections.remove(0);
            }
            Some(sections)
        }
        (_, Value::List(items), Shape::List { item, .. })
            if !items.is_empty()
                && match (form, layout) {
                    (Form::File | Form::Block, Layout::Blocks) => items.iter().all(is_table),
                    (Form::File, _) => is_record(&without_name(item)),
                    _ => false,
                } =>
        {
            let block = |value| new_block(name, value, item, inside.in_block());
            Some(items.iter().flat_map(block).collect())
        }
        _ => None,
    }
}

/// Whether new text for `value`, a field with this layout, has a list that asks for
/// [blocks](Layout::Blocks).
pub(super) fn has_blocks(value: &Value, shape: &Shape, layout: Layout) -> bool {
    let shape = resolve(shape, value);
    layout == Layout::Blocks
        || matches!(value, Value::Table(entries) if entries.iter().any(|(key, entry)| {
            entry_layout(&shape, value, key)
                .is_some_and(|(shape, layout)| has_blocks(entry, &shape, layout))
        }))
}

/// The sections for a new [minimal] table in a list of `[[…]]` blocks with this name. `form` is
/// for inside it.
pub(super) fn new_block(name: &str, value: &Value, item: &Shape, form: Form) -> Vec<NewSection> {
    let shape = resolve(item, value);
    table_sections(
        format!("[[{name}]]\n"),
        name,
        value,
        &shape,
        Layout::Auto,
        form,
    )
}

fn without_name(shape: &Shape) -> Shape {
    match shape {
        Shape::Named(_, shape) => without_name(&shape()),
        _ => shape.clone(),
    }
}

/// A table's section, then the ones for the tables inside it. `layout` is that of its field, and
/// `form` is for inside it.
fn table_sections(
    header: String,
    name: &str,
    value: &Value,
    shape: &Shape,
    layout: Layout,
    form: Form,
) -> Vec<NewSection> {
    let mut lines = Vec::new();
    let mut inner = Vec::new();
    let inside = form.in_entries(shape, layout);
    if let Value::Table(entries) = value {
        for (key, entry) in ordered(entries, shape, value) {
            let found = entry_layout(shape, value, key);
            let (entry_shape, entry_layout) = found.unwrap_or((Shape::Bool, Layout::Auto));
            let key = key_text(key);
            let entry_name = format!("{name}.{key}");
            if let Some(sections) =
                new_sections(&entry_name, entry, &entry_shape, entry_layout, form, inside)
            {
                inner.extend(sections);
            } else {
                let (key, entry, entry_shape) = match dotted(entry, &entry_shape) {
                    Some((inner, entry, shape)) => {
                        (format!("{key}.{}", key_text(inner)), entry, shape)
                    }
                    None => (key, entry, entry_shape),
                };
                let head = format!("{key} = ");
                let text = value_text(entry, &entry_shape, &Spot::after_head(&head, 0));
                lines.push((head, text));
            }
        }
    }
    let mut sections = vec![NewSection { header, lines }];
    sections.extend(inner);
    sections
}

/// For a new [minimal] map that must have [exactly one](crate::MapOptions::exactly_one) entry,
/// and has: that entry's key, value and shape. It's written as a dotted key, as in
/// `rule.cel = "…"`.
pub(super) fn dotted<'a>(value: &'a Value, shape: &Shape) -> Option<(&'a str, &'a Value, Shape)> {
    let shape = resolve(shape, value);
    let (Shape::Map { options, .. }, Value::Table(entries)) = (&shape, value) else {
        return None;
    };
    match &entries[..] {
        [(key, entry)] if options.exactly_one => Some((key, entry, shape.map_value(key)?)),
        _ => None,
    }
}

// ---- Scalars ----

/// The text of a new string, number or date. Anything else is empty. A whole number that's a
/// [`Shape::Float`] is written without a fraction, as in `48`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a whole `f64` below 9e15 is exact as an `i64`"
)]
fn scalar_text(value: &Value, shape: &Shape) -> String {
    match value {
        Value::Bool(value) => value.to_string(),
        Value::Int(value) => value.to_string(),
        // Below 2^53, every whole `f64` is exact as an `i64`.
        Value::Float(value)
            if matches!(shape, Shape::Float(_)) && value.fract() == 0.0 && value.abs() < 9e15 =>
        {
            (*value as i64).to_string()
        }
        Value::Float(value) => TomlValue::from(*value).to_string(),
        Value::Str(text) if text.contains(['\\', '"']) && fits_literal(text) => {
            format!("'{text}'")
        }
        Value::Str(text) => format!("\"{}\"", escape(text, false)),
        Value::Datetime(value) => value.to_string(),
        Value::List(_) | Value::Table(_) => String::new(),
    }
}

/// The text of a string or number that replaces `old`. A string keeps its style if it can.
pub(super) fn replacement_text(old: &str, value: &Value, shape: &Shape) -> String {
    let Value::Str(text) = value else {
        return scalar_text(value, shape);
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
        scalar_text(value, shape)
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
            c if c.is_ascii_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}
