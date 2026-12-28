//! Key-by-key TOML merge, by `beals-config`'s rules and patcher.

use std::collections::HashSet;

use ::toml::Table;
use anyhow::{Context, Result, anyhow, ensure};
use beals_config::{
    Conflicts, Deletions, KeyPath, MergeRules, Node, PatchError, Seg, Shape, Value,
    patch_from_template,
};

use super::{Choice, Conflict, Decisions, Merged, Note, NoteKind, What, merge_text};

/// Merges the template's change from `base` to `new` into `current`, keeping the project's text. A
/// key both changed keeps the project's value unless `decisions` has the conflict's id
/// (`path#dotted.key`) as `Template`. Only values are merged: one `Kept` note says when the template
/// changed only comments or layout, or when a whole-line comment it added or reworded did not come
/// along with its value changes. No note for a comment it only removed next to a value change, or for
/// one at the end of a line. A `#` line inside a multi-line string counts as a comment.
///
/// # Errors
///
/// Fails if `base`, `current` or `new` is not valid TOML, or if the change cannot be made in
/// `current`'s layout.
pub fn merge_toml(
    path: &str,
    base: &str,
    current: &str,
    new: &str,
    decisions: &Decisions,
) -> Result<Merged> {
    let parse = |text: &str, what: &str| parse(text).with_context(|| format!("{path}: {what}"));
    let (base_t, base_v) = parse(base, "the template's last render is not valid TOML")?;
    let (current_t, current_v) = parse(current, "the file is not valid TOML")?;
    let (new_t, mut new_v) = parse(new, "the template is not valid TOML")?;

    let rules = MergeRules {
        conflicts: Conflicts::KeepCurrent,
        deletions: Deletions::Report,
        by_field: false,
    };
    let merged = beals_config::merge(&base_v, &new_v, &current_v, &Shape::Any, &rules);
    let mut value = merged.value;
    let mut notes = Vec::new();
    let mut conflicts = Vec::new();
    for found in merged.notes {
        let key = found.path.to_string();
        let shown = |table| shown(table, &found.path);
        let (kind, detail) = match found.kind {
            beals_config::NoteKind::Conflict => {
                let id = format!("{path}#{key}");
                let choice = decisions.get(&id);
                let (was, yours, template) = (
                    shown(&base_t),
                    shown(&current_t).unwrap_or_default(),
                    shown(&new_t).unwrap_or_default(),
                );
                let change = if was.is_none() {
                    "adds"
                } else {
                    "changed it to"
                };
                let detail = format!("kept {yours} (template {change} {template})");
                conflicts.push(Conflict {
                    id,
                    path: path.to_owned(),
                    what: What::Key {
                        key: key.clone(),
                        base: was,
                        yours,
                        template,
                    },
                });
                match choice {
                    Some(Choice::Template) => {
                        let theirs = at(&mut new_v, &found.path);
                        let ours = at(&mut value, &found.path);
                        let (ours, theirs) = ours
                            .zip(theirs)
                            .with_context(|| format!("{path}: {key} is not on both sides"))?;
                        ours.clone_from(theirs);
                        continue;
                    }
                    Some(Choice::Yours | Choice::Both) => continue,
                    Some(Choice::Leave) | None => (NoteKind::Conflict, detail),
                }
            }
            beals_config::NoteKind::StaysDeleted => {
                let template = shown(&new_t).unwrap_or_default();
                let detail = format!("stays deleted (template: {template})");
                (NoteKind::Deleted, detail)
            }
            beals_config::NoteKind::Removed => (
                NoteKind::Removed,
                "removed from the template, left in place".to_owned(),
            ),
        };
        notes.push(Note {
            kind,
            path: path.to_owned(),
            detail: format!("{key}: {detail}"),
        });
    }

    let content = if value == current_v {
        current.to_owned()
    } else if current.trim().is_empty() && value == new_v {
        new.to_owned()
    } else {
        // Lines both sides changed in one value, such as an array with comments.
        let merge_lines = |base: &str, ours: &str, theirs: &str| {
            let merged = merge_text(path, base, ours, theirs, &Decisions::new()).ok()?;
            merged.notes.is_empty().then_some(merged.content)
        };
        let content = patch_from_template(current, &current_v, &value, base, new, &merge_lines)
            .map_err(|e| match e {
                PatchError::Layout { line } => anyhow!(
                    "{path}: the template's change does not fit the layout at line {line}; make it by hand or simplify that part"
                ),
                _ => anyhow!("{path}: the template's change cannot be merged in"),
            })?;
        // Never hand back a file that does not hold what was merged.
        let (_, written) = parse(&content, "the merged file is not valid TOML")?;
        ensure!(
            written == value,
            "{path}: the template's change cannot be merged in"
        );
        content
    };
    if comments_lost(base, current, &content) {
        notes.push(Note {
            kind: NoteKind::Kept,
            path: path.to_owned(),
            detail: "a comment of yours went with a value the template replaced".to_owned(),
        });
    }
    if base != new && !base.is_empty() {
        let detail = if base_t == new_t && current != new {
            Some("the template changed only comments or layout here; nothing was applied")
        } else if comments_lost(base, new, &content) {
            Some("the template's comment changes in this file were not applied")
        } else {
            None
        };
        if let Some(detail) = detail {
            notes.push(Note {
                kind: NoteKind::Kept,
                path: path.to_owned(),
                detail: detail.to_owned(),
            });
        }
    }
    Ok(Merged {
        content,
        notes,
        conflicts,
    })
}

/// What `text` holds: to show, and to merge.
fn parse(text: &str) -> Result<(Table, Value)> {
    let table = ::toml::from_str(text)?;
    let node = Node::parse(text).map_err(|problems| {
        let messages: Vec<String> = problems.into_iter().map(|p| p.message).collect();
        anyhow!(messages.join("; "))
    })?;
    Ok((table, node.to_value()))
}

/// The value at `path`, as TOML text.
fn shown(table: &Table, path: &KeyPath) -> Option<String> {
    let mut keys = path.0.iter().map(|seg| match seg {
        Seg::Key(key) => Some(key.as_str()),
        Seg::Index(_) => None,
    });
    let first = table.get(keys.next()??)?;
    keys.try_fold(first, |value, key| value.get(key?))
        .map(ToString::to_string)
}

/// The value at `path`. The merge never looks inside a list, so there is no index in it.
fn at<'a>(value: &'a mut Value, path: &KeyPath) -> Option<&'a mut Value> {
    path.0
        .iter()
        .try_fold(value, |value, seg| match (value, seg) {
            (Value::Table(entries), Seg::Key(key)) => {
                let found = entries.iter_mut().find(|(name, _)| name == key);
                found.map(|(_, value)| value)
            }
            _ => None,
        })
}

/// Whether `new`, one side's text, has a whole-line comment that `base` and the `merged` text both lack. Comments at
/// the end of a line are not looked at.
pub(crate) fn comments_lost(base: &str, new: &str, merged: &str) -> bool {
    let known: HashSet<&str> = [base, merged].into_iter().flat_map(comment_lines).collect();
    comment_lines(new).any(|line| !known.contains(line))
}

fn comment_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('#'))
}
