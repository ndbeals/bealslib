//! Parsed TOML, with the position of every key and value.

use std::borrow::Cow;
use std::ops::Range;

use toml_edit::{Document, Item, Table, TableLike, TomlError};

use crate::diagnostic::{BYTE_ORDER_MARK, line_and_column};
use crate::{Diagnostic, KeyPath, Severity, Value};

/// A value from a file. Its span is a byte range in the normalised text:
///
/// - the whole file: empty, at the start;
/// - a table with its own header: that header (`[a.b]` or `[[a]]`);
/// - a table that has no header or `{ }` of its own (such as `a` in `a.b = 1`, or when there's
///   only `[a.b]`): the first place its key appears;
/// - a list of `[[a]]` tables: from the first one's header to the last one's;
/// - anything else: the whole value.
#[derive(Clone, Debug)]
pub struct Node {
    pub span: Range<usize>,
    pub kind: NodeKind,
}

#[derive(Clone, Debug)]
pub enum NodeKind {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// A date, a time or both. No typed setting uses these, only [`Shape::Any`](crate::Shape::Any).
    Datetime(toml_edit::Datetime),
    List(Vec<Node>),
    Table(Vec<(NodeKey, Node)>),
}

#[derive(Clone, Debug)]
pub struct NodeKey {
    pub name: String,
    pub span: Range<usize>,
}

/// How deeply values can be nested. This limits only our own walk through the document and the
/// nodes it makes, not `toml_edit`, which has already parsed the whole document and frees it
/// afterwards. `toml_edit` has the same limit, but applies it separately to each header, each
/// dotted key, and `[ ]` and `{ }`. So inside `toml_edit`, dotted keys in nested `{ }` can go far
/// deeper, and nothing here limits that.
const MAX_DEPTH: usize = 80;

/// The span of a value that's nested deeper than [`MAX_DEPTH`].
struct TooDeep(Range<usize>);

/// Changes CRLF to LF and adds a missing final newline. Text that's empty, or only a byte order
/// mark, isn't changed.
///
/// A `\r` that isn't part of a CRLF pair stays, and TOML rejects it. `\r\r\n` and a final `\r`
/// also stay as they are: changing them would create a new CRLF pair, so normalising twice would
/// give a different result.
#[must_use]
pub fn normalize(text: &str) -> Cow<'_, str> {
    let mut normalized = String::new();
    let mut copied = 0;
    for (cr, _) in text.match_indices("\r\n") {
        if !text[..cr].ends_with('\r') {
            normalized.push_str(&text[copied..cr]);
            copied = cr + 1;
        }
    }
    let content = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let add_newline = !content.is_empty() && !content.ends_with(['\n', '\r']);
    if copied == 0 && !add_newline {
        return Cow::Borrowed(text);
    }
    normalized.push_str(&text[copied..]);
    if add_newline {
        normalized.push('\n');
    }
    Cow::Owned(normalized)
}

impl Node {
    /// Parses a whole file, as a table. For broken TOML, there's only ever one error, because
    /// `toml_edit` reports only the first.
    ///
    /// # Errors
    ///
    /// The diagnostics, if `text` isn't TOML or nests tables too deeply.
    pub fn parse(text: &str) -> Result<Node, Vec<Diagnostic>> {
        let text = &*normalize(text);
        let document = Document::parse(text).map_err(|e| vec![syntax_error(text, &e)])?;
        from_table(document.as_table(), 0).map_err(|TooDeep(span)| {
            let message = format!("nested too deeply: the limit is {MAX_DEPTH} levels");
            vec![file_error(text, span.start, message)]
        })
    }

    /// What this node holds, without positions: the inverse of [`Node::from_value`]. For the
    /// value of a text, parse it first: `Node::parse(text)?.to_value()`.
    #[must_use]
    pub fn to_value(&self) -> Value {
        match &self.kind {
            NodeKind::Bool(value) => Value::Bool(*value),
            NodeKind::Int(value) => Value::Int(*value),
            NodeKind::Float(value) => Value::Float(*value),
            NodeKind::Str(text) => Value::Str(text.clone()),
            NodeKind::Datetime(value) => Value::Datetime(*value),
            NodeKind::List(items) => Value::List(items.iter().map(Node::to_value).collect()),
            NodeKind::Table(entries) => Value::Table(
                (entries.iter())
                    .map(|(key, node)| (key.name.clone(), node.to_value()))
                    .collect(),
            ),
        }
    }

    /// `value` as if it had been read from a file, with empty spans.
    pub fn from_value(value: &Value) -> Node {
        let kind = match value {
            Value::Bool(v) => NodeKind::Bool(*v),
            Value::Int(v) => NodeKind::Int(*v),
            Value::Float(v) => NodeKind::Float(*v),
            Value::Str(v) => NodeKind::Str(v.clone()),
            Value::Datetime(v) => NodeKind::Datetime(*v),
            Value::List(items) => NodeKind::List(items.iter().map(Node::from_value).collect()),
            Value::Table(entries) => {
                let entries = entries.iter().map(|(name, value)| {
                    let name = name.clone();
                    (NodeKey { name, span: 0..0 }, Node::from_value(value))
                });
                NodeKind::Table(entries.collect())
            }
        };
        Node { span: 0..0, kind }
    }
}

impl NodeKind {
    /// What kind of value this is, for messages.
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            NodeKind::Bool(_) => "a boolean",
            NodeKind::Int(_) => "a whole number",
            NodeKind::Float(_) => "a decimal number",
            NodeKind::Str(_) => "a string",
            NodeKind::Datetime(_) => "a date or time",
            NodeKind::List(_) => "a list",
            NodeKind::Table(_) => "a table",
        }
    }
}

/// Uses only [`TomlError::message`], which never includes text from the file. `Display` and
/// `Debug` do, so don't use them.
fn syntax_error(text: &str, error: &TomlError) -> Diagnostic {
    let start = error.span().map_or(0, |span| span.start);
    let start = text.floor_char_boundary(start);
    let line_end = text[start..]
        .find('\n')
        .map_or(text.len(), |len| start + len);
    // In a list, the parser takes a marker for a value, so its first error can be further on.
    if let Some(marker) = first_conflict_marker(&text[..line_end]) {
        let message = "unfinished Git merge: keep the lines you want and delete Git's markers";
        file_error(text, marker, message.into())
    } else {
        file_error(text, start, error.message().into())
    }
}

/// Where the first Git conflict marker outside comments and strings is. Valid TOML never has one
/// there.
fn first_conflict_marker(text: &str) -> Option<usize> {
    let mut rest = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let mut at_line_start = true;
    while !rest.is_empty() {
        if at_line_start && starts_with_conflict_marker(rest) {
            return Some(text.len() - rest.len());
        }
        at_line_start = rest.starts_with('\n');
        rest = &rest[token_len(rest)..];
    }
    None
}

/// The length of the comment, string, unquoted text or other single character at the start of
/// `text`, which can't be empty. This matches how `toml_edit` splits up text, so that both agree
/// on what's in a string. An unfinished string ends with its line, or with the text if it's
/// multi-line.
fn token_len(text: &str) -> usize {
    if text.starts_with('#') {
        return text.find(['\r', '\n']).unwrap_or(text.len());
    }
    let mut all_quotes = ["\"\"\"", "'''", "\"", "'"].into_iter();
    let Some(quotes) = all_quotes.find(|quotes| text.starts_with(quotes)) else {
        // A quote inside unquoted text, as in `don't`, doesn't start a string.
        let ends = [
            '.', '=', ',', '[', ']', '{', '}', ' ', '\t', '#', '\r', '\n',
        ];
        return text.find(ends).map_or(text.len(), |end| end.max(1));
    };
    let multi_line = quotes.len() == 3;
    let has_escapes = quotes.starts_with('"');
    let mut len = quotes.len();
    loop {
        let rest = &text[len..];
        if let Some(after) = rest.strip_prefix(quotes) {
            // The text of a multi-line string can itself end with one or two quotes.
            let max_extra = if multi_line { 2 } else { 0 };
            let is_quote = |b: &u8| quotes.as_bytes().contains(b);
            let extra = after.bytes().take(max_extra).take_while(is_quote).count();
            return len + quotes.len() + extra;
        }
        match rest.chars().next() {
            None => return len,
            Some('\n') if !multi_line => return len,
            Some('\\') if has_escapes && rest[1..].starts_with(['\\', '"']) => len += 2,
            Some(c) => len += c.len_utf8(),
        }
    }
}

/// Whether `text` starts with one of the lines that Git adds around a merge conflict.
fn starts_with_conflict_marker(text: &str) -> bool {
    ["<<<<<<<", "|||||||", "=======", ">>>>>>>"]
        .iter()
        .filter_map(|marker| text.strip_prefix(marker))
        .any(|rest| rest.is_empty() || rest.starts_with([' ', '\n']))
}

/// An error that isn't about any one field.
fn file_error(text: &str, offset: usize, message: String) -> Diagnostic {
    let (line, column) = line_and_column(text, offset);
    Diagnostic {
        severity: Severity::Error,
        line,
        column,
        path: KeyPath::default(),
        message,
    }
}

/// A node at `depth`, unless that's too deep. `kind` isn't called if it is.
fn node(
    span: Option<Range<usize>>,
    depth: usize,
    kind: impl FnOnce() -> Result<NodeKind, TooDeep>,
) -> Result<Node, TooDeep> {
    let span = span.unwrap_or_default();
    if depth > MAX_DEPTH {
        return Err(TooDeep(span));
    }
    Ok(Node {
        span,
        kind: kind()?,
    })
}

fn from_item(item: &Item, depth: usize) -> Result<Node, TooDeep> {
    match item {
        Item::Value(value) => from_toml_value(value, depth),
        Item::Table(table) => from_table(table, depth),
        Item::ArrayOfTables(tables) => node(tables.span(), depth, || {
            let items = tables.iter().map(|table| from_table(table, depth + 1));
            Ok(NodeKind::List(items.collect::<Result<_, _>>()?))
        }),
        Item::None => unreachable!("tables don't list their empty items"),
    }
}

fn from_table(table: &Table, depth: usize) -> Result<Node, TooDeep> {
    node(table.span(), depth, || entries(table, depth))
}

fn from_toml_value(value: &toml_edit::Value, depth: usize) -> Result<Node, TooDeep> {
    node(value.span(), depth, || {
        Ok(match value {
            toml_edit::Value::Boolean(v) => NodeKind::Bool(*v.value()),
            toml_edit::Value::Integer(v) => NodeKind::Int(*v.value()),
            toml_edit::Value::Float(v) => NodeKind::Float(*v.value()),
            toml_edit::Value::String(v) => NodeKind::Str(v.value().clone()),
            toml_edit::Value::Datetime(v) => NodeKind::Datetime(*v.value()),
            toml_edit::Value::Array(items) => {
                let items = items.iter().map(|item| from_toml_value(item, depth + 1));
                NodeKind::List(items.collect::<Result<_, _>>()?)
            }
            toml_edit::Value::InlineTable(table) => entries(table, depth)?,
        })
    })
}

/// The entries of a table that's at `depth`.
fn entries(table: &dyn TableLike, depth: usize) -> Result<NodeKind, TooDeep> {
    let entries = table.iter().map(|(name, item)| {
        let key = table.get_key_value(name).map(|(key, _)| key);
        let span = key.and_then(toml_edit::Key::span).or_else(|| item.span());
        let key = NodeKey {
            name: name.into(),
            span: span.unwrap_or_default(),
        };
        Ok((key, from_item(item, depth + 1)?))
    });
    Ok(NodeKind::Table(entries.collect::<Result<_, _>>()?))
}
