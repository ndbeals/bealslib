//! Reading a config written in Pkl. There is no writing one: a value can come from a loop, an import
//! or a parent file, so there may be no one place to change.

use std::path::Path;

use crate::diagnostic::line_and_column;
use crate::file::read_node;
use crate::{ConfigFile, Diagnostic, KeyPath, Mode, Node, Parsed, Severity, Value};

/// Reads the Pkl file at `path` as [`ConfigFile::read_with`] reads TOML: the same keys, checks,
/// defaults and `version`. A null counts as a missing key. It can import other files, but nothing
/// from the network.
///
/// Only a syntax error in the file itself has a position. Any other diagnostic is at line 1, column 1;
/// go by its path. A [`Raw`](crate::Raw) item has no text.
///
/// # Errors
///
/// Every diagnostic, if the file can't be evaluated or has any error in `mode`. The one for a failed
/// evaluation has pklr's message, without the value it shows, but a `throw` in the file can say anything.
pub fn read_pkl<T: ConfigFile>(path: &Path, mode: &Mode) -> Result<Parsed<T>, Vec<Diagnostic>> {
    let json = pklr::eval_to_json(path)
        .map_err(|error| T::clean_diagnostics(vec![failed(path, &error)], true))?;
    // A module is an object, unless its `output` says otherwise. Then the type's own check fails.
    let value = to_value(json).unwrap_or(Value::Table(Vec::new()));
    read_node(&Node::from_value(&value), "", mode).map(|(parsed, _)| parsed)
}

fn failed(path: &Path, error: &pklr::Error) -> Diagnostic {
    let (line, column) = syntax_error(path).unwrap_or((1, 1));
    // The lines after the first can show the value.
    let message = error.to_string();
    let message = message.lines().next().unwrap_or_default().to_owned();
    Diagnostic {
        severity: Severity::Error,
        line,
        column,
        path: KeyPath::default(),
        message,
    }
}

/// Where the syntax error in the file itself is, not one in a file it imports.
fn syntax_error(path: &Path) -> Option<(u32, u32)> {
    let source = std::fs::read_to_string(path).ok()?;
    let parsed = pklr::lexer::lex(&source).and_then(|tokens| pklr::parser::parse(&tokens));
    let offset = parsed.err()?.source_offset()?;
    Some(line_and_column(&source, offset))
}

/// `json` without its nulls.
fn to_value(json: serde_json::Value) -> Option<Value> {
    use serde_json::Value as Json;
    Some(match json {
        Json::Null => return None,
        Json::Bool(value) => Value::Bool(value),
        Json::Number(number) => match number.as_i64() {
            Some(int) => Value::Int(int),
            None => Value::Float(number.as_f64()?),
        },
        Json::String(text) => Value::Str(text),
        Json::Array(items) => Value::List(items.into_iter().filter_map(to_value).collect()),
        Json::Object(entries) => Value::Table(
            (entries.into_iter())
                .filter_map(|(key, value)| Some((key, to_value(value)?)))
                .collect(),
        ),
    })
}
