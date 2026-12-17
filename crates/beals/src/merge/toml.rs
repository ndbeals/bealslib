//! Key-by-key TOML merge: edits the project's document, compares values as parsed TOML.

use std::collections::HashSet;

use ::toml::{Table, Value};
use anyhow::{Context, Result};
use toml_edit::{Decor, DocumentMut, Item, Key, KeyMut, TableLike};

use super::{Choice, Conflict, Decisions, Merged, Note, NoteKind, What};

/// Merges the template's change from `base` to `new` into `current`, keeping the project's text. A
/// key both changed keeps the project's value unless `decisions` has the conflict's id
/// (`path#dotted.key`) as `Template`. Only values are merged: one `Kept` note says when the template
/// changed only comments or layout, or when a whole-line comment it added or reworded did not come
/// along with its value changes. No note for a comment it only removed next to a value change, or for
/// one at the end of a line. A `#` line inside a multi-line string counts as a comment.
///
/// # Errors
///
/// Fails if `base`, `current` or `new` is not valid TOML.
pub fn merge_toml(
    path: &str,
    base: &str,
    current: &str,
    new: &str,
    decisions: &Decisions,
) -> Result<Merged> {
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
        decisions,
        keys: Vec::new(),
        notes: Vec::new(),
        conflicts: Vec::new(),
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
    let content = if merge.changed {
        keep_closing_comments(&mut doc);
        let content = doc.to_string();
        // Never hand back a file that would not parse.
        parse(&content, "the merged file")?;
        content
    } else {
        current.to_owned()
    };
    if base != new && !base.is_empty() {
        let detail = if base_v == new_v && current != new {
            Some("the template changed only comments or layout here; nothing was applied")
        } else if comments_lost(base, new, &content) {
            Some("the template's comment changes in this file were not applied")
        } else {
            None
        };
        if let Some(detail) = detail {
            merge.notes.push(Note {
                kind: NoteKind::Kept,
                path: path.to_owned(),
                detail: detail.to_owned(),
            });
        }
    }
    Ok(Merged {
        content,
        notes: merge.notes,
        conflicts: merge.conflicts,
    })
}

/// Whether `new` has a whole-line comment that `base` and the `merged` text both lack. Comments at
/// the end of a line are not looked at.
fn comments_lost(base: &str, new: &str, merged: &str) -> bool {
    let known: HashSet<&str> = [base, merged].into_iter().flat_map(comment_lines).collect();
    comment_lines(new).any(|line| !known.contains(line))
}

fn comment_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('#'))
}

struct Merge<'a> {
    path: &'a str,
    decisions: &'a Decisions,
    keys: Vec<String>,
    notes: Vec<Note>,
    conflicts: Vec<Conflict>,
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
                        self.note(
                            NoteKind::Deleted,
                            &format!("stays deleted (template: {nv})"),
                        );
                    }
                }
                Some(cv) => {
                    let (mut cur_key, cur_item) =
                        cur.get_key_value_mut(k).expect("parsed the same text");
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
                            replace(&mut cur_key, cur_item, new_item);
                            self.changed = true;
                        }
                        _ => {
                            let detail = if bv.is_none() {
                                format!("kept {cv} (template adds {nv})")
                            } else {
                                format!("kept {cv} (template changed it to {nv})")
                            };
                            let found = Found {
                                base: bv,
                                yours: cv,
                                template: nv,
                            };
                            self.conflict(&mut cur_key, cur_item, new_item, &found, &detail);
                        }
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
                    "removed from the template, left in place",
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

    /// Both sides changed the key at `self.keys`: the project's value stays, unless the template's
    /// was chosen. Only an undecided or `Leave` conflict is noted.
    fn conflict(
        &mut self,
        key: &mut KeyMut,
        cur: &mut Item,
        new_item: &Item,
        found: &Found,
        detail: &str,
    ) {
        let name = self.key();
        let id = format!("{}#{name}", self.path);
        self.conflicts.push(Conflict {
            id: id.clone(),
            path: self.path.to_owned(),
            what: What::Key {
                key: name,
                base: found.base.map(ToString::to_string),
                yours: found.yours.to_string(),
                template: found.template.to_string(),
            },
        });
        match self.decisions.get(&id) {
            Some(Choice::Template) => {
                replace(key, cur, new_item);
                self.changed = true;
            }
            Some(Choice::Yours | Choice::Both) => {}
            Some(Choice::Leave) | None => self.note(NoteKind::Conflict, detail),
        }
    }

    /// The dotted path of the key being merged, quoted where TOML needs it.
    fn key(&self) -> String {
        self.keys
            .iter()
            .map(|k| Key::new(k.as_str()).display_repr().into_owned())
            .collect::<Vec<_>>()
            .join(".")
    }

    fn note(&mut self, kind: NoteKind, what: &str) {
        self.notes.push(Note {
            kind,
            path: self.path.to_owned(),
            detail: format!("{}: {what}", self.key()),
        });
    }
}

/// The three values of a key both sides changed.
struct Found<'a> {
    base: Option<&'a Value>,
    yours: &'a Value,
    template: &'a Value,
}

/// Puts the template's item in place of the project's, keeping the project's comments and spacing.
fn replace(key: &mut KeyMut, cur: &mut Item, new: &Item) {
    let mut item = new.clone();
    unposition(&mut item);
    if cur.is_value() {
        // A value may sit in an inline table, so the replacement stays a value.
        let Ok(value) = item.into_value() else { return };
        item = Item::Value(value);
    }
    let mut lost = String::new();
    carry(cur, &mut item, &mut lost);
    if !cur.is_value() && item.is_value() {
        // A header key has no space before `=`.
        key.leaf_decor_mut().set_suffix(" ");
    }
    // Comments with nowhere to go in the template's shape go above the item.
    if !lost.is_empty() {
        let decor = match &mut item {
            Item::Table(t) => t.decor_mut(),
            Item::ArrayOfTables(a) => match a.get_mut(0) {
                Some(t) => t.decor_mut(),
                None => key.leaf_decor_mut(),
            },
            _ => key.leaf_decor_mut(),
        };
        let before = decor.prefix().and_then(|p| p.as_str()).unwrap_or("");
        decor.set_prefix(format!("{before}{lost}"));
    }
    *cur = item;
}

/// Copies decor (and table positions) from the project's item onto the template's where the
/// shapes match; collects the comments of everything else into `lost`.
fn carry(old: &Item, new: &mut Item, lost: &mut String) {
    match (old, new) {
        (Item::Value(o), Item::Value(n)) => *n.decor_mut() = o.decor().clone(),
        (Item::Table(o), Item::Table(n)) => carry_table(o, n, lost),
        (Item::ArrayOfTables(o), Item::ArrayOfTables(n)) => {
            let mut news = n.iter_mut();
            for o in o {
                match news.next() {
                    Some(n) => carry_table(o, n, lost),
                    None => table_comments(o, lost),
                }
            }
        }
        (old, _) => comments(old, lost),
    }
}

fn carry_table(o: &toml_edit::Table, n: &mut toml_edit::Table, lost: &mut String) {
    *n.decor_mut() = o.decor().clone();
    n.set_position(o.position());
    for (k, old) in o {
        let old_key = o.key(k).expect("key of an entry");
        if let Some((mut key, new)) = n.get_key_value_mut(k) {
            *key.leaf_decor_mut() = old_key.leaf_decor().clone();
            carry(old, new, lost);
        } else {
            decor_comments(old_key.leaf_decor(), lost);
            comments(old, lost);
        }
    }
}

fn comments(item: &Item, lost: &mut String) {
    match item {
        Item::Value(v) => decor_comments(v.decor(), lost),
        Item::Table(t) => table_comments(t, lost),
        Item::ArrayOfTables(a) => a.iter().for_each(|t| table_comments(t, lost)),
        Item::None => {}
    }
}

fn table_comments(t: &toml_edit::Table, lost: &mut String) {
    decor_comments(t.decor(), lost);
    for (k, item) in t {
        decor_comments(t.key(k).expect("key of an entry").leaf_decor(), lost);
        comments(item, lost);
    }
}

fn decor_comments(decor: &Decor, lost: &mut String) {
    let text = [decor.prefix(), decor.suffix()]
        .into_iter()
        .flatten()
        .filter_map(|raw| raw.as_str());
    for line in text.flat_map(str::lines).map(str::trim) {
        if line.starts_with('#') {
            lost.push_str(line);
            lost.push('\n');
        }
    }
}

/// Keeps a table's closing comment (the comment lines right under its last line, up to the first
/// blank line) above the tables the template adds after it: `toml_edit` holds that comment in the
/// next header's decor, or as the file's trailing text, so it would end up under the new tables.
/// At the end of the file the whole trailing text stays above them.
fn keep_closing_comments(doc: &mut DocumentMut) {
    // (sort key, new, shown, prefix) of every table, in the renderer's visit order.
    let mut tables = Vec::new();
    let mut last = 0;
    each_table(doc.as_table_mut(), &mut |t| {
        // Same as toml_edit's renderer: an unpositioned table sorts with the table before it.
        last = t.position().unwrap_or(last);
        let shown = !(t.is_implicit() && t.get_values().is_empty());
        tables.push((last, t.position().is_none(), shown, prefix(t).to_owned()));
    });
    let mut order: Vec<usize> = (0..tables.len()).filter(|&i| tables[i].2).collect();
    order.sort_by_key(|&i| tables[i].0);

    let mut prefixes: Vec<Option<String>> = vec![None; tables.len()];
    let mut clear_trailing = false;
    let mut prev_new = false;
    for (at, &i) in order.iter().enumerate() {
        let new = tables[i].1;
        if new && !prev_new {
            let moved = if let Some(&j) = order[at..].iter().find(|&&j| !tables[j].1) {
                let p = &tables[j].3;
                let (block, rest) = p.split_at(attached(p));
                if !block.trim().is_empty() {
                    prefixes[j] = Some(rest.to_owned());
                }
                block
            } else {
                clear_trailing = true;
                doc.trailing().as_str().unwrap_or("")
            };
            let moved = moved.trim_end();
            if !moved.is_empty() {
                let before = tables[i].3.trim_start_matches('\n');
                prefixes[i] = Some(format!("{moved}\n\n{before}"));
            }
        }
        prev_new = new;
    }

    let mut i = 0;
    each_table(doc.as_table_mut(), &mut |t| {
        if let Some(p) = prefixes[i].take() {
            t.decor_mut().set_prefix(p);
        }
        i += 1;
    });
    if clear_trailing {
        doc.set_trailing("");
    }
}

/// Calls `f` on every table that is not dotted, in the order `toml_edit`'s renderer visits them.
fn each_table(t: &mut toml_edit::Table, f: &mut impl FnMut(&mut toml_edit::Table)) {
    for (_, item) in t.iter_mut() {
        let children: Vec<&mut toml_edit::Table> = match item {
            Item::Table(t) => vec![t],
            Item::ArrayOfTables(a) => a.iter_mut().collect(),
            _ => continue,
        };
        for c in children {
            if !c.is_dotted() {
                f(c);
            }
            each_table(c, f);
        }
    }
}

fn prefix(t: &toml_edit::Table) -> &str {
    t.decor().prefix().and_then(|p| p.as_str()).unwrap_or("")
}

/// Length of the comment lines that start `prefix`, up to its first blank line.
fn attached(prefix: &str) -> usize {
    prefix
        .split_inclusive('\n')
        .take_while(|line| !line.trim().is_empty())
        .map(str::len)
        .sum()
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
