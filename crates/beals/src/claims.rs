//! What only one template may write, and how a key gets from the templates that had it to the one that claims it.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use beals_config::{KeyPath, Seg};
use toml::{Table, Value};
use toml_edit::{DocumentMut, Item, TableLike};

use crate::merge::{Choice, Conflict, Decisions, Kind, Note, NoteKind, What};
use crate::once::{Extent, remove_toml};

/// The first of `claims` that `files` have, as a message names it.
pub(crate) fn first_in(
    claims: &BTreeMap<String, Extent>,
    files: &BTreeMap<String, String>,
) -> Option<String> {
    claims.iter().find_map(|(path, extent)| {
        let text = files.get(path)?;
        match extent {
            Extent::File => Some(path.clone()),
            Extent::Keys(keys) => {
                let key = keys.iter().find(|key| has(path, text, key))?;
                Some(format!("{} in {path}", shown(key)))
            }
        }
    })
}

/// Whether the TOML or JSON file `text` at `path` has `key`.
pub(crate) fn has(path: &str, text: &str, key: &[String]) -> bool {
    if Kind::of(path) == Kind::Toml {
        return parse(text).is_ok_and(|table| at(&table, key).is_some());
    }
    let json: Option<serde_json::Value> = serde_json::from_str(text).ok();
    json.is_some_and(|json| key.iter().try_fold(&json, |v, part| v.get(part)).is_some())
}

/// Whether `key` is a table with nothing in it in the TOML file `text`.
pub(crate) fn has_empty_table(text: &str, key: &[String]) -> bool {
    parse(text).is_ok_and(|table| {
        at(&table, key).is_some_and(|value| value.as_table().is_some_and(Table::is_empty))
    })
}

/// The sides of a TOML merge after [`hand_over`], with what it decided itself.
pub(crate) struct HandedOver {
    pub base: String,
    pub ours: String,
    pub new: String,
    pub notes: Vec<Note>,
    pub conflicts: Vec<Conflict>,
}

/// Prepares the merge of `new`, the render of the template that claims `keys`, into the project's file `ours`. A key that
/// the template did not have before (`had`, its own last render) and that `given`, the last renders of others, had is taken
/// as a whole: replaced with nothing left over if the project has only values it was given, kept as a conflict if it has
/// others, and not brought back if it is gone. `base` is what the merge would start from otherwise.
///
/// # Errors
///
/// Fails if one of the texts is not valid TOML.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hand_over(
    path: &str,
    keys: &[Vec<String>],
    given: &[&str],
    had: &str,
    base: &str,
    ours: &str,
    new: &str,
    decisions: &Decisions,
) -> Result<HandedOver> {
    let edited = |text: &str| {
        text.parse::<DocumentMut>()
            .with_context(|| format!("{path}: not valid TOML"))
    };
    let read = |text: &str| parse(text).with_context(|| format!("{path}: not valid TOML"));
    let (mut base_doc, mut ours_doc, mut new_doc) = (edited(base)?, edited(ours)?, edited(new)?);
    let (had, mine, theirs) = (read(had)?, read(ours)?, read(new)?);
    let given: Vec<Table> = given.iter().map(|text| read(text)).collect::<Result<_>>()?;
    let mut notes = Vec::new();
    let mut conflicts = Vec::new();
    for key in keys {
        let olds: Vec<&Value> = given.iter().filter_map(|table| at(table, key)).collect();
        let Some(new) = at(&theirs, key) else {
            continue;
        };
        if olds.is_empty() || at(&had, key).is_some() {
            continue;
        }
        let name = shown(key);
        let mut note = |kind, detail| {
            notes.push(Note {
                kind,
                path: path.to_owned(),
                detail: format!("{name}: {detail}"),
            });
        };
        let Some(mine) = at(&mine, key) else {
            remove_toml(&mut new_doc, key);
            note(
                NoteKind::Deleted,
                format!("stays deleted (template: {new})"),
            );
            continue;
        };
        if mine == new {
            continue;
        }
        if !only_given(mine, &olds) {
            let id = format!("{path}#{name}");
            let choice = decisions.get(&id).copied();
            conflicts.push(Conflict {
                id,
                path: path.to_owned(),
                what: What::Key {
                    key: name.clone(),
                    base: Some(olds[0].to_string()),
                    yours: mine.to_string(),
                    template: new.to_string(),
                },
            });
            if choice != Some(Choice::Template) {
                remove_toml(&mut new_doc, key);
                if !matches!(choice, Some(Choice::Yours | Choice::Both)) {
                    note(
                        NoteKind::Conflict,
                        format!("kept {mine} (template changed it to {new})"),
                    );
                }
                continue;
            }
        }
        // The merge itself never deletes a key. With what is left as its base, the template's values win.
        prune(&mut ours_doc, key, new);
        if let Some(item) = item_at(&mut ours_doc, key).cloned() {
            insert(&mut base_doc, key, item);
        }
    }
    Ok(HandedOver {
        base: base_doc.to_string(),
        ours: ours_doc.to_string(),
        new: new_doc.to_string(),
        notes,
        conflicts,
    })
}

/// Whether every value in `mine` is one that `olds`, taken together, had in the same place.
fn only_given(mine: &Value, olds: &[&Value]) -> bool {
    let Value::Table(table) = mine else {
        return olds.contains(&mine);
    };
    table.iter().all(|(key, value)| {
        let olds: Vec<&Value> = olds.iter().filter_map(|old| old.get(key)).collect();
        only_given(value, &olds)
    })
}

/// Removes from the table at `key` what `new` does not have.
fn prune(doc: &mut DocumentMut, key: &[String], new: &Value) {
    if let (Some(item), Value::Table(new)) = (item_at(doc, key), new)
        && let Some(table) = item.as_table_like_mut()
    {
        prune_table(table, new);
    }
}

fn prune_table(table: &mut dyn TableLike, new: &Table) {
    let gone: Vec<String> = table
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| !new.contains_key(key))
        .collect();
    for key in gone {
        table.remove(&key);
    }
    for (key, item) in table.iter_mut() {
        if let (Some(table), Some(Value::Table(new))) =
            (item.as_table_like_mut(), new.get(key.get()))
        {
            prune_table(table, new);
        }
    }
}

fn item_at<'a>(doc: &'a mut DocumentMut, key: &[String]) -> Option<&'a mut Item> {
    key.iter().try_fold(doc.as_item_mut(), |item, part| {
        item.as_table_like_mut()?.get_mut(part)
    })
}

fn insert(doc: &mut DocumentMut, key: &[String], item: Item) {
    let Some((last, parents)) = key.split_last() else {
        return;
    };
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    for part in parents {
        let next = table
            .entry(part)
            .or_insert_with(|| Item::Table(toml_edit::Table::new()));
        match next.as_table_like_mut() {
            Some(next) => table = next,
            None => return,
        }
    }
    table.insert(last, item);
}

fn parse(text: &str) -> Result<Table> {
    Ok(toml::from_str(text)?)
}

fn at<'a>(table: &'a Table, key: &[String]) -> Option<&'a Value> {
    let (first, rest) = key.split_first()?;
    rest.iter()
        .try_fold(table.get(first)?, |value, part| value.get(part))
}

/// `key` as the notes and conflicts of a merge write it.
fn shown(key: &[String]) -> String {
    KeyPath(key.iter().cloned().map(Seg::Key).collect()).to_string()
}
