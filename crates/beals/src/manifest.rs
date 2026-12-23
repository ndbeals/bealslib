//! Reads a template's manifest. `build.rs` includes this too, so it uses no other module.

use std::path::Path;
use std::{fs, io};

/// What a manifest gets from `amends "beals:/Template.pkl"`.
const SCHEMA: &str = include_str!("Template.pkl");

/// The manifest of the template in the folder `dir` as TOML: the text of `template.toml`, or what
/// `template.pkl` evaluates to.
///
/// # Errors
///
/// Fails if there is neither file or both, it cannot be read, or the Pkl is invalid.
pub fn read(dir: &Path) -> io::Result<String> {
    let (toml, pkl) = (dir.join("template.toml"), dir.join("template.pkl"));
    let failed = |path: &Path, e: String| io::Error::other(format!("{}: {e}", path.display()));
    match (toml.exists(), pkl.exists()) {
        (true, true) => Err(failed(
            &pkl,
            "there is a template.toml too; keep one".into(),
        )),
        (false, true) => evaluate(&pkl).map_err(|e| failed(&pkl, e)),
        _ => fs::read_to_string(&toml).map_err(|e| failed(&toml, e.to_string())),
    }
}

fn evaluate(path: &Path) -> Result<String, String> {
    let schema = |uri: &str| -> pklr::Result<Option<String>> {
        Ok((uri == "beals:/Template.pkl").then(|| SCHEMA.to_owned()))
    };
    let json = pklr::EvaluatorBuilder::new()
        .module_reader("beals", schema)
        .eval_to_json(path)
        .map_err(|e| {
            let line = syntax_error_line(path).map(|line| format!("line {line}: "));
            format!("{}{e}", line.unwrap_or_default())
        })?;
    let toml = to_toml(json).ok_or("evaluates to null")?;
    toml::to_string(&toml).map_err(|e| e.to_string())
}

/// Where the syntax error in the file itself is, not one in a file it imports. pklr gives no place
/// for other errors.
fn syntax_error_line(path: &Path) -> Option<usize> {
    let source = fs::read_to_string(path).ok()?;
    let parsed = pklr::lexer::lex(&source).and_then(|tokens| pklr::parser::parse(&tokens));
    let before = source.get(..parsed.err()?.source_offset()?)?;
    Some(before.matches('\n').count() + 1)
}

/// `json` as TOML, without its nulls. By hand: serde_json's `arbitrary_precision`, which beals
/// turns on, would make each number a table.
fn to_toml(json: serde_json::Value) -> Option<toml::Value> {
    use serde_json::Value;
    Some(match json {
        Value::Null => return None,
        Value::Bool(value) => value.into(),
        Value::Number(number) => match number.as_i64() {
            Some(int) => int.into(),
            None => number.as_f64()?.into(),
        },
        Value::String(text) => text.into(),
        Value::Array(items) => items
            .into_iter()
            .filter_map(to_toml)
            .collect::<Vec<_>>()
            .into(),
        Value::Object(entries) => entries
            .into_iter()
            .filter_map(|(key, value)| Some((key, to_toml(value)?)))
            .collect::<toml::Table>()
            .into(),
    })
}
