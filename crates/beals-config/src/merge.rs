//! Three-way merge: what the GUI changed (`base` to `draft`), applied to what's in the files now
//! (`current`), which may have been edited by hand since `base`.
//!
//! Values are merged by their [`Shape`], then read back with the type's own reader. Nothing is
//! dropped or changed to make the result valid: if it doesn't read back cleanly, there's no result.
//!
//! - A value that only one side changed takes that side's version. So a draft equal to `base`
//!   gives `current`, and a `current` equal to `base` gives the draft.
//! - If both changed a value, the draft's version wins. Only the parts that can be told apart are
//!   merged: tables field by field, maps key by key and lists with ids item by item. Any other
//!   list is one value, so a pair of values is never mixed from two sides.
//! - Versions of different forms (a list and a table, or two variants of a tagged table) are one
//!   value too.
//! - An optional field that's missing means none, so removing it is a change like any other.
//! - A map entry that's missing is a value too: it isn't the same as one with every default,
//!   unless the map's [`missing_is_default`](crate::MapOptions::missing_is_default) says so. Then
//!   a missing entry is merged as one with every default, so the other side's changes to it aren't
//!   lost, and a merged entry with every default is left out.
//!
//! **Lists with ids** match items by id. If the draft deleted an item, it's deleted, even if it was
//! changed by hand. If only the hand edit deleted it, it stays deleted unless the draft changed it,
//! and then it comes back as the draft has it. An id never appears twice.
//!
//! **Order:** if the draft didn't reorder the items it shares with `base`, the result keeps
//! `current`'s order, and each item that isn't in `current` (new in the draft, or brought back)
//! goes after the item before it in the draft. If it did, the result has the draft's order, and each
//! item that isn't in the draft (added by hand) goes after the item before it in `current`. An item
//! with nothing before it goes before the item after it, or last if there's nothing at all.

use crate::patch::layout::{fields, get, resolve};
use crate::{Field, FileType, Node, Presence, ReadCx, Shape, Value};

/// Applies what changed from `base` to `draft` on top of `current`. The draft wins conflicts.
///
/// `None` if the result isn't a valid config, because it doesn't read back cleanly (an id used
/// twice in the draft, say). Nothing is ever dropped or changed to make it valid, so a result that
/// breaks a rule of the file is `None` too, not a value quietly changed to follow the rule.
pub fn rebase<T: FileType>(base: &T, draft: &T, current: &T) -> Option<T> {
    let values = (base.to_value(), draft.to_value(), current.to_value());
    merge_read(values)
}

/// Merges the three values and reads the result as a `T`.
fn merge_read<T: FileType>((base, draft, current): (Value, Value, Value)) -> Option<T> {
    let merged = merge_slot(&T::shape(), Some(&base), Some(&draft), Some(&current))?;
    read_back(&merged)
}

/// Reads `value` as a `T`. Any warning is a failure too: the only ones that can come from a value
/// are where the reader changed something to make it load.
fn read_back<T: FileType>(value: &Value) -> Option<T> {
    let mut cx = ReadCx::new();
    let read = T::from_node(&Node::from_value(value), &mut cx);
    let is_clean = cx.into_diagnostics("").is_empty();
    read.filter(|_| is_clean)
}

// ---- Values ----

/// A value that might be missing.
type Slot<'a> = Option<&'a Value>;

/// The entries of a table.
type Entries = [(String, Value)];

fn entry<'a>(entries: &'a Entries, key: &str) -> Slot<'a> {
    let found = entries.iter().find(|(name, _)| name == key);
    found.map(|(_, value)| value)
}

/// Merges one value that each of the three may or may not have. `None` is missing, which is a
/// value like any other: for an optional field, it means none.
fn merge_slot(shape: &Shape, base: Slot, draft: Slot, current: Slot) -> Option<Value> {
    if draft == base {
        return current.cloned();
    }
    if current == base || current == draft {
        return draft.cloned();
    }
    // Both changed it, differently.
    match (base, draft, current) {
        (Some(base), Some(draft), Some(current)) => Some(merge_values(shape, base, draft, current)),
        // The draft deleted it, or added it, or changed what the hand edit deleted.
        _ => draft.cloned(),
    }
}

/// Merges what all three have and all three differ in, as far as it can be told apart.
fn merge_values(shape: &Shape, base: &Value, draft: &Value, current: &Value) -> Value {
    let shape = resolve(shape, draft);
    let merged = match (&shape, base, draft, current) {
        (Shape::Map { options, .. }, Value::Table(b), Value::Table(d), Value::Table(c)) => {
            Some(merge_map(&shape, options.missing_is_default, b, d, c))
        }
        (
            Shape::Table(_) | Shape::Tagged { .. },
            Value::Table(b),
            Value::Table(d),
            Value::Table(c),
        ) => merge_record(&shape, draft, b, d, c),
        (
            Shape::List {
                item,
                id_key: Some(id_key),
                ..
            },
            Value::List(b),
            Value::List(d),
            Value::List(c),
        ) => merge_by_id(item, id_key, b, d, c),
        // Anything else is one value. So are values of different forms.
        _ => None,
    };
    merged.unwrap_or_else(|| draft.clone())
}

/// A table with fixed keys, merged field by field. `None` if it has to be one value.
fn merge_record(
    shape: &Shape,
    draft_value: &Value,
    base: &Entries,
    draft: &Entries,
    current: &Entries,
) -> Option<Value> {
    // Two variants of a tagged table are one value.
    if let Shape::Tagged { tag, .. } = shape
        && [base, current]
            .iter()
            .any(|other| entry(other, tag) != entry(draft, tag))
    {
        return None;
    }
    let fields = fields(shape, draft_value)?;
    if is_choice(fields) {
        return None;
    }
    // Keys that no field describes can't come from a type, but they must never be lost.
    let leaf = Shape::Bool;
    let mut keys: Vec<(&str, &Shape)> = fields
        .iter()
        .map(|field| (field.name, &field.shape))
        .collect();
    for (key, _) in draft.iter().chain(current).chain(base) {
        if !keys.iter().any(|(known, _)| *known == key.as_str()) {
            keys.push((key.as_str(), &leaf));
        }
    }
    let merged = keys.into_iter().filter_map(|(key, shape)| {
        let value = merge_slot(
            shape,
            entry(base, key),
            entry(draft, key),
            entry(current, key),
        );
        value.map(|value| (key.to_owned(), value))
    });
    Some(Value::Table(merged.collect()))
}

/// A table whose fields are all optional is a choice of one of them, like `{ app = … }` or
/// `{ image = … }`. Mixing the fields of two choices would give a table that's none of them.
fn is_choice(fields: &[Field]) -> bool {
    let is_optional = |field: &Field| field.presence == Presence::Optional;
    !fields.is_empty() && fields.iter().all(is_optional)
}

/// A table with any keys, merged by key. If `missing_is_default`, a missing entry is the same as
/// one with every default, so the other side's changes to it aren't lost.
fn merge_map(
    shape: &Shape,
    missing_is_default: bool,
    base: &Entries,
    draft: &Entries,
    current: &Entries,
) -> Value {
    let leaf = Shape::Bool;
    let mut names: Vec<&str> = Vec::new();
    for (key, _) in draft.iter().chain(current).chain(base) {
        if !names.contains(&key.as_str()) {
            names.push(key);
        }
    }
    let merged = names.into_iter().filter_map(|key| {
        let entry_shape = shape.map_value(key);
        let default = entry_shape
            .as_ref()
            .filter(|_| missing_is_default)
            .and_then(Shape::default_value);
        let or_default = |entries| entry(entries, key).or(default.as_ref());
        let value = merge_slot(
            entry_shape.as_ref().unwrap_or(&leaf),
            or_default(base),
            or_default(draft),
            or_default(current),
        )?;
        // A default one is the same as a missing one.
        (default.as_ref() != Some(&value)).then(|| (key.to_owned(), value))
    });
    Value::Table(merged.collect())
}

// ---- Lists with ids ----

/// The ids of a list's items, in order. `None` if an item has none or one is used twice, which no
/// valid config has.
pub(crate) fn ids<'a>(list: &'a [Value], id_key: &str) -> Option<Vec<&'a str>> {
    let mut ids: Vec<&str> = Vec::new();
    for item in list {
        let Some(Value::Str(id)) = get(item, id_key) else {
            return None;
        };
        if ids.contains(&id.as_str()) {
            return None;
        }
        ids.push(id);
    }
    Some(ids)
}

/// The item with `id`, if the list has it. `ids` are the list's ids, from [`ids`].
fn find<'a>(list: &'a [Value], ids: &[&str], id: &str) -> Slot<'a> {
    ids.iter()
        .position(|other| *other == id)
        .map(|at| &list[at])
}

/// Merges lists whose items have ids. `None` if it has to be one value.
fn merge_by_id(
    item: &Shape,
    id_key: &str,
    base: &[Value],
    draft: &[Value],
    current: &[Value],
) -> Option<Value> {
    let (b_ids, d_ids, c_ids) = (
        ids(base, id_key)?,
        ids(draft, id_key)?,
        ids(current, id_key)?,
    );

    // What happens to each item.
    let mut merged: Vec<(&str, Option<Value>)> = Vec::new();
    for id in d_ids.iter().chain(&c_ids) {
        if merged.iter().any(|(done, _)| done == id) {
            continue;
        }
        let versions = (
            find(base, &b_ids, id),
            find(draft, &d_ids, id),
            find(current, &c_ids, id),
        );
        let value = match versions {
            // The draft deleted it. That stands, even if it was changed by hand.
            (Some(_), None, _) => None,
            // Deleted by hand: that stands, unless the draft changed it.
            (Some(base), Some(draft), None) => (draft != base).then(|| draft.clone()),
            // New in the draft, and if it's new by hand too, the draft's wins.
            (None, Some(draft), _) => Some(draft.clone()),
            (None, None, Some(current)) => Some(current.clone()),
            (base, draft, current) => merge_slot(item, base, draft, current),
        };
        merged.push((*id, value));
    }
    let kept = |id: &str| {
        merged
            .iter()
            .any(|(done, value)| *done == id && value.is_some())
    };

    // Keep one order, and put the rest of the items next to the ones they were beside.
    let common = |a: &[&str], b: &[&str]| -> Vec<String> {
        let shared = a.iter().filter(|id| b.contains(id));
        shared.map(|id| (*id).to_owned()).collect()
    };
    let reordered = common(&b_ids, &d_ids) != common(&d_ids, &b_ids);
    let (first, guide) = if reordered {
        (&d_ids, &c_ids)
    } else {
        (&c_ids, &d_ids)
    };
    let mut order: Vec<&str> = first.iter().copied().filter(|id| kept(id)).collect();
    for (i, id) in guide.iter().enumerate() {
        if !kept(id) || order.contains(id) {
            continue;
        }
        let place = |other: &&str| order.iter().position(|placed| placed == other);
        let after = guide[..i].iter().rev().find_map(place);
        let before = guide[i + 1..].iter().find_map(place);
        let at = after.map(|at| at + 1).or(before).unwrap_or(order.len());
        order.insert(at, *id);
    }

    let items = order.iter().filter_map(|id| {
        let found = merged.iter().find(|(done, _)| done == id);
        found.and_then(|(_, value)| value.clone())
    });
    Some(Value::List(items.collect()))
}
