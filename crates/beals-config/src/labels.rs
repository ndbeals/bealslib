//! Helpers for a settings UI: the group a field belongs to, whether a value fits a shape, and
//! which values an edit changed.

use crate::file_type::NOT_EXACTLY_ONE;
use crate::merge::ids;
use crate::patch::layout::{fields, get, resolve};
use crate::{Diagnostic, Field, KeyPath, Seg, Severity, Shape, StrRule, TableShape, Value};

impl TableShape {
    /// The group of the field at `index`: its own, or else that of the nearest field before it
    /// that has one.
    #[must_use]
    pub fn group(&self, index: usize) -> Option<&'static str> {
        let before = self.fields.get(..=index)?;
        before.iter().rev().find_map(|field| field.labels.group)
    }
}

impl Shape {
    /// What this shape is for `value`: never [`Shape::Named`], and [`Shape::OneOf`] only if none of its shapes
    /// fits.
    #[must_use]
    pub fn for_value(&self, value: &Value) -> Shape {
        resolve(self, value)
    }

    /// The fields that `value` can have, if this is a table or a tagged one whose variant `value` says. Ask the
    /// shape that [`Shape::for_value`] gives.
    #[must_use]
    pub fn fields_for(&self, value: &Value) -> Option<&[Field]> {
        fields(self, value)
    }
}

// ---- check_field ----

/// Whether `value` fits `shape`, for the field at `path`: every way it doesn't, with paths
/// that start with `path`. The diagnostics have no position (line 1, column 1), since the
/// value isn't in a file yet. Their messages say what's allowed, never what the value is.
///
/// Unknown keys are errors here, and so is a map without the one entry that
/// [`MapOptions::exactly_one`](crate::MapOptions::exactly_one) asks for.
///
/// # Errors
///
/// Every diagnostic, if `value` doesn't fit `shape`.
pub fn check_field(shape: &Shape, path: &KeyPath, value: &Value) -> Result<(), Vec<Diagnostic>> {
    let mut found = Vec::new();
    check(shape, &mut path.clone(), value, &mut found);
    if found.is_empty() { Ok(()) } else { Err(found) }
}

fn error(out: &mut Vec<Diagnostic>, path: &KeyPath, message: impl Into<String>) {
    out.push(Diagnostic {
        severity: Severity::Error,
        line: 1,
        column: 1,
        path: path.clone(),
        message: message.into(),
    });
}

#[allow(
    clippy::cast_precision_loss,
    reason = "an integer in a config file is far below 2^52"
)]
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn check(shape: &Shape, path: &mut KeyPath, value: &Value, out: &mut Vec<Diagnostic>) {
    let shape = resolve(shape, value);
    match (&shape, value) {
        (Shape::Int(range), Value::Int(n)) => {
            if !range.contains(n) {
                let message = format!("must be {} to {}", range.start(), range.end());
                error(out, path, message);
            }
        }
        (Shape::Float(range), _) if number(value).is_some() => {
            let n = number(value).unwrap_or_default();
            if !n.is_finite() || !range.contains(&n) {
                let message = format!("must be {} to {}", range.start(), range.end());
                error(out, path, message);
            }
        }
        (Shape::Str(rule), Value::Str(text)) => check_str(rule, text, path, out),
        (
            Shape::Choice {
                choices,
                ignore_case,
            },
            Value::Str(text),
        ) => {
            let is_same =
                |name: &str| name == text || (*ignore_case && name.eq_ignore_ascii_case(text));
            if !choices.iter().any(|(name, _)| is_same(name)) {
                let names: Vec<&str> = choices.iter().map(|(name, _)| *name).collect();
                error(out, path, format!("use one of `{}`", names.join("`, `")));
            }
        }
        (Shape::List { item, .. }, Value::List(items)) => {
            for (i, value) in items.iter().enumerate() {
                path.0.push(Seg::Index(i));
                check(item, path, value, out);
                path.0.pop();
            }
        }
        (Shape::Table(table), Value::Table(entries)) => {
            check_table(&table.fields, entries, path, out);
        }
        (Shape::Tagged { tag, .. }, Value::Table(entries)) => {
            if let Some(fields) = fields(&shape, value) {
                check_table(fields, entries, path, out);
            } else {
                path.0.push(Seg::Key((*tag).to_owned()));
                error(out, path, "missing or not one of the variants");
                path.0.pop();
            }
        }
        (Shape::Map { keys, options, .. }, Value::Table(entries)) => {
            for (key, value) in entries {
                path.0.push(Seg::Key(key.clone()));
                match shape.map_value(key) {
                    Some(shape) => check(&shape, path, value, out),
                    None => error(out, path, keys.rule),
                }
                path.0.pop();
            }
            if options.exactly_one && entries.len() != 1 {
                error(out, path, NOT_EXACTLY_ONE);
            }
        }
        (Shape::Bool, Value::Bool(_)) | (Shape::Any, _) => {}
        // Nothing fits the value's form.
        (Shape::OneOf(_), _) => error(out, path, "not a form this field allows"),
        _ => {
            let expected = match &shape {
                Shape::Bool => "a boolean",
                Shape::Int(_) => "a whole number",
                Shape::Float(_) => "a number",
                Shape::Str(_) | Shape::Choice { .. } => "a string",
                Shape::List { .. } => "a list",
                Shape::Table(_) | Shape::Tagged { .. } | Shape::Map { .. } => "a table",
                Shape::OneOf(_) | Shape::Named(..) | Shape::Any => "another kind of value",
            };
            let found = match value {
                Value::Bool(_) => "a boolean",
                Value::Int(_) => "a whole number",
                Value::Float(_) => "a decimal number",
                Value::Str(_) => "a string",
                Value::Datetime(_) => "a date or time",
                Value::List(_) => "a list",
                Value::Table(_) => "a table",
            };
            error(out, path, format!("expected {expected}, found {found}"));
        }
    }
}

fn check_str(rule: &StrRule, text: &str, path: &KeyPath, out: &mut Vec<Diagnostic>) {
    if let Some(problem) = rule.problem(text) {
        error(out, path, problem);
    }
}

fn check_table(
    fields: &[Field],
    entries: &[(String, Value)],
    path: &mut KeyPath,
    out: &mut Vec<Diagnostic>,
) {
    for field in fields {
        path.0.push(Seg::Key(field.name.to_owned()));
        match entries.iter().find(|(key, _)| key == field.name) {
            Some((_, value)) => check(&field.shape, path, value, out),
            None if field.presence == crate::Presence::Required => error(out, path, "missing"),
            None => {}
        }
        path.0.pop();
    }
    for (key, _) in entries {
        if !fields.iter().any(|field| field.name == key) {
            path.0.push(Seg::Key(key.clone()));
            error(out, path, "not a setting here");
            path.0.pop();
        }
    }
}

// ---- changed_paths ----

/// Where `new` differs from `old`, for counting unsaved changes: the deepest place that has one
/// value on each side. Tables and maps are compared key by key, and lists with ids item by item
/// (a changed or added item is at its index in `new`, a removed one at its index in `old`). Any
/// other list is one value, and so is a list with ids whose shared items changed order, or a
/// tagged table that changed variant.
#[must_use]
pub fn changed_paths(old: &Value, new: &Value, shape: &Shape) -> Vec<KeyPath> {
    let mut out = Vec::new();
    walk(old, new, shape, &mut KeyPath::default(), &mut out);
    out
}

fn walk(old: &Value, new: &Value, shape: &Shape, path: &mut KeyPath, out: &mut Vec<KeyPath>) {
    if old == new {
        return;
    }
    let shape = resolve(shape, new);
    match (&shape, old, new) {
        (Shape::Map { .. }, Value::Table(o), Value::Table(n)) => {
            walk_entries(o, n, |key| shape.map_value(key), path, out);
        }
        (Shape::Table(_) | Shape::Tagged { .. }, Value::Table(o), Value::Table(n)) => {
            let same_variant =
                !matches!(&shape, Shape::Tagged { tag, .. } if get(old, tag) != get(new, tag));
            match fields(&shape, new).filter(|_| same_variant) {
                Some(fields) => {
                    let by_name = |key: &str| {
                        fields
                            .iter()
                            .find(|f| f.name == key)
                            .map(|f| f.shape.clone())
                    };
                    walk_entries(o, n, by_name, path, out);
                }
                None => out.push(path.clone()),
            }
        }
        (
            Shape::List {
                id_key: Some(id_key),
                ..
            },
            Value::List(o),
            Value::List(n),
        ) => match (ids(o, id_key), ids(n, id_key)) {
            (Some(old_ids), Some(new_ids)) => {
                walk_items(&old_ids, &new_ids, o, n, path, out);
            }
            _ => out.push(path.clone()),
        },
        _ => out.push(path.clone()),
    }
}

/// The keys of two tables, each as a path of its own. A key only one side has is a change.
fn walk_entries(
    old: &[(String, Value)],
    new: &[(String, Value)],
    shape_of: impl Fn(&str) -> Option<Shape>,
    path: &mut KeyPath,
    out: &mut Vec<KeyPath>,
) {
    let new_keys = new.iter().map(|(key, _)| key);
    let removed = old
        .iter()
        .map(|(key, _)| key)
        .filter(|key| !new_keys.clone().any(|k| k == *key));
    for key in new.iter().map(|(key, _)| key).chain(removed) {
        let find = |entries: &[(String, Value)]| {
            entries
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        };
        path.0.push(Seg::Key(key.clone()));
        match (find(old), find(new), shape_of(key)) {
            (Some(o), Some(n), Some(shape)) => walk(&o, &n, &shape, path, out),
            (o, n, _) if o != n => out.push(path.clone()),
            _ => {}
        }
        path.0.pop();
    }
}

fn walk_items(
    old_ids: &[&str],
    new_ids: &[&str],
    old: &[Value],
    new: &[Value],
    path: &mut KeyPath,
    out: &mut Vec<KeyPath>,
) {
    let shared = |a: &[&str], b: &[&str]| -> Vec<String> {
        a.iter()
            .filter(|id| b.contains(id))
            .map(|id| (*id).to_owned())
            .collect()
    };
    if shared(old_ids, new_ids) != shared(new_ids, old_ids) {
        out.push(path.clone());
        return;
    }
    let at = |i: usize| {
        let mut path = path.clone();
        path.0.push(Seg::Index(i));
        path
    };
    for (i, id) in new_ids.iter().enumerate() {
        let before = old_ids.iter().position(|other| other == id);
        if before.is_none_or(|j| old[j] != new[i]) {
            out.push(at(i));
        }
    }
    for (j, id) in old_ids.iter().enumerate() {
        if !new_ids.contains(id) {
            out.push(at(j));
        }
    }
}
