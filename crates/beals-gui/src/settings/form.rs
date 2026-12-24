//! One place that holds, checks, resets and saves the settings, for every control and layout.

use std::cell::RefCell;
use std::future::poll_fn;
use std::pin::pin;
use std::rc::{Rc, Weak};
use std::task::{Poll, Waker};

use beals_config::{
    Conflicts, Deletions, KeyPath, MergeNote, MergeRules, Merged, NoteKind, Presence, Seg, Shape,
    Value, changed_paths, check_field, merge,
};
use gpui_kit::{App, Context, Entity, EventEmitter, SharedString, Task};

use super::items::{id_of, plain};
use super::pending::{Held, after_pending};
use super::values::{Child, at, child_at, is_same_setting, put, resolved, tag_of};
use super::{Failure, Store, Stored};

/// How the draft and what something else changed meanwhile are merged, by the form and by a store: a setting that the
/// user didn't change is as it is there.
pub(super) const RULES: MergeRules = MergeRules {
    conflicts: Conflicts::DraftWins,
    deletions: Deletions::Apply,
    by_field: true,
};

/// What is wrong with a setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub path: KeyPath,
    pub message: String,
    /// What the user typed, if it is no value at all, such as `abc` for a number. The draft doesn't have it.
    pub text: Option<String>,
    /// Whether it must be solved before a save.
    pub blocks: bool,
}

/// When a form saves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveMode {
    /// On [`Form::save`], and only without problems.
    #[default]
    Draft,
    /// After every change. A setting with a problem, or that the store refused, is sent as it was saved, so that
    /// it doesn't hold up the others. If it is in a list, the whole list is; if it is in a table that wasn't saved yet, the whole table.
    Each,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Idle,
    Saving,
    /// Why the last save failed.
    Failed(SharedString),
}

#[derive(Clone, Debug, PartialEq)]
pub enum FormEvent {
    /// A control changed what is at the path.
    Edited(KeyPath),
    /// Reset or discarded: every control at or under the path shows the draft again, even a focused one.
    Restored(KeyPath),
    /// Something else changed the values. A focused input keeps its text. With what was settled between that and
    /// the user's own changes, to read.
    Reloaded(Vec<String>),
    /// With what was settled, as in `Reloaded`.
    Saved(Vec<String>),
    SaveFailed(SharedString),
}

/// The settings' values: as they are saved, and the draft that the controls change.
pub struct Form {
    store: Box<dyn Store>,
    shape: Shape,
    saved: Value,
    draft: Value,
    problems: Vec<Problem>,
    unsaved: Vec<KeyPath>,
    /// Optional tables that are only there because something in them was changed. The merge can't tell one that is empty
    /// again from one that the user added, so the form takes it out.
    made: Vec<KeyPath>,
    mode: SaveMode,
    status: Status,
    /// What is being saved, with what a reload brought meanwhile.
    sent: Option<Value>,
    /// What the store was given, if a reload changed `sent`.
    given: Option<Value>,
    /// Another save was asked for while one runs.
    again: bool,
    /// The draft was discarded while a save runs, so it is based on `saved`, not on what is being saved.
    discarded: bool,
    /// With [`SaveMode::Each`]: what the store itself refused. It is sent as it was saved until it changes.
    rejected: Vec<Problem>,
    read_only: Option<String>,
    /// A setting inside a list that a page is to open. The list's control takes it when it is drawn.
    pub(super) asked: Option<KeyPath>,
    waiting: Vec<Rc<RefCell<Answer>>>,
    /// The controls that can have pending input.
    held: Vec<Weak<Held>>,
}

/// How a save went, for one who waits for it.
#[derive(Default)]
struct Answer {
    result: Option<Result<(), SharedString>>,
    waker: Option<Waker>,
}

impl EventEmitter<FormEvent> for Form {}

impl Form {
    pub fn new(store: impl Store) -> Self {
        let saved = store.value();
        let mut form = Form {
            shape: store.shape(),
            read_only: store.read_only(),
            store: Box::new(store),
            draft: saved.clone(),
            saved,
            problems: Vec::new(),
            unsaved: Vec::new(),
            made: Vec::new(),
            mode: SaveMode::default(),
            status: Status::default(),
            sent: None,
            given: None,
            again: false,
            discarded: false,
            rejected: Vec::new(),
            asked: None,
            waiting: Vec::new(),
            held: Vec::new(),
        };
        form.check();
        form
    }

    #[must_use]
    pub fn save_mode(mut self, mode: SaveMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn set_save_mode(&mut self, mode: SaveMode) {
        self.mode = mode;
    }

    #[must_use]
    pub fn mode(&self) -> SaveMode {
        self.mode
    }

    #[must_use]
    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// The draft's value. If it has none: nothing for an optional setting whose table is there, as that is what a
    /// file means by leaving it out, or else the default.
    #[must_use]
    pub fn get(&self, path: &KeyPath) -> Option<Value> {
        if let Some(value) = at(&self.draft, &path.0) {
            return Some(value.clone());
        }
        let Child {
            presence, default, ..
        } = self.child(path)?;
        let parent = path
            .0
            .split_last()
            .map_or(&path.0[..], |(_, parent)| parent);
        let is_unset = presence == Some(Presence::Optional) && at(&self.draft, parent).is_some();
        default.filter(|_| !is_unset)
    }

    pub fn set(&mut self, path: &KeyPath, value: Value, cx: &mut Context<Self>) {
        self.change(path, Some(value), FormEvent::Edited(path.clone()), cx);
    }

    /// Takes an optional setting or a map's entry out of the draft.
    pub fn clear(&mut self, path: &KeyPath, cx: &mut Context<Self>) {
        self.change(path, None, FormEvent::Edited(path.clone()), cx);
    }

    /// Keeps `text`, which is no value for this setting, beside the `message` that says why. The draft stays as it
    /// is.
    pub fn refuse(
        &mut self,
        path: &KeyPath,
        text: String,
        message: String,
        cx: &mut Context<Self>,
    ) {
        if self.read_only.is_some() {
            return;
        }
        self.problems.retain(|problem| problem.path != *path);
        self.problems.push(Problem {
            path: path.clone(),
            message,
            text: Some(text),
            blocks: true,
        });
        cx.notify();
    }

    /// The problem of what is at `path`, or else the first one of something inside it.
    #[must_use]
    pub fn problem(&self, path: &KeyPath) -> Option<&Problem> {
        let exact = self.problems.iter().find(|problem| problem.path == *path);
        exact.or_else(|| {
            let mut problems = self.problems.iter();
            problems.find(|problem| is_within(&problem.path, path))
        })
    }

    #[must_use]
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The outermost default that covers the setting, or else its own: `overlay: Overlay = small()` beats the
    /// defaults of `Overlay`.
    #[must_use]
    pub fn default_at(&self, path: &KeyPath) -> Option<Value> {
        self.child(path)?.default
    }

    #[must_use]
    pub fn is_default(&self, path: &KeyPath) -> bool {
        let is_refused = |problem: &Problem| problem.text.is_some() && problem.path == *path;
        let (value, child) = (self.get(path), self.child(path));
        let same = match child {
            None => value.is_none(),
            Some(Child { shape, default, .. }) => {
                let plain = |value: Option<Value>| value.map(|value| plain(&shape, &value));
                value == default || plain(value) == plain(default)
            }
        };
        same && !self.problems.iter().any(is_refused)
    }

    /// Whether it isn't the default, and there is one to go back to: not for a required setting, a map's entry or
    /// a list's item.
    #[must_use]
    pub fn can_reset(&self, path: &KeyPath) -> bool {
        let has_default = self.child(path).is_some_and(|child| {
            child.default.is_some() || child.presence == Some(Presence::Optional)
        });
        has_default && self.read_only.is_none() && !self.is_default(path)
    }

    /// Back to the default. An optional setting without one is taken out.
    pub fn reset(&mut self, path: &KeyPath, cx: &mut Context<Self>) {
        if self.can_reset(path) {
            let default = self.default_at(path);
            self.change(path, default, FormEvent::Restored(path.clone()), cx);
        }
    }

    /// Where the draft differs from what is saved.
    #[must_use]
    pub fn unsaved(&self) -> &[KeyPath] {
        &self.unsaved
    }

    /// Whether there is something to save, a text that was refused, or pending input: what the user typed or picked, but
    /// hasn't entered yet.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        !self.unsaved.is_empty()
            || self.problems.iter().any(|problem| problem.text.is_some())
            || self.held().next().is_some()
    }

    pub(super) fn hold(&mut self, held: Weak<Held>) {
        self.held.retain(|held| held.strong_count() > 0);
        self.held.push(held);
    }

    /// The controls that have pending input now.
    fn held(&self) -> impl Iterator<Item = Rc<Held>> {
        let held = self.held.iter().filter_map(Weak::upgrade);
        held.filter(|held| held.is_pending.get())
    }

    /// How many settings are unsaved, with those that have pending input.
    pub(super) fn count_unsaved(&self) -> usize {
        let mut new: Vec<KeyPath> = Vec::new();
        for held in self.held() {
            let mut unsaved = self.unsaved.iter();
            let is_unsaved =
                unsaved.any(|path| is_within(path, &held.at) || is_within(&held.at, path));
            // Two widgets of one setting can both have some.
            if !is_unsaved && !new.contains(&held.at) {
                new.push(held.at.clone());
            }
        }
        self.unsaved.len() + new.len()
    }

    /// Forgets the refused text of the setting at `path`: the user gave it up.
    pub(super) fn take_back(&mut self, path: &KeyPath, cx: &mut Context<Self>) {
        let count = self.problems.len();
        self.problems
            .retain(|problem| problem.path != *path || problem.text.is_none());
        if self.problems.len() == count {
            return;
        }
        self.changed(None, cx);
    }

    /// The draft is what is saved again.
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.draft = self.saved.clone();
        self.problems.clear();
        self.rejected.clear();
        if self.status == Status::Saving {
            self.again = false;
            self.discarded = true;
        } else {
            self.status = Status::Idle;
        }
        self.check();
        cx.emit(FormEvent::Restored(KeyPath::default()));
        cx.notify();
    }

    /// Saves the draft through the store. While a save runs, one more is remembered. Both finish even if nothing
    /// else holds the form any more.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        // Asked for, so what the store refused is tried again: its reason may be gone.
        self.rejected.clear();
        self.send(cx);
    }

    /// As [`Form::save`], also with pending input, and says how it went. `Ok` if all that the form
    /// had is saved, also if there was nothing to save. Else why not: it is still in the form. The save goes on if the
    /// task is dropped.
    pub fn save_and_wait(form: &Entity<Form>, cx: &mut App) -> Task<Result<(), SharedString>> {
        let answer = Rc::new(RefCell::new(Answer::default()));
        let (waiting, saved) = (answer.clone(), form.clone());
        after_pending(form, cx, move |cx| {
            saved.update(cx, |form, cx| {
                form.waiting.push(waiting);
                form.save(cx);
                form.answer();
            });
        });
        cx.spawn(async move |_| {
            poll_fn(|task| {
                let mut answer = answer.borrow_mut();
                match answer.result.take() {
                    Some(result) => Poll::Ready(result),
                    None => {
                        answer.waker = Some(task.waker().clone());
                        Poll::Pending
                    }
                }
            })
            .await
        })
    }

    /// Tells those who wait, unless a save still runs.
    fn answer(&mut self) {
        let result = match (&self.read_only, &self.status) {
            (_, Status::Saving) => return,
            (Some(reason), _) => Err(reason.clone().into()),
            (_, Status::Failed(message)) => Err(message.clone()),
            // With `SaveMode::Each` the others were saved without them.
            (_, Status::Idle) => self.needs_fixing().map_or(Ok(()), Err),
        };
        for answer in self.waiting.drain(..) {
            let mut answer = answer.borrow_mut();
            answer.result = Some(result.clone());
            if let Some(waker) = answer.waker.take() {
                waker.wake();
            }
        }
    }

    fn needs_fixing(&self) -> Option<SharedString> {
        let count = self.problems.iter().filter(|p| p.blocks).count();
        (count > 0).then(|| needs_fixing(count).into())
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.read_only.is_some() {
            return;
        }
        if self.status == Status::Saving {
            self.again = true;
            return;
        }
        let sent = match self.mode {
            SaveMode::Each => self.without_problems(),
            SaveMode::Draft => {
                if let Some(message) = self.needs_fixing() {
                    return self.failed(message, cx);
                }
                self.draft.clone()
            }
        };
        if sent == self.saved {
            self.status = Status::Idle;
            cx.notify();
            return;
        }
        self.status = Status::Saving;
        let mut task = self.store.save(&self.saved, &sent, cx);
        self.sent = Some(sent);
        // Right now if it can be, as for a file: then nothing can change before the answer is here.
        if task.is_ready() {
            let mut now = std::task::Context::from_waker(Waker::noop());
            if let Poll::Ready(result) = pin!(&mut task).poll(&mut now) {
                self.finish_save(result, cx);
                return;
            }
        }
        // Strong, or a remembered save is lost when the window closes.
        let form = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = task.await;
            form.update(cx, |form, cx| form.finish_save(result, cx));
        })
        .detach();
        cx.notify();
    }

    /// The file or the daemon has a new value. The user's own unsaved changes stay, on top of it.
    pub fn reload(&mut self, value: Value, cx: &mut Context<Self>) {
        self.store.reloaded();
        self.read_only = self.store.read_only();
        if value == self.saved {
            // What is wrong with the file may still have changed.
            self.check();
            cx.notify();
            return;
        }
        self.rejected.clear();
        let base = std::mem::replace(&mut self.saved, value);
        let notes = match self.sent.take() {
            // The draft is based on what is being saved. That gets the new value too, or it would look like the user's
            // when the save is done.
            Some(sent) if !self.discarded => {
                let new = self.merged(&base, &sent).value;
                let merged = merge(&sent, &self.draft, &new, &self.shape, &RULES);
                self.sent = Some(new);
                self.given.get_or_insert(sent);
                self.take(merged)
            }
            sent => {
                if let Some(sent) = sent {
                    self.sent = Some(self.merged(&base, &sent).value);
                    self.given.get_or_insert(sent);
                }
                self.merge_saved(&base)
            }
        };
        cx.emit(FormEvent::Reloaded(notes));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn saved(&self) -> &Value {
        &self.saved
    }

    #[must_use]
    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Why nothing can be changed.
    #[must_use]
    pub fn read_only(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    fn child(&self, path: &KeyPath) -> Option<Child> {
        child_at(&self.shape, &self.draft, &path.0)
    }

    fn change(
        &mut self,
        path: &KeyPath,
        value: Option<Value>,
        event: FormEvent,
        cx: &mut Context<Self>,
    ) {
        if self.read_only.is_some() {
            return;
        }
        self.put(path, value, matches!(event, FormEvent::Restored(_)));
        self.problems
            .retain(|problem| !is_within(&problem.path, path));
        self.rejected
            .retain(|p| !is_within(&p.path, path) && !is_within(path, &p.path));
        self.changed(Some(event), cx);
    }

    /// After a change to the draft or to its refused texts.
    fn changed(&mut self, event: Option<FormEvent>, cx: &mut Context<Self>) {
        self.check();
        if matches!(self.status, Status::Failed(_)) {
            self.status = Status::Idle;
        }
        // Before those of a save.
        if let Some(event) = event {
            cx.emit(event);
        }
        cx.notify();
        if self.mode == SaveMode::Each {
            self.send(cx);
        }
    }

    fn put(&mut self, path: &KeyPath, value: Option<Value>, is_reset: bool) {
        let tables = || (1..path.0.len()).rev().map(|len| &path.0[..len]);
        let is_missing = tables()
            .next()
            .is_some_and(|table| at(&self.draft, table).is_none());
        if is_missing && value == self.get(path) {
            // It already is that, and its table isn't made for it.
            return;
        }
        let new = tables().filter(|table| {
            let child = child_at(&self.shape, &self.draft, table);
            at(&self.draft, table).is_none()
                && child.is_some_and(|child| child.presence == Some(Presence::Optional))
                && table.iter().all(|seg| matches!(seg, Seg::Key(_)))
        });
        let new: Vec<_> = new.map(|table| KeyPath(table.to_vec())).collect();
        self.made.extend(new);
        let is_cleared = value.is_none();
        put(&mut self.draft, &self.shape, &path.0, value);
        if !is_reset && !is_cleared {
            return;
        }
        // A table that was made for a setting goes when nothing is set in it any more, the inner one first.
        for table in tables() {
            let child = child_at(&self.shape, &self.draft, table);
            let is_as_made =
                child.is_some_and(|child| at(&self.draft, table) == Some(&child.start()));
            if is_as_made && self.made.iter().any(|made| made.0 == table) {
                put(&mut self.draft, &self.shape, table, None);
            }
        }
    }

    /// Finds the draft's problems and unsaved changes. Refused texts stay.
    fn check(&mut self) {
        self.made.retain(|path| at(&self.draft, &path.0).is_some());
        self.problems.retain(|problem| problem.text.is_some());
        self.add_problems(self.rejected.clone());
        self.add_problems(self.found());
        self.unsaved = changed_paths(&self.saved, &self.draft, &self.shape);
    }

    /// What is wrong with the draft's values, by their shape and by the store.
    fn found(&self) -> Vec<Problem> {
        let found = check_field(&self.shape, &KeyPath::default(), &self.draft);
        let found = found.err().unwrap_or_default().into_iter();
        let found = found.map(|diagnostic| Problem {
            path: diagnostic.path,
            message: diagnostic.message,
            text: None,
            blocks: true,
        });
        found.chain(self.store.check(&self.draft)).collect()
    }

    /// One for each path: the first.
    fn add_problems(&mut self, found: Vec<Problem>) {
        for problem in found {
            if self.problems.iter().all(|other| other.path != problem.path) {
                self.problems.push(problem);
            }
        }
    }

    /// The draft, with each setting that has a problem as it was saved.
    fn without_problems(&self) -> Value {
        let mut value = self.draft.clone();
        // Not `self.problems`: a refused text there hides what is wrong with the value under it.
        let mut bad = self.found();
        bad.retain(|problem| problem.blocks);
        bad.extend_from_slice(&self.rejected);
        for problem in bad {
            // The items of a list may have moved, so the whole list.
            let keys = problem.path.0.iter();
            let keys = keys.take_while(|seg| matches!(seg, Seg::Key(_))).count();
            let path = &problem.path.0[..keys];
            // And the whole of a table that isn't saved yet, or is saved as another variant.
            let is_new = |len: &usize| match at(&self.saved, &path[..*len]) {
                None => true,
                Some(saved) => *len < keys && self.is_other_variant(&path[..*len], saved),
            };
            let mut path = &path[..(0..=keys).find(is_new).unwrap_or(keys)];
            // A new entry of a map may be a renamed one. Without it, the old one would be gone too.
            if let Some((_, map)) = path.split_last()
                && at(&self.saved, path).is_none()
                && self.lost_an_entry(map)
            {
                path = map;
            }
            if path.is_empty() {
                return self.saved.clone();
            }
            put(
                &mut value,
                &self.shape,
                path,
                at(&self.saved, path).cloned(),
            );
        }
        value
    }

    /// Whether there is a map at `path` that has entries in what is saved that aren't in the draft.
    fn lost_an_entry(&self, path: &[Seg]) -> bool {
        let shape = child_at(&self.shape, &self.draft, path).map(|child| resolved(&child.shape).0);
        let values = (at(&self.saved, path), at(&self.draft, path));
        let (Some(Shape::Map { .. }), (Some(Value::Table(saved)), Some(Value::Table(draft)))) =
            (shape, values)
        else {
            return false;
        };
        let is_there = |key: &String| draft.iter().any(|(other, _)| other == key);
        !saved.iter().all(|(key, _)| is_there(key))
    }

    /// Whether the draft has another variant of a tagged table at `path` than `saved`.
    fn is_other_variant(&self, path: &[Seg], saved: &Value) -> bool {
        let shape = child_at(&self.shape, &self.draft, path).map(|child| child.shape);
        let (Some(shape), Some(draft)) = (shape, at(&self.draft, path)) else {
            return false;
        };
        tag_of(&shape, draft) != tag_of(&shape, saved)
    }

    fn finish_save(&mut self, result: Result<Stored, Failure>, cx: &mut Context<Self>) {
        self.status = Status::Idle;
        let sent = self.sent.take().unwrap_or_else(|| self.saved.clone());
        let discarded = std::mem::take(&mut self.discarded);
        let given = self.given.take();
        match result {
            Ok(stored) => {
                let before = self.draft.clone();
                // What a reload brought meanwhile can be newer than the answer. Where both have something new, the
                // answer counts.
                let rules = MergeRules {
                    conflicts: Conflicts::KeepCurrent,
                    ..RULES
                };
                let value = match given {
                    Some(given) => merge(&given, &sent, &stored.value, &self.shape, &rules).value,
                    None => stored.value,
                };
                let old = std::mem::replace(&mut self.saved, value);
                // What was edited meanwhile stays.
                let mut notes = stored.notes;
                notes.extend(self.merge_saved(if discarded { &old } else { &sent }));
                if self.draft != before {
                    cx.emit(FormEvent::Reloaded(Vec::new()));
                }
                cx.emit(FormEvent::Saved(notes));
                cx.notify();
            }
            Err(Failure { message, problems }) => {
                if self.mode == SaveMode::Each {
                    // Not one that was changed meanwhile.
                    let is_same = |p: &Problem| at(&self.draft, &p.path.0) == at(&sent, &p.path.0);
                    self.rejected.extend(problems.into_iter().filter(is_same));
                    self.check();
                    // The others can go without it. If that is the same again, it would never end.
                    let rest = self.without_problems();
                    self.again |= !self.rejected.is_empty() && rest != self.saved && rest != sent;
                } else {
                    self.add_problems(problems);
                }
                self.failed(message.into(), cx);
            }
        }
        if std::mem::take(&mut self.again) {
            self.send(cx);
        }
        self.answer();
    }

    fn failed(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.status = Status::Failed(message.clone());
        cx.emit(FormEvent::SaveFailed(message));
        cx.notify();
    }

    /// Puts what the draft changed since `base` on top of what is saved now.
    fn merge_saved(&mut self, base: &Value) -> Vec<String> {
        self.take(self.merged(base, &self.draft))
    }

    fn take(&mut self, merged: Merged) -> Vec<String> {
        let before = std::mem::replace(&mut self.draft, merged.value);
        // A refused text goes where its item went.
        self.problems.retain_mut(|problem| {
            let path = moved(&self.shape, &before, &self.draft, &problem.path);
            path.map(|path| problem.path = path).is_some()
        });
        self.check();
        merged.notes.iter().map(note_text).collect()
    }

    /// What changed from `base` to `draft`, on top of what is saved now.
    fn merged(&self, base: &Value, draft: &Value) -> Merged {
        merge(base, draft, &self.saved, &self.shape, &RULES)
    }
}

pub(super) fn needs_fixing(count: usize) -> String {
    match count {
        1 => "1 setting needs fixing".to_owned(),
        count => format!("{count} settings need fixing"),
    }
}

/// A note of a merge in which the draft won, for the user.
pub(super) fn note_text(note: &MergeNote) -> String {
    let path = &note.path;
    match note.kind {
        NoteKind::Conflict => format!("{path} was changed elsewhere too; your change was kept"),
        NoteKind::StaysDeleted => format!("{path} was deleted elsewhere, so your change is gone"),
        NoteKind::Removed => format!("{path} was left in place"),
    }
}

/// Where what was at `path` in `before` is in `now`: a list's item is found by its id, if it has one. `None` if it is
/// gone, or the item or map entry that it was in.
fn moved(shape: &Shape, before: &Value, now: &Value, path: &KeyPath) -> Option<KeyPath> {
    let (old_path, mut path) = (path, path.clone());
    let mut old = Some(before);
    for index in 0..path.0.len() {
        let list = old;
        old = list.and_then(|list| at(list, &path.0[index..=index]));
        let (Some(list), Some(item)) = (list, old) else {
            // Nothing was there yet, so nothing in it could move.
            break;
        };
        let (outer, inner) = path.0.split_at_mut(index);
        let shape = child_at(shape, now, outer).map(|child| child.shape.for_value(list));
        let id_key = match shape {
            Some(Shape::List { id_key, .. }) => id_key,
            Some(Shape::Map { .. }) => None,
            _ => continue,
        };
        let new = at(now, outer)?;
        if let (Some(id_key), Value::List(items)) = (id_key, new)
            && let Some(id) = id_of(item, id_key)
        {
            let is_it = |item: &Value| id_of(item, id_key).as_ref() == Some(&id);
            inner[0] = Seg::Index(items.iter().position(is_it)?);
        }
        at(new, &inner[..1])?;
    }
    // The table that it was in can be of another kind now.
    let setting = child_at(shape, now, &path.0)?;
    let was = child_at(shape, before, &old_path.0);
    was.is_none_or(|was| is_same_setting(&was.shape, &setting.shape))
        .then_some(path)
}

/// Whether `path` is `outer` or inside it.
fn is_within(path: &KeyPath, outer: &KeyPath) -> bool {
    path.0.starts_with(&outer.0)
}

/// `"overlay.x"` as a path. Keys only: a number is a key too.
#[must_use]
pub fn key_path(text: &str) -> KeyPath {
    KeyPath(
        text.split('.')
            .map(|key| Seg::Key(key.to_owned()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use beals_config::{FileType, KeyPath, KeyRule, MapOptions, Seg, Shape, Value};
    use gpui_kit::{App, AppContext, Context, Entity, Task, TestAppContext};

    use super::{Form, FormEvent, Problem, SaveMode, Status, key_path};
    use crate::settings::testing::Memory;
    use crate::settings::{Failure, Store, Stored};

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Size {
        #[file(range = 0..=100)]
        width: i64,
        note: Option<String>,
    }

    impl Default for Size {
        fn default() -> Self {
            Size {
                width: 1,
                note: None,
            }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Server {
        #[file(required)]
        host: String,
        port: i64,
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Settings {
        #[file(range = 1..=50)]
        delay: i64,
        enabled: bool,
        #[file(required)]
        name: String,
        nick: Option<String>,
        size: Size,
        sizes: Vec<Size>,
        server: Option<Server>,
    }

    impl Default for Settings {
        fn default() -> Self {
            let wide = Size {
                width: 10,
                note: Some("wide".into()),
            };
            Settings {
                delay: 5,
                enabled: false,
                name: "me".into(),
                nick: None,
                size: wide.clone(),
                sizes: vec![Size::default(), wide],
                server: None,
            }
        }
    }

    /// What the test sees of the store, and tells it.
    #[derive(Default)]
    struct Shared {
        sent: Vec<Value>,
        /// The next save's failure.
        fail: Option<Failure>,
        /// What something else changes in the store with the next save.
        meanwhile: Option<(KeyPath, Value)>,
        read_only: bool,
    }

    struct Fake(Rc<RefCell<Shared>>);

    impl Store for Fake {
        fn value(&self) -> Value {
            Settings::default().to_value()
        }

        fn shape(&self) -> Shape {
            Settings::shape()
        }

        fn check(&self, draft: &Value) -> Vec<Problem> {
            let name = super::at(draft, &key_path("name").0);
            let is_bad = name == Some(&Value::Str("nobody".into()));
            let problem = Problem {
                path: key_path("name"),
                message: "taken".into(),
                text: None,
                blocks: true,
            };
            is_bad.then_some(problem).into_iter().collect()
        }

        fn read_only(&self) -> Option<String> {
            self.0.borrow().read_only.then(|| "look only".into())
        }

        /// Takes a second.
        fn save(
            &mut self,
            _: &Value,
            draft: &Value,
            cx: &mut App,
        ) -> Task<Result<Stored, Failure>> {
            let mut shared = self.0.borrow_mut();
            shared.sent.push(draft.clone());
            let mut value = draft.clone();
            if let Some((path, new)) = shared.meanwhile.take() {
                super::put(&mut value, &Settings::shape(), &path.0, Some(new));
            }
            let notes = Vec::new();
            let result = shared.fail.take().map_or(Ok(Stored { value, notes }), Err);
            let wait = cx.background_executor().timer(Duration::from_secs(1));
            cx.spawn(async move |_| {
                wait.await;
                result
            })
        }
    }

    struct Bench {
        form: Entity<Form>,
        shared: Rc<RefCell<Shared>>,
        events: Rc<RefCell<Vec<FormEvent>>>,
    }

    impl Bench {
        fn new(mode: SaveMode, cx: &mut TestAppContext) -> Bench {
            let shared = Rc::new(RefCell::new(Shared::default()));
            let fake = Fake(shared.clone());
            let form = cx.new(|_| Form::new(fake).save_mode(mode));
            let events = Rc::new(RefCell::new(Vec::new()));
            cx.update(|cx| {
                let events = events.clone();
                cx.subscribe(&form, move |_, event: &FormEvent, _| {
                    events.borrow_mut().push(event.clone());
                })
                .detach();
            });
            Bench {
                form,
                shared,
                events,
            }
        }

        fn set(&self, path: &str, value: impl Into<Val>, cx: &mut TestAppContext) {
            let (path, value) = (key_path(path), value.into().0);
            self.form.update(cx, |form, cx| form.set(&path, value, cx));
        }

        fn get(&self, path: &str, cx: &mut TestAppContext) -> Option<Value> {
            self.form.read_with(cx, |form, _| form.get(&key_path(path)))
        }

        /// The paths and messages of the problems.
        fn problems(&self, cx: &mut TestAppContext) -> Vec<String> {
            self.form.read_with(cx, |form, _| {
                let problems = form.problems().iter();
                problems
                    .map(|problem| format!("{}: {}", problem.path, problem.message))
                    .collect()
            })
        }

        /// Each path that isn't saved.
        fn unsaved(&self, cx: &mut TestAppContext) -> Vec<String> {
            let paths =
                |form: &Form, _: &App| form.unsaved().iter().map(ToString::to_string).collect();
            self.form.read_with(cx, paths)
        }

        fn sent(&self, index: usize, path: &str) -> Option<Value> {
            super::at(&self.shared.borrow().sent[index], &key_path(path).0).cloned()
        }

        fn saves(&self) -> usize {
            self.shared.borrow().sent.len()
        }

        fn events(&self) -> Vec<FormEvent> {
            std::mem::take(&mut self.events.borrow_mut())
        }
    }

    struct Val(Value);

    impl From<i64> for Val {
        fn from(value: i64) -> Self {
            Val(Value::Int(value))
        }
    }

    impl From<&str> for Val {
        fn from(value: &str) -> Self {
            Val(Value::Str(value.into()))
        }
    }

    impl From<bool> for Val {
        fn from(value: bool) -> Self {
            Val(Value::Bool(value))
        }
    }

    impl From<Value> for Val {
        fn from(value: Value) -> Self {
            Val(value)
        }
    }

    fn value(value: impl Into<Val>) -> Option<Value> {
        Some(value.into().0)
    }

    /// Lets one save finish.
    fn a_second(cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_draft_is_edited_reset_and_discarded(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        let form = &bench.form;
        assert!(form.read_with(cx, |form, _| !form.is_dirty()
            && form.is_default(&key_path("delay"))));
        bench.set("delay", 9, cx);
        bench.set("nick", "al", cx);
        assert_eq!(bench.get("delay", cx), value(9));
        assert_eq!(bench.unsaved(cx), ["delay", "nick"]);
        assert_eq!(bench.saves(), 0);

        for (path, default) in [("delay", value(5)), ("nick", None)] {
            let path_of = key_path(path);
            assert!(
                form.read_with(cx, |form, _| form.can_reset(&path_of)),
                "{path}"
            );
            form.update(cx, |form, cx| form.reset(&path_of, cx));
            assert_eq!(bench.get(path, cx), default, "{path}");
            assert!(
                form.read_with(cx, |form, _| !form.can_reset(&path_of)),
                "{path}"
            );
        }
        assert!(form.read_with(cx, |form, _| !form.is_dirty()));

        // A required one has nothing to go back to.
        bench.set("name", "you", cx);
        form.update(cx, |form, cx| form.reset(&key_path("name"), cx));
        assert_eq!(bench.get("name", cx), value("you"));
        form.update(cx, |form, cx| form.discard(cx));
        assert_eq!(bench.get("name", cx), value("me"));
        let restored = |path| FormEvent::Restored(path);
        let edited = |path| FormEvent::Edited(key_path(path));
        let expected = [
            edited("delay"),
            edited("nick"),
            restored(key_path("delay")),
            restored(key_path("nick")),
            edited("name"),
            restored(KeyPath::default()),
        ];
        assert_eq!(bench.events(), expected);
    }

    #[gpui_kit::test]
    fn an_unset_setting_is_nothing_unless_its_table_is_missing(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        let note = key_path("size.note");
        assert_eq!(bench.get("size.note", cx), value("wide"));
        bench.form.update(cx, |form, cx| form.clear(&note, cx));
        assert_eq!(bench.get("size.note", cx), None);
        // It isn't the default, which is that of the outer table.
        assert!(bench.form.read_with(cx, |form, _| form.can_reset(&note)));
        bench.form.update(cx, |form, cx| form.reset(&note, cx));
        assert_eq!(bench.get("size.note", cx), value("wide"));
        // The table isn't there: what it would start with.
        assert_eq!(bench.get("server.port", cx), value(0));
        assert_eq!(bench.get("server.host", cx), None);
        assert_eq!(bench.get("server", cx), None);
    }

    #[gpui_kit::test]
    fn a_problem_blocks_a_draft(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        bench.set("delay", 99, cx);
        bench.set("name", "nobody", cx);
        assert_eq!(
            bench.problems(cx),
            ["delay: must be 1 to 50", "name: taken"]
        );
        bench.form.update(cx, |form, cx| form.save(cx));
        let status = bench.form.read_with(cx, |form, _| form.status().clone());
        assert_eq!(status, Status::Failed("2 settings need fixing".into()));
        assert_eq!(bench.saves(), 0);

        bench.set("delay", 9, cx);
        bench.set("name", "you", cx);
        assert_eq!(bench.problems(cx), [""; 0]);
        bench.form.update(cx, |form, cx| form.save(cx));
        a_second(cx);
        assert_eq!((bench.saves(), bench.sent(0, "delay")), (1, value(9)));
        assert!(bench.form.read_with(cx, |form, _| !form.is_dirty()));
        assert_eq!(bench.events().last(), Some(&FormEvent::Saved(Vec::new())));
        // Nothing to save.
        bench.form.update(cx, |form, cx| form.save(cx));
        assert_eq!(bench.saves(), 1);
    }

    #[gpui_kit::test]
    fn each_change_is_saved_without_those_that_have_a_problem(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Each, cx);
        bench.set("delay", 99, cx);
        assert_eq!(bench.saves(), 0);
        bench.set("enabled", true, cx);
        a_second(cx);
        assert_eq!((bench.saves(), bench.sent(0, "delay")), (1, value(5)));
        assert_eq!(bench.sent(0, "enabled"), value(true));
        // It is still in the draft.
        assert_eq!(bench.get("delay", cx), value(99));
        assert_eq!(bench.unsaved(cx), ["delay"]);

        // The first item goes, and what is first now is bad: the whole list stays as it was.
        let bad = Size {
            width: 500,
            note: None,
        };
        bench.set("sizes", Value::List(vec![bad.to_value()]), cx);
        // A new table that lacks what it requires.
        bench.set("server.port", 80, cx);
        assert_eq!(
            bench.problems(cx)[1..],
            ["sizes[0].width: must be 0 to 100", "server.host: missing"]
        );
        bench.set("name", "you", cx);
        a_second(cx);
        let last = bench.saves() - 1;
        assert_eq!(
            bench.sent(last, "sizes"),
            Settings::default().sizes.to_value().into()
        );
        assert_eq!(bench.sent(last, "server"), None);
        assert_eq!(bench.sent(last, "name"), value("you"));

        bench.set("server.host", "here", cx);
        a_second(cx);
        assert_eq!(bench.sent(bench.saves() - 1, "server.port"), value(80));
    }

    #[gpui_kit::test]
    fn a_refused_text_over_a_bad_value_does_not_let_it_through(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Each, cx);
        bench.set("delay", 99, cx);
        bench.form.update(cx, |form, cx| {
            form.refuse(&key_path("delay"), "99x".into(), "no number".into(), cx);
        });
        bench.set("enabled", true, cx);
        assert_eq!(bench.sent(0, "delay"), value(5));
    }

    #[gpui_kit::test]
    fn what_the_store_refuses_does_not_hold_up_the_others(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Each, cx);
        let refuse = |shared: &mut Shared| {
            shared.fail = Some(Failure {
                message: "the daemon refused it".into(),
                problems: vec![Problem {
                    path: key_path("nick"),
                    message: "in use".into(),
                    text: None,
                    blocks: true,
                }],
            });
        };
        bench.set("nick", "al", cx);
        refuse(&mut bench.shared.borrow_mut());
        a_second(cx);
        // Taken by the first save, which went well. Now the one that is refused, and one that waits for it.
        bench.set("nick", "bo", cx);
        bench.set("enabled", true, cx);
        a_second(cx);
        assert_eq!(bench.problems(cx), ["nick: in use"]);
        a_second(cx);
        let last = bench.saves() - 1;
        assert_eq!(
            (bench.sent(last, "nick"), bench.sent(last, "enabled")),
            (value("al"), value(true))
        );
        // It stays in the draft with its problem, and out of the next save.
        bench.set("delay", 9, cx);
        a_second(cx);
        assert_eq!(bench.sent(last + 1, "nick"), value("al"));
        assert_eq!(bench.problems(cx), ["nick: in use"]);
        assert_eq!(bench.unsaved(cx), ["nick"]);
        // Another value is tried again, and so is the same one on a save that was asked for.
        bench.form.update(cx, |form, cx| form.save(cx));
        a_second(cx);
        assert_eq!(bench.sent(last + 2, "nick"), value("bo"));
        assert_eq!(bench.problems(cx), [""; 0]);
    }

    #[gpui_kit::test]
    fn a_discard_during_a_save_shows_what_was_saved(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        bench.set("delay", 9, cx);
        bench.form.update(cx, |form, cx| form.save(cx));
        bench.set("enabled", true, cx);
        bench.form.update(cx, |form, cx| {
            form.save(cx);
            form.discard(cx);
        });
        bench.set("name", "you", cx);
        a_second(cx);
        a_second(cx);
        // Neither put back nor saved again.
        assert_eq!(bench.saves(), 1);
        assert_eq!(bench.get("delay", cx), value(9));
        assert_eq!(bench.get("enabled", cx), value(false));
        assert_eq!(bench.unsaved(cx), ["name"]);
    }

    #[gpui_kit::test]
    fn a_bad_field_of_another_variant_holds_back_the_whole_table(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, PartialEq, FileType)]
        #[file(tag = "type")]
        enum Action {
            Key {
                code: i64,
            },
            Wait {
                #[file(range = 1..=50)]
                ms: i64,
            },
        }
        #[derive(Clone, Debug, PartialEq, FileType)]
        #[file(default = Host { action: Action::Key { code: 7 }, on: false })]
        struct Host {
            action: Action,
            on: bool,
        }
        let host = Host {
            action: Action::Key { code: 7 },
            on: false,
        };
        let store = Memory::new(&host);
        let sent = store.sent.clone();
        let form = cx.new(|_| Form::new(store).save_mode(SaveMode::Each));
        form.update(cx, |form, cx| {
            let wait = Action::Wait { ms: 99 }.to_value();
            form.set(&key_path("action"), wait, cx);
            form.set(&key_path("on"), Value::Bool(true), cx);
        });
        assert_eq!(*sent.borrow(), [Host { on: true, ..host }.to_value()]);
    }

    #[gpui_kit::test]
    fn a_renamed_entry_with_a_problem_is_not_lost(cx: &mut TestAppContext) {
        let shape = Shape::Map {
            keys: KeyRule::ID,
            value: Box::new(Size::shape()),
            options: MapOptions::default(),
        };
        let map = |key: &str, width| {
            let size = Size { width, note: None };
            Value::Table(vec![(key.to_owned(), size.to_value())])
        };
        let store = Memory::of(map("one", 1), shape);
        let sent = store.sent.clone();
        let form = cx.new(|_| Form::new(store).save_mode(SaveMode::Each));
        let set = |map: Value, cx: &mut TestAppContext| {
            form.update(cx, |form, cx| form.set(&KeyPath::default(), map, cx));
            cx.run_until_parked();
        };
        set(map("one", 999), cx);
        set(map("two", 999), cx);
        assert!(sent.borrow().is_empty(), "{:?}", sent.borrow());
        set(map("two", 9), cx);
        assert_eq!(*sent.borrow(), [map("two", 9)]);
    }

    #[gpui_kit::test]
    fn a_refused_text_stays_until_the_next_value(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        let delay = key_path("delay");
        let refuse = |form: &mut Form, cx: &mut Context<Form>| {
            form.refuse(&key_path("delay"), "abc".into(), "not a number".into(), cx);
        };
        bench.form.update(cx, refuse);
        bench.set("enabled", true, cx);
        assert_eq!(bench.get("delay", cx), value(5));
        bench.form.read_with(cx, |form, _| {
            assert_eq!(form.problem(&delay).unwrap().text.as_deref(), Some("abc"));
            assert!(form.is_dirty() && form.can_reset(&delay));
        });
        bench.form.update(cx, |form, cx| form.save(cx));
        assert_eq!(bench.saves(), 0);
        bench.set("delay", 6, cx);
        assert_eq!(bench.problems(cx), [""; 0]);
        bench.form.update(cx, refuse);
        bench.form.update(cx, |form, cx| form.reset(&delay, cx));
        assert_eq!(
            (bench.problems(cx).len(), bench.get("delay", cx)),
            (0, value(5))
        );
    }

    #[gpui_kit::test]
    fn a_problem_inside_a_setting_is_that_settings_problem(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        let bad = Size {
            width: 500,
            note: None,
        };
        bench.set("sizes", Value::List(vec![bad.to_value()]), cx);
        bench.form.read_with(cx, |form, _| {
            let mut path = key_path("sizes");
            assert!(form.problem(&path).is_some());
            path.0.push(Seg::Index(1));
            assert!(form.problem(&path).is_none());
            assert!(form.problem(&key_path("size")).is_none());
        });
    }

    #[gpui_kit::test]
    fn an_edit_during_a_save_survives_it(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Each, cx);
        bench.shared.borrow_mut().meanwhile = Some((key_path("nick"), Value::Str("al".into())));
        bench.set("delay", 9, cx);
        bench.set("delay", 10, cx);
        bench.set("enabled", true, cx);
        assert_eq!(bench.saves(), 1);
        // Even when nothing else holds the form.
        let Bench {
            form,
            shared,
            events,
        } = bench;
        let weak = form.downgrade();
        drop(form);
        a_second(cx);
        assert!(events.borrow().contains(&FormEvent::Reloaded(Vec::new())));
        a_second(cx);
        assert_eq!(shared.borrow().sent.len(), 2);
        let last = shared.borrow().sent[1].clone();
        let sent = |path| super::at(&last, &key_path(path).0).cloned();
        assert_eq!((sent("delay"), sent("enabled")), (value(10), value(true)));
        // What something else changed in the store wasn't put back.
        assert_eq!(sent("nick"), value("al"));
        cx.run_until_parked();
        cx.update(|_| {});
        assert!(weak.upgrade().is_none());
    }

    #[gpui_kit::test]
    fn a_failed_save_keeps_the_draft_and_says_why(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        bench.shared.borrow_mut().fail = Some(Failure {
            message: "the file is locked".into(),
            problems: vec![Problem {
                path: key_path("delay"),
                message: "not now".into(),
                text: None,
                blocks: false,
            }],
        });
        bench.set("delay", 9, cx);
        bench.form.update(cx, |form, cx| form.save(cx));
        a_second(cx);
        assert_eq!(bench.get("delay", cx), value(9));
        assert_eq!(bench.problems(cx), ["delay: not now"]);
        let message = "the file is locked";
        let status = bench.form.read_with(cx, |form, _| form.status().clone());
        assert_eq!(status, Status::Failed(message.into()));
        assert_eq!(
            bench.events().last(),
            Some(&FormEvent::SaveFailed(message.into()))
        );
        // The next change is unsaved, not failed.
        bench.set("enabled", true, cx);
        let status = bench.form.read_with(cx, |form, _| form.status().clone());
        assert_eq!(status, Status::Idle);
        // It can be tried again.
        bench.form.update(cx, |form, cx| form.save(cx));
        a_second(cx);
        assert_eq!(bench.saves(), 2);
        assert_eq!(bench.unsaved(cx), [""; 0]);
    }

    #[gpui_kit::test]
    fn a_save_can_be_waited_for(cx: &mut TestAppContext) {
        type Said = Rc<RefCell<Vec<Result<(), gpui_kit::SharedString>>>>;
        let ask = |bench: &Bench, cx: &mut TestAppContext| -> Said {
            let said = Said::default();
            let (task, says) = (
                cx.update(|cx| Form::save_and_wait(&bench.form, cx)),
                said.clone(),
            );
            cx.spawn(async move |_| {
                let result = task.await;
                says.borrow_mut().push(result);
            })
            .detach();
            cx.run_until_parked();
            said
        };
        for mode in [SaveMode::Draft, SaveMode::Each] {
            let bench = Bench::new(mode, cx);
            assert_eq!(*ask(&bench, cx).borrow(), [Ok(())], "nothing to save");
            bench.set("delay", 9, cx);
            let (first, second) = (ask(&bench, cx), ask(&bench, cx));
            assert!(first.borrow().is_empty(), "it still runs");
            a_second(cx);
            a_second(cx);
            assert_eq!(
                (&*first.borrow(), &*second.borrow()),
                (&vec![Ok(())], &vec![Ok(())])
            );

            bench.set("delay", 99, cx);
            bench.set("enabled", true, cx);
            let refused = ask(&bench, cx);
            a_second(cx);
            assert_eq!(*refused.borrow(), [Err("1 setting needs fixing".into())]);

            bench.set("delay", 10, cx);
            a_second(cx);
            bench.set("name", "you", cx);
            bench.shared.borrow_mut().fail = Some(Failure {
                message: "the disk is full".into(),
                problems: Vec::new(),
            });
            let failed = ask(&bench, cx);
            a_second(cx);
            a_second(cx);
            if mode == SaveMode::Draft {
                assert_eq!(*failed.borrow(), [Err("the disk is full".into())]);
            }
        }
        let shared = Shared {
            read_only: true,
            ..Shared::default()
        };
        let bench = Bench {
            form: cx.new(|_| Form::new(Fake(Rc::new(RefCell::new(shared))))),
            ..Bench::new(SaveMode::Draft, cx)
        };
        assert_eq!(*ask(&bench, cx).borrow(), [Err("look only".into())]);
    }

    #[gpui_kit::test]
    fn a_reload_keeps_unsaved_changes(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        bench.set("delay", 9, cx);
        let new = Settings {
            delay: 20,
            enabled: true,
            ..Settings::default()
        };
        bench.events();
        bench
            .form
            .update(cx, |form, cx| form.reload(new.to_value(), cx));
        assert_eq!(bench.get("delay", cx), value(9));
        assert_eq!(bench.get("enabled", cx), value(true));
        assert_eq!(bench.unsaved(cx), ["delay"]);
        let note = "delay was changed elsewhere too; your change was kept";
        assert_eq!(bench.events(), [FormEvent::Reloaded(vec![note.into()])]);
        // The same again is no news.
        bench
            .form
            .update(cx, |form, cx| form.reload(new.to_value(), cx));
        assert_eq!(bench.events(), []);
    }

    #[gpui_kit::test]
    fn a_reload_during_a_save_is_not_the_users_change(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        bench.set("delay", 9, cx);
        bench.form.update(cx, |form, cx| form.save(cx));
        let outside = |nick: &str| Settings {
            nick: Some(nick.into()),
            ..Settings::default()
        };
        let reload = |nick: &str, cx: &mut TestAppContext| {
            let new = outside(nick).to_value();
            bench.form.update(cx, |form, cx| form.reload(new, cx));
        };
        reload("al", cx);
        // The store has a newer one still by the time it saves.
        bench.form.update(cx, |form, cx| {
            let stored = Stored {
                value: outside("bo").to_value(),
                notes: Vec::new(),
            };
            form.finish_save(Ok(stored), cx);
        });
        assert_eq!(bench.get("nick", cx), value("bo"));
    }

    #[gpui_kit::test]
    fn a_reset_makes_no_table(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        let port = key_path("server.port");
        bench.form.update(cx, |form, cx| {
            form.refuse(&port, "abc".into(), "not a number".into(), cx);
            assert!(form.can_reset(&port));
            form.reset(&port, cx);
            assert!(!form.is_dirty() && !form.can_reset(&port));
        });
        assert_eq!(bench.get("server", cx), None);
    }

    #[gpui_kit::test]
    fn a_table_made_for_a_setting_goes_with_its_reset(cx: &mut TestAppContext) {
        let bench = Bench::new(SaveMode::Draft, cx);
        let reset = |path: &str, cx: &mut TestAppContext| {
            let path = key_path(path);
            bench.form.update(cx, |form, cx| form.reset(&path, cx));
        };
        bench.set("server.port", 9, cx);
        reset("server.port", cx);
        assert_eq!(bench.get("server", cx), None);
        // Something else is set in it.
        bench.set("server.host", "here", cx);
        bench.set("server.port", 9, cx);
        reset("server.port", cx);
        assert_eq!(bench.get("server.host", cx), value("here"));
        // The user's own stays.
        let bench = Bench::new(SaveMode::Draft, cx);
        let own = Settings {
            server: Some(Server {
                port: 9,
                ..Server::default()
            }),
            ..Settings::default()
        };
        bench.form.update(cx, |form, cx| {
            form.reload(own.to_value(), cx);
            form.reset(&key_path("server.port"), cx);
        });
        assert!(bench.get("server", cx).is_some());
    }

    #[gpui_kit::test]
    fn a_read_only_form_ignores_changes(cx: &mut TestAppContext) {
        let shared = Rc::new(RefCell::new(Shared {
            read_only: true,
            ..Shared::default()
        }));
        let form = cx.new(|_| Form::new(Fake(shared.clone())));
        let delay = key_path("delay");
        form.update(cx, |form, cx| {
            form.set(&delay, Value::Int(9), cx);
            form.refuse(&delay, "abc".into(), "no".into(), cx);
            form.save(cx);
            assert_eq!(form.read_only(), Some("look only"));
            assert_eq!(form.get(&delay), Some(Value::Int(5)));
            assert!(form.problems().is_empty() && !form.can_reset(&delay));
        });
        assert!(shared.borrow().sent.is_empty());
    }
}
