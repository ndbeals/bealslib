//! Parts of a template's files that its manifest names: what it gives a project once, which is the project's own from
//! then on, and what it claims.

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail, ensure};
use toml::Value;
use toml_edit::{DocumentMut, Item, TableLike};

use crate::merge::Kind;

type Json = serde_json::Map<String, serde_json::Value>;

/// What an entry of `[once]` or `[claims]` in a manifest is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Extent {
    /// The whole file.
    File,
    /// These keys of a TOML or JSON file, each with everything below it.
    Keys(Vec<Vec<String>>),
}

/// Reads `section` (`once` or `claims`) of `template`: a file's path to `true` or a list of dotted keys. `updated` says
/// whether the template has a file at a path that `update` looks at.
///
/// # Errors
///
/// Fails if an entry is neither, names no such file, or has a key that is invalid or in a file that is
/// not merged by key.
pub fn parse_extents(
    template: &str,
    section: &str,
    value: Option<Value>,
    updated: impl Fn(&str) -> bool,
) -> Result<BTreeMap<String, Extent>> {
    let entries = match value {
        None => return Ok(BTreeMap::new()),
        Some(Value::Table(entries)) => entries,
        Some(_) => bail!("{template}: [{section}] must be a table"),
    };
    entries
        .into_iter()
        .map(|(path, value)| {
            let extent = parse(&path, value, &updated)
                .with_context(|| format!("{template}: [{section}]: {path}"))?;
            Ok((path, extent))
        })
        .collect()
}

fn parse(path: &str, value: Value, updated: &impl Fn(&str) -> bool) -> Result<Extent> {
    // Entries are looked up by the rendered path.
    ensure!(!path.contains("{{"), "the path must not hold variables");
    ensure!(
        updated(path),
        "no such file in the template, or it is in a [[repeat]] folder, which is only ever given once"
    );
    let keys = match value {
        Value::Boolean(true) => return Ok(Extent::File),
        Value::Array(keys) if !keys.is_empty() => keys,
        _ => bail!("must be true (the whole file) or a non-empty list of keys"),
    };
    ensure!(
        matches!(Kind::of(path), Kind::Toml | Kind::Json),
        "only TOML and JSON files have keys; use true for the whole file"
    );
    let keys = keys.iter().map(|key| {
        let key = key.as_str().context("keys must be strings")?;
        let parts = toml_edit::Key::parse(key).map_err(|e| anyhow!("key {key:?}: {e}"))?;
        Ok(parts.iter().map(|part| part.get().to_owned()).collect())
    });
    Ok(Extent::Keys(keys.collect::<Result<_>>()?))
}

/// `base` and `new` without those of `keys` that `base` or the project's file `ours` has, so that a
/// merge neither changes nor reports them. Both as they are if a file does not parse: the merge says so.
pub(crate) fn without_given(
    path: &str,
    keys: &[Vec<String>],
    base: &str,
    ours: &str,
    new: &str,
) -> (String, String) {
    let stripped = match Kind::of(path) {
        Kind::Toml => strip_toml(keys, base, ours, new),
        _ => strip_json(keys, base, ours, new),
    };
    stripped.unwrap_or_else(|| (base.to_owned(), new.to_owned()))
}

fn strip_toml(keys: &[Vec<String>], base: &str, ours: &str, new: &str) -> Option<(String, String)> {
    let parse = |text: &str| text.parse::<DocumentMut>().ok();
    let (mut base, mut ours, mut new) = (parse(base)?, parse(ours)?, parse(new)?);
    for key in keys {
        // Not `||`: each must go from `base` too.
        if remove_toml(&mut base, key) | remove_toml(&mut ours, key) {
            remove_toml(&mut new, key);
        }
    }
    Some((base.to_string(), new.to_string()))
}

pub(crate) fn remove_toml(doc: &mut DocumentMut, key: &[String]) -> bool {
    let Some((last, parents)) = key.split_last() else {
        return false;
    };
    let root: &mut dyn TableLike = doc.as_table_mut();
    parents
        .iter()
        .try_fold(root, |table, part| {
            table.get_mut(part).and_then(Item::as_table_like_mut)
        })
        .is_some_and(|table| table.remove(last).is_some())
}

fn strip_json(keys: &[Vec<String>], base: &str, ours: &str, new: &str) -> Option<(String, String)> {
    let parse = |text: &str| serde_json::from_str::<Json>(text).ok();
    // A first apply has no base.
    let mut base = if base.trim().is_empty() {
        Json::new()
    } else {
        parse(base)?
    };
    let (mut ours, mut new) = (parse(ours)?, parse(new)?);
    for key in keys {
        if remove_json(&mut base, key) | remove_json(&mut ours, key) {
            remove_json(&mut new, key);
        }
    }
    let text = |json: &Json| serde_json::to_string_pretty(json).ok();
    Some((text(&base)?, text(&new)?))
}

fn remove_json(root: &mut Json, key: &[String]) -> bool {
    let Some((last, parents)) = key.split_last() else {
        return false;
    };
    parents
        .iter()
        .try_fold(root, |object, part| object.get_mut(part)?.as_object_mut())
        // `remove` would move the last key into the gap.
        .is_some_and(|object| object.shift_remove(last).is_some())
}
