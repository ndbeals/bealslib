//! What happens to one file of one template: whether another template owns it, whether it was given
//! once, how it is decoded and which merge it gets. `update` and `diff` both ask here, so a rule is
//! added once. They differ on purpose in what the merge starts from and in who wins, so each gets
//! its own answer.

use std::collections::BTreeMap;

use anyhow::{Context, Result};

use crate::claims::{hand_over, has, has_empty_table};
use crate::lock::Lock;
use crate::merge::{
    Choice, Decisions, Kind, Merged, Note, NoteKind, Text, comments_lost, merge_json, merge_lines,
    merge_text, merge_toml,
};
use crate::once::{Extent, remove_toml, without_given};
use crate::template::Template;

/// What passes between the templates of one update, besides what the lock has of each.
#[derive(Default)]
pub(crate) struct Between {
    /// The last render of each file that a template lets go of: it goes with the file.
    released: BTreeMap<String, String>,
    /// The new renders of each JSON file, with the template of each.
    coming: BTreeMap<String, Vec<(String, String)>>,
    /// The last renders of each TOML file, with the template of each.
    last: BTreeMap<String, Vec<(String, String)>>,
    /// The claims of the project's templates, each with its template and path.
    claims: Vec<(String, String, Extent)>,
}

impl Between {
    /// Takes in what `template`, which the project has, claims and what its last render had.
    pub(crate) fn before(&mut self, template: &Template, last: &BTreeMap<String, String>) {
        let name = &template.name;
        for (path, extent) in &template.claims {
            self.claims
                .push((name.clone(), path.clone(), extent.clone()));
        }
        for (path, text) in last {
            if Kind::of(path) == Kind::Toml {
                let renders = self.last.entry(path.clone()).or_default();
                renders.push((name.clone(), text.clone()));
            }
        }
    }

    /// Whether a template of the project claims the whole file at `path`.
    pub(crate) fn claimed(&self, path: &str) -> bool {
        self.claims
            .iter()
            .any(|(_, claimed, extent)| claimed == path && *extent == Extent::File)
    }

    /// Takes in the new render of `template`, and what its last one had of the files it lets go of.
    pub(crate) fn add(
        &mut self,
        template: &str,
        files: &BTreeMap<String, String>,
        gone: BTreeMap<String, String>,
    ) {
        self.released.extend(gone);
        // Only a JSON merge removes what another template may still list.
        for (path, text) in files {
            if Kind::of(path) == Kind::Json {
                let renders = self.coming.entry(path.clone()).or_default();
                renders.push((template.to_owned(), text.clone()));
            }
        }
    }
}

/// One file that a template renders, with what the lock knows of it.
pub(crate) struct TemplateFile<'a> {
    path: &'a str,
    kind: Kind,
    tag: &'a str,
    once: Option<&'a Extent>,
    /// The keys of the file that the template claims.
    claims: &'a [Vec<String>],
    /// The keys of the file that other templates of the project claim.
    foreign: Vec<&'a Vec<String>>,
    /// The last renders of the file, a TOML one, that other templates had.
    given: Vec<&'a str>,
    /// The file's last render: the template's own, else that of a template that lets go of the
    /// file in this update.
    old: Option<&'a str>,
    /// Whether that render is the template's own.
    had: bool,
    new: &'a str,
    /// Whether the lock says the template skipped it.
    was_skipped: bool,
    /// The other templates that have the file, each with its render.
    others: Vec<(&'a str, &'a str)>,
    /// What the other templates of this update render it as, also those whose turn is yet to come.
    coming: Vec<&'a str>,
}

/// What an update does with a file.
pub(crate) enum Update {
    /// Nothing, and the file is not the template's: another one owns it.
    Skip(Note),
    /// Nothing, with what to report if the project's file is not what the template has.
    Leave(Option<Note>),
    /// The project has no such file and the template never gave it: the render is written.
    Write,
    /// The merge, and the project's file after it if that changes.
    Merge(Merged, Option<String>),
}

impl<'a> TemplateFile<'a> {
    /// The file at `path` that `t` renders as `new`. `base` and `skipped` are what the lock has of the
    /// template's last render, and `lock` has the other templates as they are at its turn: updated,
    /// if they come before it. A file that another template lets go of is updated and merged as it
    /// was for that one, and an item of a JSON list stays if a template yet to come lists it.
    pub(crate) fn of(
        t: &'a Template,
        lock: &'a Lock,
        base: &'a BTreeMap<String, String>,
        between: &'a Between,
        skipped: &[String],
        path: &'a str,
        new: &'a str,
    ) -> Self {
        let others = lock.templates.iter().filter(|(name, _)| **name != t.name);
        let coming = between.coming.get(path).into_iter().flatten();
        let last = between.last.get(path).into_iter().flatten();
        let foreign = between.claims.iter().filter_map(|(name, claimed, extent)| {
            let Extent::Keys(keys) = extent else {
                return None;
            };
            (*name != t.name && claimed == path).then_some(keys)
        });
        TemplateFile {
            path,
            kind: Kind::of(path),
            tag: t.tag_key(path),
            once: t.once.get(path),
            claims: match t.claims.get(path) {
                Some(Extent::Keys(keys)) => keys,
                _ => &[],
            },
            foreign: foreign.flatten().collect(),
            given: last
                .filter(|(name, _)| *name != t.name)
                .map(|(_, text)| text.as_str())
                .collect(),
            old: base
                .get(path)
                .or(between.released.get(path))
                .map(String::as_str),
            had: base.contains_key(path),
            new,
            was_skipped: skipped.iter().any(|skipped| skipped == path),
            others: others
                .filter_map(|(name, a)| Some((name.as_str(), a.files.get(path)?.as_str())))
                .collect(),
            coming: coming
                .filter(|(name, _)| *name != t.name)
                .map(|(_, text)| text.as_str())
                .collect(),
        }
    }

    /// What to report if another template owns the file, so that this one neither writes nor merges it.
    pub(crate) fn skipped(&self) -> Option<Note> {
        let (owner, _) = self.others.first()?;
        if self.shared() {
            return None;
        }
        if self.was_skipped {
            // Only while another template has the file: a skip that outlived its owner would keep
            // every template off it.
            return Some(self.note(NoteKind::Skipped, "skipped: another template owns it"));
        }
        // Owned by one template: never written or merged by a second, whatever the disk holds.
        let second = !self.had && self.kind == Kind::Owned;
        second.then(|| {
            self.note(
                NoteKind::Skipped,
                &format!("skipped: template {owner} owns it"),
            )
        })
    }

    /// What an update does with the file, each conflict settled as `decisions` says. `ours` reads the
    /// project's file, and is called only if the answer depends on it.
    pub(crate) fn update(
        &self,
        decisions: &Decisions,
        ours: impl FnOnce() -> Result<Option<Vec<u8>>>,
    ) -> Result<Update> {
        if let Some(note) = self.skipped() {
            return Ok(Update::Skip(note));
        }
        let given = self.once == Some(&Extent::File);
        if self.old == Some(self.new) || self.shared() || (given && self.old.is_some()) {
            return Ok(Update::Leave(None));
        }
        let Some(bytes) = ours()? else {
            return Ok(match self.old {
                // A skip that outlived its owner has no render to go by. The owner wrote the file,
                // so one that is missing was deleted.
                None if self.was_skipped => Update::Leave(None),
                None if !self.takes_over() => Update::Write,
                _ => Update::Leave(Some(
                    self.note(NoteKind::Deleted, "the template changed it; stays deleted"),
                )),
            });
        };
        let text = Text::decode(bytes);
        if text.as_ref().is_some_and(|text| text.body == self.new) {
            return Ok(Update::Leave(None));
        }
        if self.old.is_none() && (self.kind == Kind::Owned || given) {
            let note = self.note(NoteKind::Kept, "exists; left as it is");
            return Ok(Update::Leave(Some(note)));
        }
        let path = self.path;
        let text =
            text.with_context(|| format!("{path}: not UTF-8 text, so it cannot be merged"))?;
        let (old, new) = self.sides(&text.body);
        let merged = if self.takes_over() {
            self.merge_claimed(&old, &text.body, &new, decisions)?
        } else {
            self.merge(&old, &text.body, &new, decisions)?
        };
        let out = (merged.content != text.body).then(|| text.encode(&merged.content));
        Ok(Update::Merge(merged, out))
    }

    /// For `diff`, given the project's file: what the template would make of it, its own value
    /// winning, and the project's file as it is compared. `None` if they are the same or the file was
    /// given once. Not for a file that is [skipped](Self::skipped).
    pub(crate) fn difference(&self, ours: Option<Vec<u8>>) -> Option<(String, Option<Vec<u8>>)> {
        if self.once == Some(&Extent::File) && (ours.is_some() || self.old.is_some()) {
            return None;
        }
        // Compared as update compares: without BOM or CRLF.
        let text = ours.clone().and_then(Text::decode);
        let body = text.as_ref().map(|text| text.body.as_str());
        let (_, new) = self.sides(body.unwrap_or_default());
        // A file other templates also write holds more than this template's render, so compare
        // with what this template would make of the project's own file.
        let wanted = body.and_then(|ours| self.completed(ours, &new));
        let wanted = wanted.unwrap_or(new);
        let ours = text.map(|text| text.body.into_bytes()).or(ours);
        (ours.as_deref() != Some(wanted.as_bytes())).then_some((wanted, ours))
    }

    /// Templates can ship the same file: whichever comes first writes or merges it for all.
    fn shared(&self) -> bool {
        self.kind == Kind::Owned && self.others.iter().any(|(_, text)| *text == self.new)
    }

    /// The last render and the new one as a merge takes them: without the keys given once that the
    /// last render or the project's file `ours` has.
    fn sides(&self, ours: &str) -> (String, String) {
        let old = self.old.unwrap_or_default();
        let (old, new) = match self.once {
            Some(Extent::Keys(keys)) => without_given(self.path, keys, old, ours, self.new),
            _ => (old.to_owned(), self.new.to_owned()),
        };
        (self.without_foreign(old, &new), new)
    }

    /// `old` without the keys that another template claims now, so that a merge does not report them as left behind.
    fn without_foreign(&self, old: String, new: &str) -> String {
        if self.kind != Kind::Toml || !self.foreign.iter().any(|key| has(self.path, &old, key)) {
            return old;
        }
        let Ok(mut doc) = old.parse::<toml_edit::DocumentMut>() else {
            return old;
        };
        for key in &self.foreign {
            // With the tables that this empties, which the new render may not have.
            for end in (1..=key.len()).rev() {
                let empty = |doc: &str| has_empty_table(doc, &key[..end]);
                if end == key.len() || empty(&doc.to_string()) {
                    remove_toml(&mut doc, &key[..end]);
                }
            }
        }
        let mut stripped = doc.to_string();
        // The comments above a key went with it, but can be about what follows. They are still no news.
        for line in old.lines().filter(|line| line.trim().starts_with('#')) {
            if !stripped.contains(line) {
                stripped += &format!("{line}\n");
            }
        }
        // Where only those went, the layout around them is no change to report either.
        let same = toml::from_str::<toml::Table>(&stripped).ok() == toml::from_str(new).ok();
        if same { new.to_owned() } else { stripped }
    }

    /// Whether the template now claims a key that others had and it did not.
    fn takes_over(&self) -> bool {
        let had = self.own_last();
        self.claims.iter().any(|key| {
            !has(self.path, had, key) && self.given.iter().any(|text| has(self.path, text, key))
        })
    }

    /// The template's own last render, if it had the file.
    fn own_last(&self) -> &str {
        self.old.filter(|_| self.had).unwrap_or_default()
    }

    /// A merge that first hands over the claimed keys that other templates had.
    fn merge_claimed(
        &self,
        old: &str,
        ours: &str,
        new: &str,
        decisions: &Decisions,
    ) -> Result<Merged> {
        let had = self.own_last();
        let sides = hand_over(
            self.path,
            self.claims,
            &self.given,
            had,
            old,
            ours,
            new,
            decisions,
        )?;
        let mut merged = self.merge(&sides.base, &sides.ours, &sides.new, decisions)?;
        if comments_lost(&self.given.concat(), ours, &merged.content) {
            merged.notes.push(self.note(
                NoteKind::Kept,
                "a comment of yours went with a value the template replaced",
            ));
        }
        merged.notes.splice(..0, sides.notes);
        merged.conflicts.splice(..0, sides.conflicts);
        Ok(merged)
    }

    fn merge(&self, old: &str, ours: &str, new: &str, decisions: &Decisions) -> Result<Merged> {
        let path = self.path;
        Ok(match self.kind {
            Kind::Toml => merge_toml(path, old, ours, new, decisions)?,
            Kind::Json => {
                let others = self.others.iter().map(|(_, text)| *text);
                let others: Vec<&str> = others.chain(self.coming.iter().copied()).collect();
                merge_json(path, self.tag, old, ours, new, decisions, &others)?
            }
            Kind::Lines => merge_lines(path, old, ours, new),
            Kind::Owned => merge_text(path, old, ours, new, decisions)?,
        })
    }

    /// The project's file `ours` with everything the template renders `new` brought in, the template's
    /// value winning where they differ. `None` for a file one template owns or one that does not
    /// parse: a plain text diff is the best answer there.
    fn completed(&self, ours: &str, new: &str) -> Option<String> {
        if self.kind == Kind::Owned {
            return None;
        }
        let first = self.merge("", ours, new, &Decisions::new()).ok()?;
        let take: Decisions = first
            .conflicts
            .iter()
            .map(|conflict| (conflict.id.clone(), Choice::Template))
            .collect();
        if take.is_empty() {
            return Some(first.content);
        }
        Some(self.merge("", ours, new, &take).ok()?.content)
    }

    fn note(&self, kind: NoteKind, detail: &str) -> Note {
        Note {
            kind,
            path: self.path.to_owned(),
            detail: detail.to_owned(),
        }
    }
}
