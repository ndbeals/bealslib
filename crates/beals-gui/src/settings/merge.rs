//! Merging a table whose fields are all optional by its fields.

use beals_config::{
    Field, KeyPath, MergeNote, MergeRules, NoteKind, Presence, Seg, Shape, Value, merge,
};

use super::values::{at, child_at, put};

/// Prepares a merge of what changed from `base` to `draft` into `current`. beals-config takes a table whose fields are
/// all optional as one value, as it may be a choice of one of them. Where `edited` says that the user changed only
/// fields of it, only those win: `draft` gets the others from `current`, and `base` the whole table, so that nothing in
/// it is left to settle. One that was written as a whole stays one value, and so does one inside a list, whose items
/// may have moved.
pub fn by_field(
    base: &mut Value,
    draft: &mut Value,
    current: &Value,
    shape: &Shape,
    edited: &[KeyPath],
) -> Vec<MergeNote> {
    let mut tables: Vec<&[Seg]> = edited
        .iter()
        .flat_map(|path| (0..path.0.len()).map(|len| &path.0[..len]))
        .filter(|table| table.iter().all(|seg| matches!(seg, Seg::Key(_))))
        .filter(|table| !edited.iter().any(|path| table.starts_with(&path.0)))
        .collect();
    // An inner one is settled when the one around it is merged.
    tables.sort_by_key(|table| std::cmp::Reverse(table.len()));
    let mut notes = Vec::new();
    for table in tables {
        let Some(now @ Value::Table(_)) = at(current, table).cloned() else {
            continue;
        };
        let Some(child) = child_at(shape, draft, table) else {
            continue;
        };
        if at(draft, table).is_none() {
            // It was made for a setting, and went when that was reset. That is no reason to delete what is new in it.
            if at(base, table).is_none_or(|base| *base == now) {
                continue;
            }
            put(draft, shape, table, Some(child.start()));
        }
        let Some(from) = at(draft, table) else {
            continue;
        };
        let table_shape = child.shape.for_value(from);
        let is_optional = |field: &Field| field.presence == Presence::Optional;
        // None for a map: beals-config merges that by its keys, and so it does a table without fields.
        let fields = table_shape.fields_for(from).unwrap_or_default();
        let is_choice = !fields.is_empty() && fields.iter().all(is_optional);
        if !is_choice {
            continue;
        }
        for field in fields {
            let mut path = table.to_vec();
            path.push(Seg::Key(field.name.to_owned()));
            let new = if edited.iter().any(|other| other.0.starts_with(&path)) {
                let versions = [&*base, &*draft, current].map(|value| at(value, &path).cloned());
                merged(&field.shape, versions, &path, &mut notes)
            } else {
                at(current, &path).cloned()
            };
            put(draft, shape, &path, new);
        }
        put(base, shape, table, Some(now));
    }
    notes
}

/// One field that the user changed.
fn merged(
    shape: &Shape,
    versions: [Option<Value>; 3],
    path: &[Seg],
    notes: &mut Vec<MergeNote>,
) -> Option<Value> {
    if let [Some(base), Some(draft), Some(current)] = &versions {
        let merged = merge(base, draft, current, shape, &MergeRules::default());
        notes.extend(merged.notes.into_iter().map(|note| MergeNote {
            path: KeyPath([path, &note.path.0].concat()),
            ..note
        }));
        return Some(merged.value);
    }
    let [base, draft, current] = versions;
    if draft == base {
        return current;
    }
    if current != base && current != draft {
        notes.push(MergeNote {
            path: KeyPath(path.to_vec()),
            kind: NoteKind::Conflict,
        });
    }
    draft
}
