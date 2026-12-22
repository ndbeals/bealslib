//! Key-by-key JSON merge. Array items that carry a string under the tag key are matched by it;
//! every other item is matched by whole-value equality.

use std::collections::HashSet;

use anyhow::{Context, Result, bail};
use serde::Serialize as _;
use serde_json::ser::PrettyFormatter;
use serde_json::{Map, Serializer, Value};

use super::{Choice, Conflict, Decisions, Merged, Note, NoteKind, What};

type Object = Map<String, Value>;

/// Merges the template's change from `base` to `new` into `current`, keeping the project's file as
/// it is unless something changes. Numbers keep their digits (serde_json's
/// `arbitrary_precision`) but are compared by spelling: `1.0` and `1.00` differ, while `1E5` and
/// `1e5` are one number (an exponent is written `e+5`). A number the project spells differently
/// from the template counts as the project's own change. `tag` is the key that identifies array
/// items. A key both changed keeps the project's value unless `decisions` has the conflict's id
/// (`path#key`, like `a.b` or `hooks[tag].x`) as `Template`. An array item the template dropped stays
/// if one of `others`, the last renders of the other applied templates, still lists it there.
///
/// # Errors
///
/// Fails if `current` or `new` is not a JSON object, `base` is neither empty nor one, or an array
/// holds two items with the same tag.
pub fn merge_json(
    path: &str,
    tag: &str,
    base: &str,
    current: &str,
    new: &str,
    decisions: &Decisions,
    others: &[&str],
) -> Result<Merged> {
    let parse = |text: &str, what: &str, empty_ok: bool| -> Result<Object> {
        if empty_ok && text.trim().is_empty() {
            return Ok(Object::new());
        }
        match serde_json::from_str(text)
            .with_context(|| format!("{path}: {what} is not valid JSON"))?
        {
            Value::Object(map) => Ok(map),
            _ => bail!("{path}: {what} is not a JSON object"),
        }
    };
    let base = parse(base, "the template's last render", true)?;
    let mut doc = parse(current, "the file", false)?;
    let new = parse(new, "the template", false)?;

    let mut merge = Merge {
        path,
        tag,
        decisions,
        others: others
            .iter()
            .filter_map(|other| serde_json::from_str(other).ok())
            .collect(),
        keys: Vec::new(),
        notes: Vec::new(),
        conflicts: Vec::new(),
        changed: false,
    };
    merge.object(&mut doc, Some(&base), &new)?;
    let content = if merge.changed {
        render(&doc, current)?
    } else {
        current.to_owned()
    };
    Ok(Merged {
        content,
        notes: merge.notes,
        conflicts: merge.conflicts,
    })
}

struct Merge<'a> {
    path: &'a str,
    tag: &'a str,
    decisions: &'a Decisions,
    others: Vec<Value>,
    keys: Vec<String>,
    notes: Vec<Note>,
    conflicts: Vec<Conflict>,
    changed: bool,
}

impl Merge<'_> {
    fn object(&mut self, cur: &mut Object, base: Option<&Object>, new: &Object) -> Result<()> {
        for (k, nv) in new {
            self.keys.push(k.clone());
            self.entry(cur, k, base.and_then(|b| b.get(k)), nv)?;
            self.keys.pop();
        }
        for k in base.into_iter().flat_map(Object::keys) {
            if !new.contains_key(k) && cur.contains_key(k) {
                self.keys.push(k.clone());
                self.note(
                    NoteKind::Removed,
                    "removed from the template, left in place",
                );
                self.keys.pop();
            }
        }
        Ok(())
    }

    fn entry(&mut self, cur: &mut Object, k: &str, bv: Option<&Value>, nv: &Value) -> Result<()> {
        let Some(cv) = cur.get_mut(k) else {
            if bv.is_none() {
                cur.insert(k.to_owned(), nv.clone());
                self.changed = true;
            } else if bv != Some(nv) {
                self.note(
                    NoteKind::Deleted,
                    &format!("stays deleted (template: {nv})"),
                );
            }
            return Ok(());
        };
        if let (Value::Object(c), Value::Object(n)) = (&mut *cv, nv) {
            return self.object(c, bv.and_then(Value::as_object), n);
        }
        if let (Value::Array(c), Value::Array(n)) = (&mut *cv, nv) {
            let base = bv.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
            return self.array(c, base, n);
        }
        if *cv == *nv || bv == Some(nv) {
        } else if bv == Some(&*cv) {
            *cv = nv.clone();
            self.changed = true;
        } else {
            let detail = if bv.is_none() {
                format!("kept {cv} (template adds {nv})")
            } else {
                format!("kept {cv} (template changed it to {nv})")
            };
            self.conflict(cv, bv, nv, &detail);
        }
        Ok(())
    }

    fn array(&mut self, cur: &mut Vec<Value>, base: &[Value], new: &[Value]) -> Result<()> {
        for (items, what) in [
            (cur.as_slice(), "the file"),
            (base, "the template's last render"),
            (new, "the template"),
        ] {
            self.unique(items, what)?;
        }
        let tag = self.tag;
        // Untagged items the template dropped that aren't in the file: you deleted or edited them.
        let gone: Vec<&Value> = base
            .iter()
            .filter(|bi| tag_of(tag, bi).is_none() && !new.contains(bi) && !cur.contains(bi))
            .collect();
        let mut added = Vec::new();
        for nv in new {
            let Some(t) = tag_of(tag, nv) else {
                if !cur.contains(nv) && !base.contains(nv) {
                    cur.push(nv.clone());
                    added.push(nv);
                    self.changed = true;
                }
                continue;
            };
            let bi = base.iter().find(|b| tag_of(tag, b) == Some(t));
            self.keys.push(format!("[{t}]"));
            match cur.iter().position(|c| tag_of(tag, c) == Some(t)) {
                Some(i) => {
                    if let (Value::Object(c), Value::Object(n)) = (&mut cur[i], nv) {
                        self.object(c, bi.and_then(Value::as_object), n)?;
                    }
                }
                None if bi.is_none() => {
                    cur.push(nv.clone());
                    self.changed = true;
                }
                None if bi != Some(nv) => {
                    self.note(NoteKind::Deleted, "stays deleted (the template changed it)");
                }
                None => {}
            }
            self.keys.pop();
        }
        // Without a tag, an item you edited can't be told from one of your own.
        if !gone.is_empty() && !added.is_empty() {
            let list = |items: &[&Value]| {
                let items: Vec<String> = items.iter().map(ToString::to_string).collect();
                items.join(", ")
            };
            self.note(
                NoteKind::Kept,
                &format!(
                    "added {}; if you edited {}, which the template dropped, remove the one you don't want",
                    list(&added),
                    list(&gone)
                ),
            );
        }
        for bi in base {
            let t = tag_of(tag, bi);
            let in_new = new.iter().any(|n| match t {
                Some(t) => tag_of(tag, n) == Some(t),
                None => n == bi,
            });
            if in_new || self.listed_by_others(bi) {
                continue;
            }
            let at = cur.iter().position(|c| match t {
                Some(t) => tag_of(tag, c) == Some(t),
                None => c == bi,
            });
            let Some(i) = at else { continue };
            if cur[i] == *bi {
                cur.remove(i);
                self.changed = true;
                self.note(
                    NoteKind::Removed,
                    &format!("removed {bi}: the template dropped it"),
                );
            } else {
                self.note(
                    NoteKind::Removed,
                    &format!("the template dropped {bi}, but you edited it; kept"),
                );
            }
        }
        Ok(())
    }

    /// Whether another template has `item` (by its tag, else by value) in its array at `self.keys`.
    fn listed_by_others(&self, item: &Value) -> bool {
        let same = |other: &Value| match tag_of(self.tag, item) {
            Some(t) => tag_of(self.tag, other) == Some(t),
            None => other == item,
        };
        self.others.iter().any(|other| {
            let array = self.keys.iter().try_fold(other, |at, key| match at {
                Value::Array(items) => items
                    .iter()
                    .find(|i| tag_of(self.tag, i).is_some_and(|t| *key == format!("[{t}]"))),
                _ => at.get(key),
            });
            array
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().any(same))
        })
    }

    /// Both sides changed the key at `self.keys`: the project's value stays, unless the template's
    /// was chosen. Only an undecided or `Leave` conflict is noted.
    fn conflict(&mut self, cv: &mut Value, bv: Option<&Value>, nv: &Value, detail: &str) {
        let key = self.key();
        let id = format!("{}#{key}", self.path);
        self.conflicts.push(Conflict {
            id: id.clone(),
            path: self.path.to_owned(),
            what: What::Key {
                key,
                base: bv.map(ToString::to_string),
                yours: cv.to_string(),
                template: nv.to_string(),
            },
        });
        match self.decisions.get(&id) {
            Some(Choice::Template) => {
                *cv = nv.clone();
                self.changed = true;
            }
            Some(Choice::Yours | Choice::Both) => {}
            Some(Choice::Leave) | None => self.note(NoteKind::Conflict, detail),
        }
    }

    fn unique(&self, items: &[Value], what: &str) -> Result<()> {
        let mut seen = HashSet::new();
        for t in items.iter().filter_map(|i| tag_of(self.tag, i)) {
            if !seen.insert(t) {
                bail!(
                    "{}: {}: two items with {} {t:?} in {what}",
                    self.path,
                    self.key(),
                    self.tag
                );
            }
        }
        Ok(())
    }

    fn key(&self) -> String {
        let mut key = String::new();
        for k in &self.keys {
            if !key.is_empty() && !k.starts_with('[') {
                key.push('.');
            }
            key.push_str(k);
        }
        key
    }

    fn note(&mut self, kind: NoteKind, what: &str) {
        self.notes.push(Note {
            kind,
            path: self.path.to_owned(),
            detail: format!("{}: {what}", self.key()),
        });
    }
}

fn tag_of<'a>(tag: &str, item: &'a Value) -> Option<&'a str> {
    item.as_object()?.get(tag)?.as_str()
}

/// Serialises `doc` with the indent and final newline of `original`.
fn render(doc: &Object, original: &str) -> Result<String> {
    let indent = original
        .lines()
        .find(|l| l.starts_with([' ', '\t']) && !l.trim().is_empty())
        .map_or("  ", |l| &l[..l.len() - l.trim_start().len()]);
    let mut out = Vec::new();
    let mut ser =
        Serializer::with_formatter(&mut out, PrettyFormatter::with_indent(indent.as_bytes()));
    doc.serialize(&mut ser)?;
    let mut text = String::from_utf8(out)?;
    if original.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}
