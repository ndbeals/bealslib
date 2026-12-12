//! Key-by-key TOML merge: edits the project's document, compares values as parsed TOML.

use ::toml::{Table, Value};
use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Item, Key, TableLike};

use super::{Merged, Note, NoteKind};

/// Merges the template's change from `base` to `new` into `current`, keeping the project's text.
pub fn merge_toml(path: &str, base: &str, current: &str, new: &str) -> Result<Merged> {
    let parse = |text: &str, what: &str| -> Result<Table> {
        ::toml::from_str(text).with_context(|| format!("{path}: {what} is not valid TOML"))
    };
    let (base_v, current_v, new_v) = (
        parse(base, "the template's last render")?,
        parse(current, "the file")?,
        parse(new, "the template")?,
    );
    let mut doc: DocumentMut = current
        .parse()
        .with_context(|| format!("{path}: the file is not valid TOML"))?;
    let new_doc: DocumentMut = new
        .parse()
        .with_context(|| format!("{path}: the template is not valid TOML"))?;

    let mut merge = Merge {
        path,
        keys: Vec::new(),
        notes: Vec::new(),
        changed: false,
    };
    merge.table(
        doc.as_table_mut(),
        false,
        new_doc.as_table(),
        Some(&base_v),
        &current_v,
        &new_v,
    );
    if !merge.changed {
        return Ok(Merged {
            content: current.to_owned(),
            notes: merge.notes,
        });
    }
    let content = doc.to_string();
    // Never hand back a file that would not parse.
    parse(&content, "the merged file")?;
    Ok(Merged {
        content,
        notes: merge.notes,
    })
}

struct Merge<'a> {
    path: &'a str,
    keys: Vec<String>,
    notes: Vec<Note>,
    changed: bool,
}

impl Merge<'_> {
    /// `cur` is the project's table (`inline` if written `{ .. }`), `tmpl` the template's;
    /// `base`, `cur_v` and `new_v` are the same tables as plain values.
    fn table(
        &mut self,
        cur: &mut dyn TableLike,
        inline: bool,
        tmpl: &dyn TableLike,
        base: Option<&Table>,
        cur_v: &Table,
        new_v: &Table,
    ) {
        for (k, new_item) in tmpl.iter() {
            let Some(nv) = new_v.get(k) else { continue };
            let bv = base.and_then(|b| b.get(k));
            self.keys.push(k.to_owned());
            match cur_v.get(k) {
                None => {
                    if bv.is_none() {
                        self.insert(cur, inline, tmpl.key(k).expect("key of an entry"), new_item);
                    } else if bv != Some(nv) {
                        self.note(NoteKind::Deleted, format!("stays deleted (template: {nv})"));
                    }
                }
                Some(cv) => {
                    let cur_item = cur.get_mut(k).expect("parsed the same text");
                    match (cv, nv) {
                        // A table in both: merge inside it, whatever shape the project wrote it in.
                        (Value::Table(ct), Value::Table(nt))
                            if new_item.is_table() && cur_item.is_table_like() =>
                        {
                            let inline = cur_item.is_inline_table();
                            let bt = bv.and_then(Value::as_table);
                            let cur_t = cur_item.as_table_like_mut().expect("checked");
                            let new_t = new_item.as_table_like().expect("checked");
                            self.table(cur_t, inline, new_t, bt, ct, nt);
                        }
                        _ if cv == nv || bv == Some(nv) => {}
                        _ if bv == Some(cv) => {
                            replace(cur_item, new_item);
                            self.changed = true;
                        }
                        _ if bv.is_none() => self.note(
                            NoteKind::Conflict,
                            format!("kept {cv} (template adds {nv})"),
                        ),
                        _ => self.note(
                            NoteKind::Conflict,
                            format!("kept {cv} (template changed it to {nv})"),
                        ),
                    }
                }
            }
            self.keys.pop();
        }
        for k in base.into_iter().flat_map(Table::keys) {
            if !new_v.contains_key(k) && cur_v.contains_key(k) {
                self.keys.push(k.to_owned());
                self.note(
                    NoteKind::Removed,
                    "removed from the template, left in place".into(),
                );
                self.keys.pop();
            }
        }
    }

    fn insert(&mut self, cur: &mut dyn TableLike, inline: bool, key: &Key, item: &Item) {
        let mut item = item.clone();
        unposition(&mut item);
        if inline {
            let Ok(mut value) = item.into_value() else {
                return;
            };
            // A comment from the template would swallow the closing brace.
            value.decor_mut().clear();
            item = Item::Value(value);
        }
        // The template's key carries the comment above it.
        cur.entry_format(key).or_insert(item);
        self.changed = true;
    }

    fn note(&mut self, kind: NoteKind, what: String) {
        let key = self
            .keys
            .iter()
            .map(|k| Key::new(k.as_str()).display_repr().into_owned())
            .collect::<Vec<_>>()
            .join(".");
        self.notes.push(Note {
            kind,
            path: self.path.to_owned(),
            detail: format!("{key}: {what}"),
        });
    }
}

/// Puts the template's item in place of the project's, keeping a value's decor (spacing, comment).
fn replace(cur: &mut Item, new: &Item) {
    let mut item = new.clone();
    unposition(&mut item);
    if let Some(old) = cur.as_value() {
        // A value may sit in an inline table, so the replacement stays a value.
        if let Ok(mut value) = item.into_value() {
            *value.decor_mut() = old.decor().clone();
            *cur = Item::Value(value);
        }
    } else {
        *cur = item;
    }
}

/// Copied tables have positions from the template's text; clear them so they follow existing tables.
fn unposition(item: &mut Item) {
    let tables: Vec<&mut toml_edit::Table> = match item {
        Item::Table(t) => vec![t],
        Item::ArrayOfTables(a) => a.iter_mut().collect(),
        _ => return,
    };
    for t in tables {
        t.set_position(None);
        t.iter_mut().for_each(|(_, i)| unposition(i));
    }
}
