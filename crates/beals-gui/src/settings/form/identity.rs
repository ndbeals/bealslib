//! Which item of a list or map is which, while they are added, moved, renamed and removed.
//!
//! The form is told what its own controls do to an item ([`Form::set_items`]). After anything else (a reload, a reset, a
//! discard, a list that is set as a whole) it finds each one again by itself: a map's entry by its key, and a list's item
//! by its id. An item without an id is known by its place then, so it can't be told from another one that a reload put
//! there. What is cleared ([`Form::clear`]) is gone, and in a list those after it are one nearer.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use beals_config::{KeyPath, Seg, Shape, Value};
use gpui_kit::Context;

use super::{Form, FormEvent, Problem, is_within};
use crate::settings::items::id_of;
use crate::settings::values::{at, child_at, is_same_setting};

/// An item of a list or map that the form keeps track of. A control that is drawn for it, its refused input and the list's
/// selection all ask this where it is now, so that what is typed there doesn't end up in another one.
pub(in crate::settings) struct Anchor {
    /// Where the item's index or key is in its path.
    depth: usize,
    /// `None` once the item is gone.
    path: RefCell<Option<KeyPath>>,
}

impl Anchor {
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// Where the item is now. `None` if it is gone.
    pub fn path(&self) -> Option<KeyPath> {
        self.path.borrow().clone()
    }

    /// Where `path`, a setting that was drawn in the item, is now. `None` if the item is gone.
    pub fn moved(&self, path: &KeyPath) -> Option<KeyPath> {
        let item = self.path()?;
        let mut path = path.clone();
        path.0[..item.0.len()].clone_from_slice(&item.0);
        Some(path)
    }

    /// Its index or key now.
    pub fn place(&self) -> Option<Seg> {
        self.path().and_then(|mut path| path.0.pop())
    }
}

/// What happened to one item of a list or map, for [`Form::set_items`]. Another kind or value in its place is a
/// [`Form::set`] of the item: nothing moves then.
#[derive(Debug)]
pub(in crate::settings) enum ItemChange {
    /// A new one is there. In a list, those from there on are one further.
    Added(Seg),
    /// It is gone. In a list, those after it are one nearer.
    Removed(Seg),
    /// A list's item is at another index, and those between are one nearer to where it was.
    Moved { from: usize, to: usize },
    /// A map's entry has another key.
    Renamed(String, String),
}

impl ItemChange {
    /// Where the item that was at `seg` is now.
    fn went(&self, seg: &Seg) -> Option<Seg> {
        Some(match (self, seg) {
            (ItemChange::Removed(gone), _) if gone == seg => return None,
            (ItemChange::Removed(Seg::Index(gone)), Seg::Index(index)) if index > gone => {
                Seg::Index(index - 1)
            }
            (ItemChange::Added(Seg::Index(new)), Seg::Index(index)) if index >= new => {
                Seg::Index(index + 1)
            }
            (ItemChange::Moved { from, to }, Seg::Index(index)) => Seg::Index(match *index {
                index if index == *from => *to,
                index if (*from..=*to).contains(&index) => index - 1,
                index if (*to..=*from).contains(&index) => index + 1,
                index => index,
            }),
            (ItemChange::Renamed(from, to), Seg::Key(key)) if key == from => Seg::Key(to.clone()),
            _ => seg.clone(),
        })
    }
}

impl Form {
    /// The item at `path`, to ask later where it is. Whoever asks for the same item gets the same one.
    pub(in crate::settings) fn anchor(&mut self, path: &KeyPath) -> Rc<Anchor> {
        self.anchors.retain(|anchor| anchor.strong_count() > 0);
        let mut known = self.anchors.iter().filter_map(Weak::upgrade);
        if let Some(anchor) = known.find(|anchor| anchor.path.borrow().as_ref() == Some(path)) {
            return anchor;
        }
        let anchor = Rc::new(Anchor {
            depth: path.0.len().saturating_sub(1),
            path: RefCell::new(Some(path.clone())),
        });
        self.anchors.push(Rc::downgrade(&anchor));
        anchor
    }

    /// [`Form::set`] for the list or map at `path`, with what happened to one item of it. So the others keep their refused
    /// input, where they are now, as does the list or map itself.
    pub(in crate::settings) fn set_items(
        &mut self,
        path: &KeyPath,
        value: Value,
        change: &ItemChange,
        cx: &mut Context<Self>,
    ) {
        if self.read_only.is_some() {
            return;
        }
        self.put(path, Some(value), false);
        self.told(path, change);
        self.rejected
            .retain(|p| !is_within(&p.path, path) && !is_within(path, &p.path));
        self.changed(Some(FormEvent::Edited(path.clone())), cx);
    }

    /// Moves what the form knows inside the list or map at `path` to where `change` put it.
    pub(super) fn told(&mut self, path: &KeyPath, change: &ItemChange) {
        let depth = path.0.len();
        self.follow(|at| match at.0.get(depth) {
            Some(seg) if is_within(at, path) => {
                let mut at = at.clone();
                at.0[depth] = change.went(seg)?;
                Some(at)
            }
            _ => Some(at.clone()),
        });
    }

    /// Whether the form keeps track of an item inside what is at `path`.
    pub(super) fn has_items_in(&self, path: &KeyPath) -> bool {
        let mut anchors = self.anchors.iter().filter_map(Weak::upgrade);
        anchors.any(|anchor| {
            let at = anchor.path.borrow();
            at.as_ref()
                .is_some_and(|at| at.0.len() > path.0.len() && is_within(at, path))
        })
    }

    /// After a change at `path` that the form wasn't told the items of: finds each item and refused input inside it
    /// again. `before` is what was there. See [`found`] for `in_place`.
    pub(super) fn find_items(&mut self, path: &KeyPath, before: Option<&Value>, in_place: bool) {
        let now = self.get(path);
        let shape = self.child(path).map(|child| child.shape);
        self.follow(|at| {
            let inner = at.0.get(path.0.len()..).filter(|_| is_within(at, path));
            let Some(inner) = inner.filter(|inner| !inner.is_empty()) else {
                return Some(at.clone());
            };
            let inner = KeyPath(inner.to_vec());
            let inner = found(shape.as_ref()?, before?, now.as_ref()?, &inner, in_place)?;
            Some(KeyPath(path.0.iter().cloned().chain(inner.0).collect()))
        });
    }

    /// Moves each known item and each problem to where `went` says it is, or forgets it.
    fn follow(&mut self, went: impl Fn(&KeyPath) -> Option<KeyPath>) {
        let moved = |problem: &mut Problem| {
            let path = went(&problem.path);
            path.map(|path| problem.path = path).is_some()
        };
        self.problems.retain_mut(moved);
        for anchor in self.anchors.iter().filter_map(Weak::upgrade) {
            let mut path = anchor.path.borrow_mut();
            *path = path.take().and_then(|path| went(&path));
        }
    }
}

/// Where what was at `path` in `before` is in `now`. A map's entry has its key. A list's item is the first, second, ...
/// one with its id, as two can have the same one while the user types it; without an id it is in its place. `None` if it is
/// gone, or the item or entry that it was in.
///
/// `in_place`: an item whose id is gone is the one in its place, if the list is as long as it was and that one has an id
/// that is new: a reset or a discard gave it its old id back. Not after a reload, where it is another item. The same for
/// a map's entry and its key.
fn found(
    shape: &Shape,
    before: &Value,
    now: &Value,
    path: &KeyPath,
    in_place: bool,
) -> Option<KeyPath> {
    let (old_path, mut path) = (path, path.clone());
    let mut old = Some(before);
    for index in 0..path.0.len() {
        let list = old;
        old = list.and_then(|list| at(list, &old_path.0[index..=index]));
        let (Some(list), Some(item)) = (list, old) else {
            // Nothing was there yet, so nothing in it could move.
            break;
        };
        let (outer, inner) = path.0.split_at_mut(index);
        let shape = child_at(shape, now, outer).map(|child| child.shape.for_value(list));
        let new = at(now, outer)?;
        match (&shape, list, new) {
            (Some(Shape::List { id_key, .. }), Value::List(was), Value::List(items)) => {
                if let Some(id_key) = id_key
                    && let Seg::Index(place) = inner[0]
                    && let Some(id) = id_of(item, id_key)
                {
                    let its_id = |item: &Value| id_of(item, id_key);
                    let is_it = |item: &&Value| its_id(item).as_ref() == Some(&id);
                    let nth = was.iter().take(place).filter(is_it).count();
                    let mut same = items.iter().enumerate().filter(|(_, item)| is_it(item));
                    let same_place = || {
                        let here = items.get(place).and_then(its_id)?;
                        let is_new = was.iter().all(|item| its_id(item).as_ref() != Some(&here));
                        (in_place && is_new && was.len() == items.len()).then_some(place)
                    };
                    let to = same.nth(nth).map(|(to, _)| to).or_else(same_place)?;
                    inner[0] = Seg::Index(to);
                }
            }
            (Some(Shape::Map { .. }), Value::Table(was), Value::Table(entries)) => {
                if let Seg::Key(key) = &inner[0]
                    && entries.iter().all(|(name, _)| name != key)
                {
                    let place = was.iter().position(|(name, _)| name == key)?;
                    let (here, _) = entries.get(place)?;
                    let is_new = was.iter().all(|(name, _)| name != here);
                    if !(in_place && is_new && was.len() == entries.len()) {
                        return None;
                    }
                    inner[0] = Seg::Key(here.clone());
                }
            }
            (Some(Shape::List { .. } | Shape::Map { .. }), ..) => {}
            _ => continue,
        }
        at(new, &inner[..1])?;
    }
    // The table that it was in can be of another kind now.
    let setting = child_at(shape, now, &path.0)?;
    let was = child_at(shape, before, &old_path.0);
    was.is_none_or(|was| is_same_setting(&was.shape, &setting.shape))
        .then_some(path)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use beals_config::{FileType, KeyPath, Presence, Seg, Shape, Value};
    use gpui_kit::{AppContext, Entity, TestAppContext};

    use super::{Anchor, ItemChange};
    use crate::settings::testing::{Memory, field, map, table};
    use crate::settings::{Form, items, key_path};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    struct Profile {
        #[file(required)]
        id: String,
        level: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Rule {
        limit: i64,
    }

    /// Profiles with these ids, rules, which have none, with these limits, and a map with these keys.
    fn settings(ids: &[&str], limits: &[i64], keys: &[&str]) -> Value {
        let profile = |id: &&str| {
            let profile = Profile {
                id: (*id).to_owned(),
                level: 0,
            };
            profile.to_value()
        };
        let rule = |&limit: &i64| Rule { limit }.to_value();
        let flag = |key: &&str| ((*key).to_owned(), Value::Bool(false));
        Value::Table(vec![
            (
                "profiles".into(),
                Value::List(ids.iter().map(profile).collect()),
            ),
            (
                "rules".into(),
                Value::List(limits.iter().map(rule).collect()),
            ),
            (
                "flags".into(),
                Value::Table(keys.iter().map(flag).collect()),
            ),
        ])
    }

    fn open(value: Value, cx: &mut TestAppContext) -> Entity<Form> {
        let shape = table(vec![
            field("profiles", Vec::<Profile>::shape(), Presence::Required),
            field("rules", Vec::<Rule>::shape(), Presence::Required),
            field("flags", map(Shape::Bool), Presence::Required),
        ]);
        cx.new(|_| Form::new(Memory::of(value, shape)))
    }

    fn three(cx: &mut TestAppContext) -> Entity<Form> {
        open(settings(&["a", "b", "c"], &[1, 2, 3], &["one", "two"]), cx)
    }

    /// `profiles.1.level` as a path.
    fn path(text: &str) -> KeyPath {
        let seg = |part: &str| match part.parse() {
            Ok(index) => Seg::Index(index),
            Err(_) => Seg::Key(part.to_owned()),
        };
        KeyPath(text.split('.').map(seg).collect())
    }

    /// Where each item is known to be.
    fn places(items: &[Rc<Anchor>]) -> Vec<String> {
        let place = |item: &Rc<Anchor>| match item.path() {
            Some(path) => path.to_string(),
            None => "gone".to_owned(),
        };
        items.iter().map(place).collect()
    }

    /// Where the refused texts are.
    fn refused(form: &Form) -> Vec<String> {
        let mut problems = form.problems().iter();
        let refused = problems.by_ref().filter(|problem| problem.text.is_some());
        refused.map(|problem| problem.path.to_string()).collect()
    }

    fn refuse(form: &mut Form, at: &str, cx: &mut gpui_kit::Context<Form>) {
        form.refuse(&path(at), "abc".into(), "no".into(), cx);
    }

    #[gpui_kit::test]
    fn an_item_is_followed_through_what_the_form_is_told(cx: &mut TestAppContext) {
        // With ids and without: the form needs none when it is told.
        for list in ["profiles", "rules"] {
            three(cx).update(cx, |form, cx| {
                let at = key_path(list);
                let known = [0, 1, 2].map(|index| form.anchor(&path(&format!("{list}.{index}"))));
                let was = known.each_ref().map(|item| form.get(&item.path().unwrap()));
                assert!(Rc::ptr_eq(
                    &known[1],
                    &form.anchor(&path(&format!("{list}.1")))
                ));

                let items = form.get(&at).unwrap();
                let swapped = items::move_to(&items, 0, 1);
                let change = ItemChange::Moved { from: 0, to: 1 };
                form.set_items(&at, swapped, &change, cx);
                let moved = [1, 0, 2].map(|index| format!("{list}[{index}]"));
                assert_eq!(places(&known), moved);

                // Over more than one place, and back.
                for (from, to, moved) in [(0, 2, [0, 2, 1]), (2, 0, [1, 0, 2])] {
                    let items = items::move_to(&form.get(&at).unwrap(), from, to);
                    form.set_items(&at, items, &ItemChange::Moved { from, to }, cx);
                    let moved = moved.map(|index| format!("{list}[{index}]"));
                    assert_eq!(places(&known), moved);
                    let now = known.each_ref().map(|item| form.get(&item.path().unwrap()));
                    assert_eq!(now, was);
                }

                let Some(Value::List(mut items)) = form.get(&at) else {
                    panic!("a list");
                };
                items.insert(1, items[0].clone());
                let added = ItemChange::Added(Seg::Index(1));
                form.set_items(&at, Value::List(items), &added, cx);
                let moved = [2, 0, 3].map(|index| format!("{list}[{index}]"));
                assert_eq!(places(&known), moved);
                let now = known.each_ref().map(|item| form.get(&item.path().unwrap()));
                assert_eq!(now, was);

                let items = form.get(&at).unwrap();
                let first = Seg::Index(0);
                let without = items::remove(&items, &first);
                form.set_items(&at, without, &ItemChange::Removed(first), cx);
                let left = [
                    format!("{list}[1]"),
                    "gone".to_owned(),
                    format!("{list}[2]"),
                ];
                assert_eq!(places(&known), left);
            });
        }
    }

    #[gpui_kit::test]
    fn refused_input_stays_with_the_items_that_are_left(cx: &mut TestAppContext) {
        three(cx).update(cx, |form, cx| {
            // The last one is a new key, which is the map's.
            for at in ["profiles.1.level", "rules.2.limit", "flags.two", "flags"] {
                refuse(form, at, cx);
            }
            let (profiles, rules, flags) =
                (key_path("profiles"), key_path("rules"), key_path("flags"));
            let swapped = items::move_to(&form.get(&profiles).unwrap(), 0, 1);
            let change = ItemChange::Moved { from: 0, to: 1 };
            form.set_items(&profiles, swapped, &change, cx);
            let first = Seg::Index(0);
            let without = items::remove(&form.get(&rules).unwrap(), &first);
            form.set_items(&rules, without, &ItemChange::Removed(first), cx);
            let entries = form.get(&flags).unwrap();
            let renamed = items::rename(&map(Shape::Bool), &entries, "two", "three").unwrap();
            let told = ItemChange::Renamed("two".into(), "three".into());
            form.set_items(&flags, renamed, &told, cx);
            assert_eq!(
                refused(form),
                [
                    "profiles[0].level",
                    "rules[1].limit",
                    "flags.three",
                    "flags"
                ]
            );
            assert_eq!(form.get(&path("flags.three")), Some(Value::Bool(false)));

            // Only that of an item that is removed goes.
            let first = Seg::Index(0);
            let without = items::remove(&form.get(&profiles).unwrap(), &first);
            form.set_items(&profiles, without, &ItemChange::Removed(first), cx);
            assert_eq!(refused(form), ["rules[1].limit", "flags.three", "flags"]);
            // And all of a list that is set as a whole: each item has a new value then.
            form.set(&rules, Value::List(Vec::new()), cx);
            assert_eq!(refused(form), ["flags.three", "flags"]);
        });
    }

    #[gpui_kit::test]
    fn after_a_reload_an_item_is_found_by_its_id_or_key_or_else_by_its_place(
        cx: &mut TestAppContext,
    ) {
        three(cx).update(cx, |form, cx| {
            let known = ["profiles.2", "rules.1", "flags.two"].map(|at| form.anchor(&path(at)));
            let rule = form.get(&path("rules.1"));
            for at in ["profiles.2.level", "rules.1.limit", "flags.two"] {
                refuse(form, at, cx);
            }
            // The first of each is gone.
            form.reload(settings(&["b", "c"], &[2, 3], &["two"]), cx);
            assert_eq!(places(&known), ["profiles[1]", "rules[1]", "flags.two"]);
            assert_eq!(
                refused(form),
                ["profiles[1].level", "rules[1].limit", "flags.two"]
            );
            // The known limit: without an id, nothing tells that another rule is in that place now.
            assert_ne!(form.get(&path("rules.1")), rule);

            form.reload(settings(&["b"], &[2], &[]), cx);
            assert_eq!(places(&known), ["gone"; 3]);
            assert_eq!(refused(form), [""; 0]);
        });
    }

    /// As while the user types the id of the second one. What is refused there and its input are of one item.
    #[gpui_kit::test]
    fn two_items_with_one_id_are_told_apart_by_their_order(cx: &mut TestAppContext) {
        open(settings(&["a", "a"], &[], &[]), cx).update(cx, |form, cx| {
            let known = ["profiles.0", "profiles.1"].map(|at| form.anchor(&path(at)));
            refuse(form, "profiles.1.level", cx);
            form.reload(settings(&["new", "a", "a"], &[], &[]), cx);
            assert_eq!(places(&known), ["profiles[1]", "profiles[2]"]);
            assert_eq!(refused(form), ["profiles[2].level"]);
        });
    }

    #[gpui_kit::test]
    fn an_item_with_a_new_id_is_the_same_after_a_discard_but_not_after_a_reload(
        cx: &mut TestAppContext,
    ) {
        for reloads in [false, true] {
            three(cx).update(cx, |form, cx| {
                let item = form.anchor(&path("profiles.1"));
                if reloads {
                    form.reload(settings(&["a", "x", "c"], &[1, 2, 3], &["one", "two"]), cx);
                } else {
                    form.set(&path("profiles.1.id"), Value::Str("x".into()), cx);
                    assert_eq!(places(std::slice::from_ref(&item)), ["profiles[1]"]);
                    form.discard(cx);
                }
                let place = if reloads { "gone" } else { "profiles[1]" };
                assert_eq!(places(&[item]), [place]);
            });
        }
    }

    /// A key is to an entry what an id is to an item.
    #[gpui_kit::test]
    fn an_entry_with_a_new_key_is_the_same_after_a_discard_but_not_after_a_reload(
        cx: &mut TestAppContext,
    ) {
        for reloads in [false, true] {
            three(cx).update(cx, |form, cx| {
                let entry = form.anchor(&path("flags.two"));
                if reloads {
                    form.reload(settings(&["a", "b", "c"], &[1, 2, 3], &["one", "x"]), cx);
                } else {
                    let flags = key_path("flags");
                    let entries = form.get(&flags).unwrap();
                    let renamed = items::rename(&map(Shape::Bool), &entries, "two", "x").unwrap();
                    let told = ItemChange::Renamed("two".into(), "x".into());
                    form.set_items(&flags, renamed, &told, cx);
                    assert_eq!(places(std::slice::from_ref(&entry)), ["flags.x"]);
                    form.discard(cx);
                }
                let place = if reloads { "gone" } else { "flags.two" };
                assert_eq!(places(&[entry]), [place]);
            });
        }
    }

    /// As by an app's own button. What is typed for one of them must not make it again, or reach the next one.
    #[gpui_kit::test]
    fn an_entry_or_item_that_is_cleared_is_gone_and_the_later_ones_are_nearer(
        cx: &mut TestAppContext,
    ) {
        three(cx).update(cx, |form, cx| {
            let known = ["flags.one", "flags.two", "rules.0", "rules.1", "profiles.2"];
            let known = known.map(|at| form.anchor(&path(at)));
            refuse(form, "rules.1.limit", cx);
            for at in ["flags.one", "rules.0", "profiles.0"] {
                form.clear(&path(at), cx);
            }
            let left = ["gone", "flags.two", "gone", "rules[0]", "profiles[1]"];
            assert_eq!(places(&known), left);
            assert_eq!(refused(form), ["rules[0].limit"]);
        });
    }

    /// Not told, as by an app's own control or a reset: its items are found by their ids.
    #[gpui_kit::test]
    fn a_list_that_is_set_as_a_whole_keeps_its_items_apart(cx: &mut TestAppContext) {
        three(cx).update(cx, |form, cx| {
            let known = ["profiles.0", "profiles.2"].map(|at| form.anchor(&path(at)));
            let Value::Table(all) = settings(&["c", "new", "a"], &[], &[]) else {
                panic!("a table");
            };
            form.set(&key_path("profiles"), all[0].1.clone(), cx);
            assert_eq!(places(&known), ["profiles[2]", "profiles[0]"]);
            form.set(&path("profiles.0.level"), Value::Int(4), cx);
            assert_eq!(places(&known), ["profiles[2]", "profiles[0]"]);
            // Another id in a place is another item: only a reset or a discard gives an item its old id back.
            let Value::Table(all) = settings(&["c", "new", "x"], &[], &[]) else {
                panic!("a table");
            };
            form.set(&key_path("profiles"), all[0].1.clone(), cx);
            assert_eq!(places(&known), ["gone", "profiles[0]"]);
        });
    }
}
