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
//!   list is one value, so a pair of values is never mixed from two sides. So is a map that must
//!   have [exactly one](crate::MapOptions::exactly_one) entry.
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
//! A list with [`shipped`](Shape::List::shipped) items is merged as if each of the three versions had
//! all of them, the ones it lacks as shipped: first the shipped ones, in their order, then the others.
//! So a shipped item that's missing from the draft is reset, not deleted. In the result, the ones that
//! are as shipped are left out.
//!
//! **Order:** if the draft didn't reorder the items it shares with `base`, the result keeps
//! `current`'s order, and each item that isn't in `current` (new in the draft, or brought back)
//! goes after the item before it in the draft. If it did, the result has the draft's order, and each
//! item that isn't in the draft (added by hand) goes after the item before it in `current`. An item
//! with nothing before it goes before the item after it, or last if there's nothing at all.
//!
//! [`MergeRules`] change some of these for [`merge`]: who wins when both changed a value, whether the
//! draft's deletions happen, and whether every table is merged [by its fields](MergeRules::by_field).
//! Every value where that mattered gets a [`MergeNote`].
//! [`Shape::Any`] tables are merged key by key, and a table that both sides added is merged as if
//! `base` had an empty one.

use std::borrow::Cow;

use crate::patch::layout::{fields, get, resolve};
use crate::{Diagnostic, Field, FileType, KeyPath, Node, Presence, ReadCx, Seg, Shape, Value};

/// How [`merge`] settles what both sides changed.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeRules {
    pub conflicts: Conflicts,
    pub deletions: Deletions,
    /// For a program that changes single settings, such as a settings page: what the draft didn't change is always as
    /// `current` has it, and nothing of `current` is lost without a note. So every table is merged field by field, at
    /// any depth:
    ///
    /// - One whose fields are all optional is no choice of one of them.
    /// - An optional table (or map, or list with ids) that a side lacks is as one with nothing set in it. So
    ///   deleting it deletes what was in `base`, not what is new in `current`: with that it stays
    ///   ([`NoteKind::Removed`]). It is one value only if it can't be without a required field.
    /// - What both sides added is merged against its defaults, so a field that has its default in the draft is as in
    ///   `current`.
    /// - If both sides made a tagged table the same other variant, the fields that it shares with the old one are
    ///   merged too.
    ///
    /// - A [fixed](Shape::List::fixed) list is merged by place, each item by its fields.
    /// - Any other list without ids is merged by place too, if no place was changed by both sides.
    /// - A map with [exactly one](crate::MapOptions::exactly_one) entry is merged in that entry, if all three have the
    ///   same key.
    ///
    /// These stay one value, with a note if both sides changed it:
    ///
    /// - an entry of a map or an item of a list with ids that one side deleted;
    /// - a tagged table that is another variant in the draft than in `current`;
    /// - a list without ids if the three don't have the same length, or if it isn't fixed and both sides changed the same
    ///   place: the items may have moved, and two of them must not be mixed;
    /// - a map with exactly one entry if the three don't have the same key;
    /// - a list without ids or such a map that is optional and that one of the three lacks.
    pub by_field: bool,
}

/// Which side wins a value that both changed, differently.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Conflicts {
    #[default]
    DraftWins,
    KeepCurrent,
}

/// What happens to a value that the draft deleted.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Deletions {
    /// It's deleted, unless [`Conflicts::KeepCurrent`] keeps a hand edit of it.
    #[default]
    Apply,
    /// It's left as it is, and reported.
    Report,
}

/// The merged value, and what the rules settled on the way.
#[derive(Clone, Debug, PartialEq)]
pub struct Merged {
    pub value: Value,
    pub notes: Vec<MergeNote>,
}

/// A value where the result isn't simply both sides' changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeNote {
    pub path: KeyPath,
    pub kind: NoteKind,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// Both changed it, differently. The rules picked one side.
    Conflict,
    /// Deleted by hand and changed in the draft: it stays deleted.
    StaysDeleted,
    /// The draft deleted it, and it was left in place.
    Removed,
}

/// Applies what changed from `base` to `draft` on top of `current`. The draft wins conflicts, and
/// each one is in the notes.
///
/// `None` if the result isn't a valid config, because it doesn't read back cleanly (an id used
/// twice in the draft, say). Nothing is ever dropped or changed to make it valid, so a result that
/// breaks a rule of the file is `None` too, not a value quietly changed to follow the rule.
pub fn rebase<T: FileType>(base: &T, draft: &T, current: &T) -> Option<(T, Vec<MergeNote>)> {
    let (base, draft, current) = (base.to_value(), draft.to_value(), current.to_value());
    let merged = merge(&base, &draft, &current, &T::shape(), &MergeRules::default());
    let value = read_back(&merged.value).ok()?;
    Some((value, merged.notes))
}

/// Merges what changed from `base` to `draft` into `current`, as the module docs and `rules`
/// say. Nothing checks the result against `shape`.
#[must_use]
pub fn merge(
    base: &Value,
    draft: &Value,
    current: &Value,
    shape: &Shape,
    rules: &MergeRules,
) -> Merged {
    let mut merger = Merger {
        rules: *rules,
        path: KeyPath::default(),
        notes: Vec::new(),
    };
    let result = merger.slot(shape, false, (Some(base), Some(draft), Some(current)));
    Merged {
        // Each side has the whole value, so the result does too.
        value: result.unwrap_or_else(|| current.clone()),
        notes: merger.notes,
    }
}

/// Reads `value` as a `T`, or says what is wrong with it. Any warning is a failure too: the only ones
/// that can come from a value are where the reader changed something to make it load.
pub(crate) fn read_back<T: FileType>(value: &Value) -> Result<T, Vec<Diagnostic>> {
    let mut cx = ReadCx::new();
    let read = T::from_node(&Node::from_value(value), &mut cx);
    let diagnostics = cx.into_diagnostics("");
    read.filter(|_| diagnostics.is_empty()).ok_or(diagnostics)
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

struct Merger {
    rules: MergeRules,
    /// Where the value being merged is.
    path: KeyPath,
    notes: Vec<MergeNote>,
}

impl Merger {
    fn note(&mut self, kind: NoteKind) {
        let path = self.path.clone();
        self.notes.push(MergeNote { path, kind });
    }

    /// [`Merger::slot`] for what's at `seg`.
    fn slot_at(
        &mut self,
        seg: Seg,
        shape: &Shape,
        is_optional: bool,
        versions: (Slot, Slot, Slot),
    ) -> Option<Value> {
        self.path.0.push(seg);
        let merged = self.slot(shape, is_optional, versions);
        self.path.0.pop();
        merged
    }

    /// Merges one value that each of the three may or may not have. `None` is missing, which is
    /// a value like any other: for an optional field, it means none.
    fn slot(
        &mut self,
        shape: &Shape,
        is_optional: bool,
        (base, draft, current): (Slot, Slot, Slot),
    ) -> Option<Value> {
        if draft == base {
            return current.cloned();
        }
        let versions = [base, draft, current];
        if versions.contains(&None) && versions.iter().any(Option::is_some) && has_shipped(shape) {
            // No list at all is one with every item as shipped.
            let none = Value::List(Vec::new());
            let [base, draft, current] = versions.map(|version| version.or(Some(&none)));
            let merged = self.slot(shape, is_optional, (base, draft, current));
            return merged.filter(|merged| *merged != none);
        }
        let is_removed = draft.is_none() && self.rules.deletions == Deletions::Report;
        if is_removed && current.is_some() {
            self.note(NoteKind::Removed);
            return current.cloned();
        }
        if current == base
            && self.rules.deletions == Deletions::Report
            && let (Some(base), Some(draft @ Value::Table(_)), Some(Value::Table(_))) =
                (base, draft, current)
        {
            // Only the draft changed it, but what it deleted inside it stays.
            return Some(self.values(shape, base, draft, base));
        }
        if current == base || current == draft {
            return draft.cloned();
        }
        // Both changed it, differently.
        match (base, draft, current) {
            (Some(base), Some(draft), Some(current)) => {
                Some(self.values(shape, base, draft, current))
            }
            // Both added a table of any TOML: what's in it can still be told apart.
            (None, Some(draft @ Value::Table(_)), Some(current @ Value::Table(_)))
                if matches!(resolve(shape, draft), Shape::Any) =>
            {
                Some(self.values(shape, &Value::Table(Vec::new()), draft, current))
            }
            (None, Some(draft), Some(current))
                if self.rules.by_field
                    && let Some(start) = start(shape, draft, true) =>
            {
                Some(self.values(shape, &start, draft, current))
            }
            (Some(base), _, _)
                if self.rules.by_field
                    && is_optional
                    && let Some(merged) = self.without(shape, base, draft, current) =>
            {
                merged
            }
            // One deleted it, or both added it, or the draft changed what the hand edit deleted.
            _ => self.conflict(draft, current),
        }
    }

    /// Merges an optional table that either `draft` or `current` lacks, as one with nothing set in it. `None` if it
    /// has to be one value.
    fn without(
        &mut self,
        shape: &Shape,
        base: &Value,
        draft: Slot,
        current: Slot,
    ) -> Option<Option<Value>> {
        let there = draft.or(current)?;
        let start = start(shape, there, false)?;
        let notes = self.notes.len();
        let merged = self.values(
            shape,
            base,
            draft.unwrap_or(&start),
            current.unwrap_or(&start),
        );
        let shape = resolve(shape, there);
        let is_missing = |field: &Field| {
            field.presence == Presence::Required && get(&merged, field.name).is_none()
        };
        if fields(&shape, there).is_some_and(|fields| fields.iter().any(is_missing)) {
            self.notes.truncate(notes);
            return None;
        }
        if merged == start {
            return Some(None);
        }
        self.note(match draft {
            None => NoteKind::Removed,
            Some(_) => NoteKind::Conflict,
        });
        Some(Some(merged))
    }

    /// Picks a side of a value that both changed, by the rules.
    fn conflict(&mut self, draft: Slot, current: Slot) -> Option<Value> {
        match self.rules.conflicts {
            Conflicts::DraftWins => {
                self.note(NoteKind::Conflict);
                draft.cloned()
            }
            Conflicts::KeepCurrent if current.is_none() => {
                self.note(NoteKind::StaysDeleted);
                None
            }
            Conflicts::KeepCurrent => {
                self.note(NoteKind::Conflict);
                current.cloned()
            }
        }
    }

    /// Merges what all three have and all three differ in, as far as it can be told apart.
    fn values(&mut self, shape: &Shape, base: &Value, draft: &Value, current: &Value) -> Value {
        let shape = resolve(shape, draft);
        let merged = match (&shape, base, draft, current) {
            // A map that must have exactly one entry is one value, so it keeps one. If it is the same one everywhere, there
            // is no other to lose.
            (Shape::Map { options, .. }, Value::Table(b), Value::Table(d), Value::Table(c))
                if !options.exactly_one || (self.rules.by_field && is_same_key([b, d, c])) =>
            {
                Some(self.map(&shape, options.missing_is_default, b, d, c))
            }
            (Shape::Any, Value::Table(b), Value::Table(d), Value::Table(c)) => {
                Some(self.map(&shape, false, b, d, c))
            }
            (
                Shape::Table(_) | Shape::Tagged { .. },
                Value::Table(b),
                Value::Table(d),
                Value::Table(c),
            ) => self.record(&shape, draft, b, d, c),
            (Shape::List { item, fixed, .. }, Value::List(b), Value::List(d), Value::List(c))
                if self.rules.by_field
                    && (b.len() == d.len() && b.len() == c.len())
                    && (*fixed || is_told_apart(&shape, [b, d, c])) =>
            {
                let places = b.iter().zip(d).zip(c).enumerate();
                let merged = places.filter_map(|(at, ((b, d), c))| {
                    self.slot_at(Seg::Index(at), item, false, (Some(b), Some(d), Some(c)))
                });
                Some(Value::List(merged.collect()))
            }
            (
                Shape::List {
                    item,
                    id_key: Some(id_key),
                    shipped,
                    ..
                },
                Value::List(b),
                Value::List(d),
                Value::List(c),
            ) => {
                let shipped = shipped.map_or_else(Vec::new, |shipped| shipped());
                self.by_id(item, id_key, &shipped, [b, d, c])
            }
            // Anything else is one value. So are values of different forms.
            _ => None,
        };
        merged.unwrap_or_else(|| {
            if current == base {
                return draft.clone();
            }
            // Both sides have it, so the one picked has it too.
            let picked = self.conflict(Some(draft), Some(current));
            picked.unwrap_or_else(|| draft.clone())
        })
    }

    /// A table with fixed keys, merged field by field. `None` if it has to be one value.
    fn record(
        &mut self,
        shape: &Shape,
        draft_value: &Value,
        base: &Entries,
        draft: &Entries,
        current: &Entries,
    ) -> Option<Value> {
        // Two variants of a tagged table are one value.
        let mut old = Cow::Borrowed(base);
        if let Shape::Tagged { tag, .. } = shape
            && entry(base, tag) != entry(draft, tag)
        {
            if !self.rules.by_field {
                return None;
            }
            old.to_mut().retain(|(key, _)| key != tag);
            old.to_mut()
                .extend(entry(draft, tag).map(|value| ((*tag).to_owned(), value.clone())));
        }
        let base = &*old;
        if let Shape::Tagged { tag, .. } = shape
            && entry(current, tag) != entry(draft, tag)
        {
            return None;
        }
        let fields = fields(shape, draft_value)?;
        if is_choice(fields) && !self.rules.by_field {
            return None;
        }
        // Keys that no field describes can't come from a type, but they must never be lost.
        let leaf = Shape::Bool;
        let mut keys: Vec<(&str, &Shape, Option<&Presence>)> = fields
            .iter()
            .map(|field| (field.name, &field.shape, Some(&field.presence)))
            .collect();
        for (key, _) in draft.iter().chain(current).chain(base) {
            if !keys.iter().any(|(known, ..)| *known == key.as_str()) {
                keys.push((key.as_str(), &leaf, None));
            }
        }
        let mut merged = Vec::new();
        for (key, shape, presence) in keys {
            let default = match presence {
                Some(Presence::Default(value)) if self.rules.by_field => Some(value),
                _ => None,
            };
            let get = |entries| entry(entries, key).or(default);
            let versions = (get(base), get(draft), get(current));
            let is_optional = presence == Some(&Presence::Optional);
            if let Some(value) =
                self.slot_at(Seg::Key(key.to_owned()), shape, is_optional, versions)
            {
                merged.push((key.to_owned(), value));
            }
        }
        Some(Value::Table(merged))
    }

    /// A table with any keys, merged by key. If `missing_is_default`, a missing entry is the same
    /// as one with every default, so the other side's changes to it aren't lost.
    fn map(
        &mut self,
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
        let mut merged = Vec::new();
        for key in names {
            let entry_shape = shape.map_value(key);
            let default = entry_shape
                .as_ref()
                .filter(|_| missing_is_default)
                .and_then(Shape::default_value);
            let or_default = |entries| entry(entries, key).or(default.as_ref());
            let versions = (or_default(base), or_default(draft), or_default(current));
            let shape = entry_shape.as_ref().unwrap_or(&leaf);
            let Some(value) = self.slot_at(Seg::Key(key.to_owned()), shape, false, versions) else {
                continue;
            };
            // A default one is the same as a missing one.
            if default.as_ref() != Some(&value) {
                merged.push((key.to_owned(), value));
            }
        }
        Value::Table(merged)
    }

    /// Merges lists whose items have ids. `None` if it has to be one value. Each item is merged
    /// like any other value, at its place in `current`, or in the draft if it isn't there. Each
    /// version is as if it had the `shipped` items, and the result has only the changed ones.
    fn by_id(
        &mut self,
        item: &Shape,
        id_key: &str,
        shipped: &[Value],
        [base, draft, current]: [&[Value]; 3],
    ) -> Option<Value> {
        // Where the items are in the lists as they were given, for the notes.
        let (d_places, c_places) = (ids(draft, id_key)?, ids(current, id_key)?);
        ids(base, id_key)?;
        let [base, draft, current] =
            [base, draft, current].map(|list| with_shipped(list, shipped, id_key));
        let (b_ids, d_ids, c_ids) = (
            ids(&base, id_key)?,
            ids(&draft, id_key)?,
            ids(&current, id_key)?,
        );

        // What happens to each item.
        let mut merged: Vec<(&str, Option<Value>)> = Vec::new();
        for id in d_ids.iter().chain(&c_ids) {
            if merged.iter().any(|(done, _)| done == id) {
                continue;
            }
            let versions = (
                find(&base, &b_ids, id),
                find(&draft, &d_ids, id),
                find(&current, &c_ids, id),
            );
            let index = |ids: &[&str]| ids.iter().position(|other| other == id);
            let at = index(&c_places).or_else(|| index(&d_places));
            let at = at.unwrap_or_default();
            merged.push((*id, self.slot_at(Seg::Index(at), item, false, versions)));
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
        if self.rules.by_field
            && reordered
            && common(&b_ids, &c_ids) != common(&c_ids, &b_ids)
            && common(&d_ids, &c_ids) != common(&c_ids, &d_ids)
        {
            self.note(NoteKind::Conflict);
        }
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
            let value = found.and_then(|(_, value)| value.clone());
            // One that is as shipped is the same as a missing one.
            value.filter(|value| !shipped.contains(value))
        });
        Some(Value::List(items.collect()))
    }
}

/// A table whose fields are all optional is a choice of one of them, like `{ app = … }` or
/// `{ image = … }`. Mixing the fields of two choices would give a table that's none of them.
fn is_choice(fields: &[Field]) -> bool {
    let is_optional = |field: &Field| field.presence == Presence::Optional;
    !fields.is_empty() && fields.iter().all(is_optional)
}

/// Whether each has one entry, under the same key.
fn is_same_key([base, draft, current]: [&Entries; 3]) -> bool {
    let key = |entries: &Entries| match entries {
        [(key, _)] => Some(key.clone()),
        _ => None,
    };
    let base = key(base);
    base.is_some() && base == key(draft) && base == key(current)
}

/// Whether the items of a list without ids can be merged by their places, for lists of the same length: no place was
/// changed by both. Else an item may have moved, and two of them would be mixed.
fn is_told_apart(shape: &Shape, [base, draft, current]: [&[Value]; 3]) -> bool {
    let mut places = base.iter().zip(draft).zip(current);
    matches!(shape, Shape::List { id_key: None, .. })
        && places.all(|((base, draft), current)| base == draft || base == current)
}

/// What a table, map or list with ids like `value` is with nothing set in it. `None` for what is one value. A tagged
/// table has only its variant then, which it can't lose, so there is none without `has_tag`.
fn start(shape: &Shape, value: &Value, has_tag: bool) -> Option<Value> {
    let shape = resolve(shape, value);
    match (&shape, value) {
        (Shape::List { id_key, .. }, Value::List(_)) => id_key.map(|_| Value::List(Vec::new())),
        (Shape::Map { options, .. }, Value::Table(_)) => {
            (!options.exactly_one).then(|| Value::Table(Vec::new()))
        }
        (Shape::Any, Value::Table(_)) => Some(Value::Table(Vec::new())),
        (Shape::Table(_) | Shape::Tagged { .. }, Value::Table(_)) => {
            let tag = match &shape {
                Shape::Tagged { .. } if !has_tag => return None,
                Shape::Tagged { tag, .. } => Some(*tag),
                _ => None,
            };
            let entry = |field: &Field| {
                let start = match &field.presence {
                    _ if Some(field.name) == tag => get(value, field.name)?.clone(),
                    Presence::Default(default) => default.clone(),
                    Presence::Optional | Presence::Required => return None,
                };
                Some((field.name.to_owned(), start))
            };
            let entries = fields(&shape, value)?.iter().filter_map(entry);
            Some(Value::Table(entries.collect()))
        }
        _ => None,
    }
}

// ---- Lists with ids ----

/// Whether `shape` is a list with [`shipped`](Shape::List::shipped) items.
fn has_shipped(shape: &Shape) -> bool {
    matches!(
        resolve(shape, &Value::List(Vec::new())),
        Shape::List {
            shipped: Some(_),
            ..
        }
    )
}

/// `list` with the `shipped` items first, in their order, each as the list has it or else as
/// shipped. Then the list's others.
///
/// # Panics
///
/// If the shipped items don't have ids of their own.
fn with_shipped<'a>(list: &'a [Value], shipped: &[Value], id_key: &str) -> Cow<'a, [Value]> {
    if shipped.is_empty() {
        return Cow::Borrowed(list);
    }
    let shipped_ids = ids(shipped, id_key).expect("each shipped item has an id of its own");
    let id = |item| match get(item, id_key) {
        Some(Value::Str(id)) => Some(id.as_str()),
        _ => None,
    };
    let own = |shipped| list.iter().find(|item| id(item) == id(shipped));
    let first = shipped.iter().map(|item| own(item).unwrap_or(item));
    let others = (list.iter()).filter(|item| id(item).is_none_or(|id| !shipped_ids.contains(&id)));
    first.chain(others).cloned().collect()
}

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
