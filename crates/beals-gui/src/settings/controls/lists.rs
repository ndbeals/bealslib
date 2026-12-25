//! Lists and maps of tables, each with the settings of the chosen item beside them; maps of single values; and one
//! table of several kinds.

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use beals_config::{Hints, KeyPath, Presence, Seg, Shape, Value};
use gpui_kit::base::{ElementExt, TestTextExt};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, Icon, IconName, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, ElementId, Entity, EntityId, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window, div, px,
};

use super::{Anchor, ItemChange, Kind, SettingField};
use crate::settings::items::{
    self, Entry, Rules, change_kind, detail, entries, kinds, new_item, rename, rules,
};
use crate::settings::layouts::{flat, spoken};
use crate::settings::parts::{Button, Field, Kind as Part};
use crate::settings::pending::{TextInput, after_pending};
use crate::settings::row::{Around, bin, danger_text, next_row, paragraphs, row_with, sentence};
use crate::settings::tree::words;
use crate::settings::values::at;
use crate::settings::{FormEvent, Item};

/// What is open in a list. The list itself is the form's.
#[derive(Default)]
struct List {
    /// Where the chosen item is.
    index: usize,
    /// Another number for each item that is chosen: what is typed for one doesn't show up in the next.
    choice: usize,
    /// The chosen item, which the form keeps track of.
    anchor: Option<Rc<Anchor>>,
    /// In a narrow place: whether the item is shown, and not the list.
    is_open: bool,
    /// The list inside the item that is open in place of its settings: its path in the item.
    inner: Vec<Seg>,
    removed: Option<Removed>,
    /// The list as it was after the form's last event: what a reset of the whole list is undone to.
    last: Option<Value>,
    is_wide: bool,
    _form: Option<Subscription>,
}

struct Removed {
    /// What is said of it.
    text: String,
    before: Value,
    after: Value,
    /// Where it was in `before`. `None`: the whole list was reset.
    at: Option<Seg>,
}

impl List {
    fn choose(&mut self, index: usize) {
        self.index = index;
        self.choice += 1;
        self.anchor = None;
        self.inner.clear();
    }

    /// Finds the chosen item among `places`, those of the list as it is now. If it is gone, the next one is chosen.
    fn settle(&mut self, places: &[Seg], field: &SettingField, cx: &mut App) {
        let last = places.len().saturating_sub(1);
        match self.anchor.as_ref().map(|anchor| anchor.place()) {
            Some(place) => match places
                .iter()
                .position(|other| Some(other) == place.as_ref())
            {
                Some(index) => self.index = index,
                None => self.choose(self.index.min(last)),
            },
            None if self.index > last => self.choose(last),
            None => {}
        }
        if self.anchor.is_none()
            && let Some(place) = places.get(self.index)
        {
            self.anchor = field.anchor(place, cx);
        }
    }

    /// Where the chosen item is in `list`, which may be newer than what was drawn.
    fn at(&self, list: &Value) -> Option<Seg> {
        let here = Seg::Index(self.index);
        match &self.anchor {
            Some(anchor) => anchor.place(),
            None => at(list, std::slice::from_ref(&here)).map(|_| here),
        }
    }
}

/// An item of a list that is dragged to another place.
struct Dragged {
    /// The list's own [`List`]: it can't be dropped in another one.
    list: EntityId,
    title: SharedString,
    /// Where it was drawn.
    index: usize,
    /// It, wherever a reload puts it meanwhile. Set when the drag starts.
    anchor: OnceCell<Rc<Anchor>>,
}

/// The name of the dragged item, beside the pointer.
struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .max_w_64()
            .truncate()
            .px_2()
            .py_1()
            .text_sm()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .child(self.0.clone())
    }
}

/// A list or map of tables, as it is drawn now.
struct Shown<'a> {
    field: &'a SettingField,
    rules: Rules,
    value: Value,
    entries: Vec<Entry>,
    state: Entity<List>,
    read_only: bool,
}

/// A list or map of tables: its items, and the settings of the chosen one. Beside each other if there is room and it
/// isn't inside another one, else one at a time.
pub fn items(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let item = field.item();
    let options = field.controls.list_options(&item.path);
    let value = field.value(cx).unwrap_or_else(|| empty(&item.shape));
    let mut rules = rules(&item.shape, &value);
    rules.add &= options.add;
    rules.remove &= options.remove;
    rules.reorder &= options.reorder;
    let entries = field.controls.entries(item, &value);
    let depth = item.path.0.len();
    let asked = field.form().read(cx).asked.clone();
    let asked = asked.filter(|asked| asked.0.len() > depth && asked.0.starts_with(&item.path.0));
    let state = window.use_keyed_state(field.state_id("items"), cx, |_, cx| List {
        _form: Some({
            let own = field.clone();
            cx.subscribe(field.form(), move |list: &mut List, _, event, cx| {
                let path = own.path();
                let now = path.as_ref().map(|_| {
                    let value = own.value(cx);
                    value.unwrap_or_else(|| empty(&own.item().shape))
                });
                let before = std::mem::replace(&mut list.last, now.clone());
                // The row's button takes every item away at one click: that can be undone as a removal can.
                if let (FormEvent::Restored(at), Some(now), Some(before)) = (event, now, before)
                    && path.as_ref() == Some(at)
                    && before != now
                {
                    list.removed = Some(Removed {
                        text: "Reset to the default".to_owned(),
                        before,
                        after: now,
                        at: None,
                    });
                    cx.notify();
                }
            })
        }),
        ..List::default()
    });
    let is_asked = |entry: &Entry| {
        asked
            .as_ref()
            .is_some_and(|asked| entry.at == asked.0[depth])
    };
    let asked_index = entries.iter().position(is_asked);
    if asked.is_some() && asked_index.is_none() {
        // It is gone. Asking on would keep opening the items around it.
        field.form().update(cx, |form, _| form.asked = None);
    }
    let places: Vec<Seg> = entries.iter().map(|entry| entry.at.clone()).collect();
    state.update(cx, |list, cx| {
        if let Some(index) = asked_index {
            if index != list.index {
                list.choose(index);
            }
            list.inner.clear();
            list.is_open = true;
        }
        list.settle(&places, field, cx);
        list.last.get_or_insert_with(|| value.clone());
    });
    let shown = Shown {
        read_only: field.read_only(cx),
        field,
        rules,
        value,
        entries,
        state: state.clone(),
    };
    let (is_wide, is_open, index) = {
        let list = state.read(cx);
        (
            list.is_wide && field.inside.is_empty(),
            list.is_open,
            list.index,
        )
    };
    let detail = (is_wide || is_open)
        .then(|| shown.entries.get(index))
        .flatten()
        .map(|entry| shown.detail(entry, asked.as_ref(), !is_wide, window, cx));
    let list =
        (is_wide || detail.is_none()).then(|| shown.list(is_wide.then_some(index), window, cx));
    let reorder = shown.rules.reorder && !shown.read_only;
    let moved = shown.mover();
    let measured = state.clone();
    h_flex()
        .id(field.id("control"))
        .relative()
        .w_full()
        .items_start()
        .gap_4()
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            let keystroke = &event.keystroke;
            if keystroke.modifiers.alt && matches!(&*keystroke.key, "up" | "down") {
                if reorder {
                    moved(keystroke.key == "down", cx);
                }
                // Never on to a list around this one.
                cx.stop_propagation();
            }
        })
        .on_prepaint(move |bounds, _, cx| {
            let is_wide = bounds.size.width >= px(640.);
            if measured.read(cx).is_wide != is_wide {
                measured.update(cx, |list, cx| {
                    list.is_wide = is_wide;
                    cx.notify();
                });
            }
        })
        .children(list.map(|list| match is_wide {
            true => div().w_48().flex_none().child(list),
            false => div().w_full().child(list),
        }))
        .children(detail.map(|detail| div().flex_1().min_w_0().child(detail)))
        .into_any_element()
}

impl Shown<'_> {
    fn id(&self, part: &str) -> ElementId {
        ElementId::Name(format!("{part}:{}", self.field.item().path).into())
    }

    /// The items' names, Add, and Undo after one was removed.
    /// `chosen`: the one that is open beside them.
    fn list(&self, chosen: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
        let form = self.field.form().read(cx);
        let muted = cx.theme().muted_foreground;
        let can_move = self.rules.reorder && !self.read_only;
        let entries = self.entries.iter().enumerate().map(|(index, entry)| {
            let has_problem = form.problem(&self.path_of(entry)).is_some();
            let state = self.state.clone();
            let id = self.id(&format!("entry:{index}"));
            let button = Button::new(id, Part::Ghost, &self.field.controls)
                .label(entry.title.clone())
                .name(spoken(&entry.title, 0, has_problem))
                .row(Some(index) == chosen)
                .when(!entry.is_titled, |button| button.color(muted))
                .when(has_problem, |button| button.icon(IconName::TriangleAlert))
                .on_click(move |_, _, cx| {
                    state.update(cx, |list, cx| {
                        if index != list.index {
                            list.choose(index);
                        }
                        list.is_open = true;
                        cx.notify();
                    });
                });
            match can_move {
                true => self.movable(index, entry, button),
                false => button.into_any_element(),
            }
        });
        let entries: Vec<_> = entries.collect();
        let removed = self.state.read(cx).removed.as_ref();
        let removed = removed.filter(|removed| removed.after == self.value);
        let undo = removed.map(|removed| {
            let (field, before) = (self.field.clone(), removed.before.clone());
            let at = removed.at.clone();
            let text = SharedString::from(removed.text.clone());
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(muted)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(text.clone())
                        .test_text(text),
                )
                .child(
                    Button::new(self.id("undo"), Part::Ghost, &self.field.controls)
                        .label("Undo")
                        .on_click(move |_, _, cx| {
                            let (field, before, at) = (field.clone(), before.clone(), at.clone());
                            after_pending(&field.form().clone(), cx, move |cx| {
                                let Some(at) = at else {
                                    return field.set(before, cx);
                                };
                                if let Some(list) = field.value(cx) {
                                    // A list has it where it was, or at the end.
                                    let back = match &at {
                                        Seg::Index(index) => Seg::Index(*index.min(&length(&list))),
                                        key => key.clone(),
                                    };
                                    let list = items::restore(&list, &before, &at);
                                    field.set_items(list, &ItemChange::Added(back), cx);
                                }
                            });
                        }),
                )
        });
        let add = self.rules.add.then(|| self.add(window, cx)).flatten();
        v_flex()
            .w_full()
            .gap_1()
            .children(entries)
            .children(undo)
            .children(add)
            .into_any_element()
    }

    /// The row of an item that can be dragged, and that another one can be dropped on to take its place.
    fn movable(&self, index: usize, entry: &Entry, row: Button) -> AnyElement {
        let list = self.state.entity_id();
        let dragged = Dragged {
            list,
            title: entry.title.clone().into(),
            index,
            anchor: OnceCell::new(),
        };
        let (field, at) = (self.field.clone(), entry.at.clone());
        let drops_on = self.field.clone();
        div()
            .id(self.id(&format!("place:{index}")))
            .w_full()
            .on_drag(dragged, move |dragged, _, _, cx| {
                if let Some(anchor) = field.anchor(&at, cx) {
                    let _ = dragged.anchor.set(anchor);
                }
                cx.new(|_| Ghost(dragged.title.clone()))
            })
            .can_drop(move |dragged, _, _| {
                let dragged = dragged.downcast_ref::<Dragged>();
                dragged.is_some_and(|dragged| dragged.list == list)
            })
            // A line on the side where it goes.
            .drag_over::<Dragged>(move |row, dragged, _, cx| {
                let line = match index.cmp(&dragged.index) {
                    Ordering::Less => row.border_t_2(),
                    Ordering::Equal => row,
                    Ordering::Greater => row.border_b_2(),
                };
                line.border_color(cx.theme().primary)
            })
            .on_drop(move |dragged: &Dragged, _, cx| {
                let Some(anchor) = dragged.anchor.get().cloned() else {
                    return;
                };
                let here = move |_: &Value, _: &App| match anchor.place()? {
                    Seg::Index(from) => Some((from, index)),
                    Seg::Key(_) => None,
                };
                move_item(&drops_on, here, cx);
            })
            .child(row)
            .into_any_element()
    }

    fn add(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let state = self.state.clone();
        let added = move |list: &Value, cx: &mut App| {
            let last = length(list).saturating_sub(1);
            state.update(cx, |list, cx| {
                list.choose(last);
                list.is_open = true;
                cx.notify();
            });
        };
        if matches!(self.field.item().shape, Shape::Map { .. }) {
            return add_key(self.field, &self.rules, added, window, cx);
        }
        if self.read_only {
            return None;
        }
        let button = Button::new(self.id("add"), Part::Outline, &self.field.controls)
            .icon(IconName::Plus)
            .label("Add");
        let field = self.field.clone();
        let name = singular(field.item());
        let add = move |kind: Option<&str>, cx: &mut App| {
            let shape = &field.item().shape;
            let list = field.value(cx).unwrap_or_else(|| empty(shape));
            let new = new_item(shape, &list, kind, kind.unwrap_or(&name));
            let end = Seg::Index(length(&list));
            let list = items::add(&list, new, None);
            field.set_items(list.clone(), &ItemChange::Added(end), cx);
            added(&list, cx);
        };
        if self.rules.kinds.is_empty() {
            let button = button.on_click(move |_, _, cx| add(None, cx));
            return Some(h_flex().child(button).into_any_element());
        }
        let names = self.rules.kinds.iter().map(|(name, _)| (*name).to_owned());
        let pick = move |kind: &str, cx: &mut App| add(Some(kind), cx);
        Some(menu(button, names.collect(), pick))
    }

    /// The settings of one item, with what can be done to it.
    fn detail(
        &self,
        entry: &Entry,
        asked: Option<&KeyPath>,
        has_back: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let path = self.path_of(entry);
        let (choice, anchor) = {
            let list = self.state.read(cx);
            (list.choice, list.anchor.clone())
        };
        let value = at(&self.value, std::slice::from_ref(&entry.at));
        let (table, kind) = value.and_then(|value| detail(&entry.shape, value)).unzip();
        let tree = table.map(|table| self.field.controls.tree_at(&table, &path).sections);
        let tree = tree.unwrap_or_default();
        if let Some(asked) = asked {
            let mut items = flat(&tree).into_iter().flat_map(|section| &section.groups);
            let inner = items.find_map(|group| {
                let mut items = group.items.iter();
                items.find(|item| {
                    let is_in = asked.0.len() > item.path.0.len();
                    is_in && asked.0.starts_with(&item.path.0) && self.field.controls.is_list(item)
                })
            });
            match inner {
                // The list inside takes it on from there.
                Some(item) => {
                    let inner = item.path.0[path.0.len()..].to_vec();
                    self.state.update(cx, |list, _| list.inner = inner);
                }
                None => self.field.form().update(cx, |form, _| form.asked = None),
            }
        }
        let inner = self.state.read(cx).inner.clone();
        let inner = flat(&tree)
            .into_iter()
            .flat_map(|section| &section.groups)
            .flat_map(|group| &group.items)
            .find(|item| !inner.is_empty() && item.path.0[path.0.len()..] == inner)
            .cloned();
        let kind = kind.flatten();
        // What the controls keep belongs to this item only, and to its kind: another one can have the same fields.
        let id = format!("item:{choice}:{}", kind.as_deref().unwrap_or_default());
        let id = ElementId::Name(id.into());
        window.with_id(id, |window| {
            if let Some(inner) = inner {
                let title = SharedString::from(inner.title.clone());
                let field = self.field.child(inner, anchor.as_ref());
                return v_flex()
                    .w_full()
                    .gap_2()
                    .child(self.back(entry.title.clone(), |list| list.inner.clear()))
                    .child(div().font_semibold().child(title.clone()).test_text(title))
                    .child(field.control(window, cx))
                    .into_any_element();
            }
            let back = has_back.then(|| {
                let title = self.field.item().title.clone();
                self.back(title, |list| list.is_open = false)
            });
            let name = match (&entry.at, &anchor) {
                (Seg::Key(_), Some(anchor)) if self.rules.keys.is_none() => {
                    Some(self.name(entry, anchor, window, cx))
                }
                _ => None,
            };
            let kind = kind.map(|kind| {
                let button = Button::new(self.id("kind"), Part::Outline, &self.field.controls)
                    .label(words(&kind))
                    .name(format!("Kind: {}", words(&kind)))
                    .disabled(self.read_only);
                let names = self.rules.kinds.iter().map(|(name, _)| (*name).to_owned());
                menu(button, names.collect(), self.change_kind(entry))
            });
            let title = SharedString::from(entry.title.clone());
            let bar = h_flex()
                .w_full()
                .gap_1()
                .children(back)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_semibold()
                        .child(title.clone())
                        .test_text(title),
                )
                .children((!self.read_only).then(|| self.actions(entry)));
            let nested = Some(&self.state);
            let rows = rows(
                self.field,
                &tree,
                anchor.as_ref(),
                &path,
                nested,
                window,
                cx,
            );
            v_flex()
                .w_full()
                .child(bar)
                .children(name)
                .children(kind.map(|kind| div().py_2().child(kind)))
                .children(rows)
                .into_any_element()
        })
    }

    fn back(&self, label: String, change: impl Fn(&mut List) + 'static) -> Button {
        let state = self.state.clone();
        Button::new(self.id("back"), Part::Ghost, &self.field.controls)
            .icon(IconName::ChevronLeft)
            .label(label.clone())
            .name(format!("Back to {label}"))
            .on_click(move |_, _, cx| {
                state.update(cx, |list, cx| {
                    change(list);
                    cx.notify();
                });
            })
    }

    /// Up, Down, Duplicate and Remove, as far as they are allowed.
    fn actions(&self, entry: &Entry) -> AnyElement {
        let last = self.entries.len().saturating_sub(1);
        let place = match entry.at {
            Seg::Index(index) => index,
            Seg::Key(_) => 0,
        };
        let button = |part: &str, icon: Icon, label: &str| {
            Button::new(self.id(part), Part::Ghost, &self.field.controls)
                .icon(icon)
                .tooltip(label.to_owned())
                .name(format!("{label} {}", entry.title))
        };
        let step = |part, icon, label, down| {
            let mover = self.mover();
            let is_end = place == if down { last } else { 0 };
            button(part, Icon::new(icon), label)
                .disabled(is_end)
                .on_click(move |_, _, cx| mover(down, cx))
        };
        let moves = self.rules.reorder.then(|| {
            [
                step("up", IconName::ChevronUp, "Move up", false),
                step("down", IconName::ChevronDown, "Move down", true),
            ]
        });
        let duplicate = (self.rules.add && self.rules.remove).then(|| {
            let rules = self.rules.clone();
            button("duplicate", Icon::new(IconName::Copy), "Duplicate").on_click(self.edit(
                move |list, at| {
                    let after = items::duplicate(list, at, &rules);
                    let copy = next(&after, at).filter(|_| length(&after) > length(list))?;
                    Some((after, ItemChange::Added(copy)))
                },
                // A map's copy is after it as well.
                |list, _, _, _| list.choose(list.index + 1),
            ))
        });
        let shipped = entry.shipped.clone();
        let is_as_shipped = shipped.as_ref() == at(&self.value, std::slice::from_ref(&entry.at));
        let title = entry.title.clone();
        let remove = (self.rules.remove && !is_as_shipped).then(|| match shipped {
            Some(shipped) => {
                let (field, state) = (self.field.clone(), self.state.clone());
                let reset = button("remove", Icon::new(IconName::Undo2), "Reset");
                reset.on_click(move |_, _, cx| {
                    let shipped = shipped.clone();
                    replace(&field, &state, move |_| shipped, cx);
                })
            }
            None => button("remove", bin(), "Remove").on_click(self.edit(
                |list, at| {
                    let after = items::remove(list, at);
                    Some((after, ItemChange::Removed(at.clone())))
                },
                move |list, after, before, at| {
                    list.removed = Some(Removed {
                        text: format!("Removed {title}"),
                        before,
                        after: after.clone(),
                        at: Some(at.clone()),
                    });
                    list.is_open = false;
                    list.choose(list.index.min(length(after).saturating_sub(1)));
                },
            )),
        });
        h_flex()
            .flex_none()
            .children(moves.into_iter().flatten())
            .children(duplicate)
            .children(remove)
            .into_any_element()
    }

    /// Changes the list as it is once the form has what is pending. `edit` gives the new one, and what that did to the
    /// chosen item for the form to know, or nothing if it can't be done.
    fn edit(
        &self,
        edit: impl Fn(&Value, &Seg) -> Option<(Value, ItemChange)> + 'static,
        then: impl Fn(&mut List, &Value, Value, &Seg) + 'static,
    ) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
        let (field, state) = (self.field.clone(), self.state.clone());
        let change = Rc::new(move |cx: &mut App| {
            let Some(before) = field.value(cx) else {
                return;
            };
            let Some(at) = state.read(cx).at(&before) else {
                return;
            };
            let Some((after, change)) = edit(&before, &at) else {
                return;
            };
            field.set_items(after.clone(), &change, cx);
            state.update(cx, |list, cx| {
                then(list, &after, before, &at);
                cx.notify();
            });
        });
        let form = self.field.form().clone();
        move |_, _, cx| {
            let change = change.clone();
            after_pending(&form, cx, move |cx| change(cx));
        }
    }

    /// Moves the chosen item down or up.
    fn mover(&self) -> impl Fn(bool, &mut App) + 'static {
        let (field, state) = (self.field.clone(), self.state.clone());
        move |down, cx| {
            let state = state.clone();
            let step = move |list: &Value, cx: &App| {
                let Some(Seg::Index(from)) = state.read(cx).at(list) else {
                    return None;
                };
                let to = if down {
                    Some(from + 1)
                } else {
                    from.checked_sub(1)
                };
                Some((from, to?))
            };
            move_item(&field, step, cx);
        }
    }

    fn change_kind(&self, entry: &Entry) -> impl Fn(&str, &mut App) + 'static {
        let (field, state) = (self.field.clone(), self.state.clone());
        let shape = entry.shape.clone();
        move |kind, cx| {
            let (shape, kind) = (shape.clone(), kind.to_owned());
            replace(
                &field,
                &state,
                move |old| change_kind(&shape, old, &kind),
                cx,
            );
        }
    }

    /// The input for a map's key.
    fn name(
        &self,
        entry: &Entry,
        anchor: &Rc<Anchor>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let own = entry_field(self.field, entry, anchor);
        let (field, anchor) = (self.field.clone(), anchor.clone());
        let take = move |to: &str, _: bool, cx: &mut App| {
            if let Some(map) = field.value(cx)
                && let Some(from) = key_of(&anchor).filter(|from| from != to)
            {
                let map = rename(&field.item().shape, &map, &from, to)?;
                let renamed = ItemChange::Renamed(from, to.to_owned());
                field.set_items(map, &renamed, cx);
            }
            Ok(())
        };
        let input = key_input(self.field, Some(&own), "Name", take, window, cx);
        v_flex()
            .py_2()
            .gap_1()
            .child(div().text_sm().font_medium().child("Name"))
            .children(input)
            .into_any_element()
    }

    fn path_of(&self, entry: &Entry) -> KeyPath {
        let mut path = self.field.item().path.clone();
        path.0.push(entry.at.clone());
        path
    }
}

/// The rows of the settings in `sections`, with their headings. With `nested`, the state of the list they are in, a
/// list among them is a button that opens it there.
fn rows(
    field: &SettingField,
    sections: &[crate::settings::Section],
    anchor: Option<&Rc<Anchor>>,
    path: &KeyPath,
    nested: Option<&Entity<List>>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let muted = cx.theme().muted_foreground;
    let mut rows = Vec::new();
    let mut is_after_row = false;
    for section in flat(sections) {
        if section.advanced && !field.look.advanced {
            continue;
        }
        // What is right in the item needs no heading.
        if section.id != "group:" {
            let title = SharedString::from(section.title.clone());
            let heading = div().pt_4().font_semibold().child(title.clone());
            rows.push(heading.test_text(title).into_any_element());
            is_after_row = false;
            if !section.doc.is_empty() {
                let doc = div()
                    .text_sm()
                    .text_color(muted)
                    .child(paragraphs(&section.doc));
                rows.push(doc.into_any_element());
            }
        }
        for group in &section.groups {
            let mut items = group.items.iter();
            let is_shown = |item: &&Rc<Item>| field.look.advanced || !item.hints.advanced;
            if let Some(title) = group.title
                && items.clone().any(|item| is_shown(&item))
            {
                let title = div().pt_4().text_sm().font_semibold().child(title);
                rows.push(title.into_any_element());
                is_after_row = false;
            }
            for item in items.by_ref().filter(is_shown) {
                let child = field.child(item.clone(), anchor);
                let state = nested.filter(|_| field.controls.is_list(item));
                let control = state.map(|state| {
                    let count = child.value(cx).map_or(0, |list| length(&list));
                    let label = match count {
                        1 => "1 item".to_owned(),
                        count => format!("{count} items"),
                    };
                    let inner = item.path.0[path.0.len()..].to_vec();
                    let state = state.clone();
                    Button::new(child.id("inside"), Part::Outline, &field.controls)
                        .medium()
                        .label(label.clone())
                        .name(format!("{}: {label}", item.title))
                        .on_click(move |_, _, cx| {
                            state.update(cx, |list, cx| {
                                list.inner.clone_from(&inner);
                                cx.notify();
                            });
                        })
                        .into_any_element()
                });
                let around = Around {
                    descriptions: field.look.descriptions,
                    control,
                    ..Around::default()
                };
                let row = row_with(&child, around, window, cx);
                rows.push(next_row(row, &mut is_after_row, cx));
            }
        }
    }
    rows
}

/// A map of single values: a row for each key.
pub fn pairs(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let item = field.item();
    let options = field.controls.list_options(&item.path);
    let value = field.value(cx).unwrap_or_else(|| empty(&item.shape));
    let mut rules = rules(&item.shape, &value);
    rules.add &= options.add;
    rules.remove &= options.remove;
    let read_only = field.read_only(cx);
    // Kept from one frame to the next, so that only a new entry is looked for among all that the form knows.
    let kept = window.use_keyed_state(field.state_id("entries"), cx, |_, _| {
        Vec::<Rc<Anchor>>::new()
    });
    let here = field.path();
    // Not those of another item's map, which was drawn in this place before.
    let own = |anchor: &Rc<Anchor>| {
        let mut path = anchor.path()?;
        let Seg::Key(key) = path.0.pop()? else {
            return None;
        };
        (Some(path) == here).then(|| (key, anchor.clone()))
    };
    let mut known: HashMap<String, Rc<Anchor>> = kept.read(cx).iter().filter_map(own).collect();
    let mut anchors = Vec::new();
    let mut rows = Vec::new();
    for entry in entries(item, &value) {
        let Seg::Key(key) = entry.at.clone() else {
            continue;
        };
        let anchor = known.remove(&key).or_else(|| field.anchor(&entry.at, cx));
        let Some(anchor) = anchor else {
            continue;
        };
        anchors.push(anchor.clone());
        let child = entry_field(field, &entry, &anchor);
        // What its control keeps is this entry's, and not that of one that was here under the same key and is gone.
        let row = window.with_id(Rc::as_ptr(&anchor).addr(), |window| {
            row_with(&child, Around::default(), window, cx)
        });
        let remove = (rules.remove && !read_only).then(|| {
            let field = field.clone();
            Button::new(child.id("remove"), Part::Ghost, &field.controls)
                .icon(bin())
                .name(format!("Remove {key}"))
                .on_click(move |_, _, cx| {
                    let (field, key) = (field.clone(), key.clone());
                    after_pending(&field.form().clone(), cx, move |cx| {
                        if let Some(map) = field.value(cx) {
                            let key = Seg::Key(key);
                            let map = items::remove(&map, &key);
                            field.set_items(map, &ItemChange::Removed(key), cx);
                        }
                    });
                })
        });
        rows.push(
            h_flex()
                .w_full()
                .gap_2()
                .child(div().flex_1().min_w_0().child(row))
                .children(remove),
        );
    }
    kept.update(cx, |kept, _| *kept = anchors);
    let add = rules
        .add
        .then(|| add_key(field, &rules, |_, _| {}, window, cx));
    v_flex()
        .id(field.id("control"))
        .w_full()
        .children(rows)
        .children(add.flatten())
        .into_any_element()
}

/// The key of a map's entry now. `None` if it is gone.
fn key_of(entry: &Anchor) -> Option<String> {
    match entry.place()? {
        Seg::Key(key) => Some(key),
        Seg::Index(_) => None,
    }
}

/// The place after `at` in a list or map.
fn next(list: &Value, at: &Seg) -> Option<Seg> {
    match (list, at) {
        (Value::List(items), Seg::Index(index)) => {
            (index + 1 < items.len()).then_some(Seg::Index(index + 1))
        }
        (Value::Table(entries), Seg::Key(key)) => {
            let index = entries.iter().position(|(name, _)| name == key)?;
            let (key, _) = entries.get(index + 1)?;
            Some(Seg::Key(key.clone()))
        }
        _ => None,
    }
}

/// Moves an item of a list, once the form has what is pending. `places` says from where to where in the list as it is then. The
/// form moves the chosen item, and what is typed in each, with it.
fn move_item(
    field: &SettingField,
    places: impl FnOnce(&Value, &App) -> Option<(usize, usize)> + 'static,
    cx: &mut App,
) {
    let field = field.clone();
    after_pending(&field.form().clone(), cx, move |cx| {
        let Some(before) = field.value(cx) else {
            return;
        };
        let Some((from, to)) = places(&before, cx) else {
            return;
        };
        let after = items::move_to(&before, from, to);
        if after != before {
            field.set_items(after, &ItemChange::Moved { from, to }, cx);
        }
    });
}

/// Puts what `new` makes of the chosen item in its place, once the form has what is pending: another kind, or the item as
/// it was shipped.
fn replace(
    field: &SettingField,
    state: &Entity<List>,
    new: impl FnOnce(&Value) -> Value + 'static,
    cx: &mut App,
) {
    let (field, state) = (field.clone(), state.clone());
    after_pending(&field.form().clone(), cx, move |cx| {
        let Some(list) = field.value(cx) else {
            return;
        };
        let Some(place) = state.read(cx).at(&list) else {
            return;
        };
        if let Some(old) = at(&list, std::slice::from_ref(&place)) {
            field.set_item(&place, new(old), cx);
        }
    });
}

/// An entry of the map `field`, as a setting.
fn entry_field(field: &SettingField, entry: &Entry, anchor: &Rc<Anchor>) -> SettingField {
    let mut path = field.item().path.clone();
    path.0.push(entry.at.clone());
    let item = Item {
        path,
        title: key_of(anchor).unwrap_or_default(),
        doc: String::new(),
        icon: None,
        shape: entry.shape.clone(),
        type_name: None,
        presence: Presence::Required,
        custom: None,
        hints: Hints {
            // What the map's values count, not its keys.
            unit: field.item().hints.unit,
            ..Hints::default()
        },
    };
    field.child(Rc::new(item), Some(anchor))
}

/// One table of several kinds: which kind, and its settings.
pub fn tagged(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let item = field.item();
    let shown = field
        .value(cx)
        .and_then(|value| detail(&item.shape, &value));
    let (table, kind) = shown.unzip();
    let kind = kind.flatten();
    let label = kind
        .as_deref()
        .map(words)
        .unwrap_or_else(|| "Not set".to_owned());
    let button = Button::new(field.id("control"), Part::Outline, &field.controls)
        .medium()
        .label(label.clone())
        .name(format!("{}: {label}", item.title))
        .disabled(field.read_only(cx));
    let mut names: Vec<String> = Vec::new();
    names.extend(
        kinds(&item.shape)
            .into_iter()
            .map(|(name, _)| name.to_owned()),
    );
    let is_optional = item.presence == Presence::Optional;
    if is_optional {
        // No kind has this name.
        names.insert(0, String::new());
    }
    let writer = field.clone();
    let menu = menu(button, names, move |kind, cx| {
        let (writer, kind) = (writer.clone(), kind.to_owned());
        after_pending(&writer.form().clone(), cx, move |cx| {
            if kind.is_empty() {
                return writer.clear(cx);
            }
            let old = writer.value(cx).unwrap_or(Value::Table(Vec::new()));
            writer.set(change_kind(&writer.item().shape, &old, &kind), cx);
        });
    });
    let tree = table.map(|table| field.controls.tree_at(&table, &item.path).sections);
    let tree = tree.unwrap_or_default();
    // Another kind can have the same fields.
    let id = ElementId::Name(format!("kind:{}", kind.unwrap_or_default()).into());
    let rows = window.with_id(id, |window| {
        rows(field, &tree, None, &item.path, None, window, cx)
    });
    v_flex()
        .w_full()
        .child(menu)
        .children(rows)
        .into_any_element()
}

/// Adds an entry to a map: one of the keys that it lists, or the one that is typed. `then` is only called for one that was
/// entered: for one that was left, the user is somewhere else by then.
fn add_key(
    field: &SettingField,
    rules: &Rules,
    then: impl Fn(&Value, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let writer = field.clone();
    let add = move |key: &str, is_entered: bool, cx: &mut App| {
        let shape = &writer.item().shape;
        let map = writer.value(cx).unwrap_or_else(|| empty(shape));
        items::check_key(shape, &map, key)?;
        let new = new_item(shape, &map, None, key);
        let map = items::add(&map, new, Some(key));
        let added = ItemChange::Added(Seg::Key(key.to_owned()));
        writer.set_items(map.clone(), &added, cx);
        if is_entered {
            then(&map, cx);
        }
        Ok(())
    };
    let title = &field.item().title;
    if let Some(keys) = &rules.keys {
        let button = Button::new(field.id("add"), Part::Outline, &field.controls)
            .when(!adds_small(field), Button::medium)
            .icon(IconName::Plus)
            .label("Add")
            .name(format!("Add to {title}"));
        let pick = move |key: &str, cx: &mut App| {
            let _ = add(key, true, cx);
        };
        return (!field.read_only(cx)).then(|| menu(button, keys.clone(), pick));
    }
    let label = format!("Add to {title}");
    let add = move |key: &str, is_entered: bool, cx: &mut App| match key.is_empty() {
        true => Ok(()),
        false => add(key, is_entered, cx),
    };
    key_input(field, None, &label, add, window, cx)
}

/// Small in the column of a list's items, but not as the control of a map of values.
fn adds_small(field: &SettingField) -> bool {
    matches!(Kind::of_shape(field.item()), Kind::Items)
}

/// A button, as wide as its text, that asks for one of `names`. An empty one is "Not set".
fn menu(button: Button, names: Vec<String>, pick: impl Fn(&str, &mut App) + 'static) -> AnyElement {
    let label = |name: &String| match name.as_str() {
        "" => "Not set".to_owned(),
        name => words(name),
    };
    let labels = names.iter().map(label).collect();
    button.menu(labels, move |ix, cx| pick(&names[ix], cx))
}

/// The input of a key of the map `field`: the one of `entry`, or a new one. `take` gets it without the spaces around it, and
/// whether it was entered. A read-only form has none for a new key, unless that has pending input, which would be lost with
/// its input.
fn key_input(
    field: &SettingField,
    entry: Option<&SettingField>,
    label: &str,
    take: impl Fn(&str, bool, &mut App) -> Result<(), String> + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let part = if entry.is_some() { "name" } else { "add" };
    // A refused name is the entry's, and a refused new key the map's.
    let owner = entry.unwrap_or(field);
    // By the map: the entry's own place changes with its name, and the input would be another one.
    let state = window.use_keyed_state(field.state_id(part), cx, |window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx));
        let take =
            move |text: &str, is_entered: bool, cx: &mut App| take(text.trim(), is_entered, cx);
        let anchor = entry.and_then(|entry| entry.inside.last().cloned());
        let show = move |_: &App| anchor.as_deref().and_then(key_of).unwrap_or_default();
        let mut input = TextInput::of_entry(owner, input, take, show, window, cx);
        if entry.is_none() {
            input.set_placeholder("Add", window, cx);
        }
        input
    });
    if entry.is_none() && field.read_only(cx) && !state.read(cx).is_pending() {
        return None;
    }
    let refused = owner.refused(cx).map(|problem| {
        // The row around it needn't say it too.
        field.said.borrow_mut().push(problem.path);
        let refused = SharedString::from(sentence(&problem.message));
        let line = div().text_sm().text_color(danger_text(cx));
        line.child(refused.clone()).test_text(refused)
    });
    let is_small = entry.is_none() && adds_small(field);
    let input = Field::new(
        field.id(part),
        label.to_owned(),
        &state.read(cx).input,
        &field.controls,
    );
    let input = input
        .disabled(field.read_only(cx))
        .when(is_small, Field::small);
    let input = div().w_full().max_w_64().child(input);
    let input = v_flex()
        .w_full()
        .gap_1()
        .child(div().w_full().max_w_64().child(input))
        .children(refused);
    Some(input.into_any_element())
}

/// What an item of a list is called at first: "profile" in `profiles`.
fn singular(item: &Item) -> String {
    let name = match item.path.0.last() {
        Some(Seg::Key(key)) => key.as_str(),
        _ => "item",
    };
    let one = name.strip_suffix('s').filter(|one| one.len() > 2);
    one.unwrap_or(name).to_owned()
}

/// A list or map without anything in it.
fn empty(shape: &Shape) -> Value {
    match shape {
        Shape::Map { .. } => Value::Table(Vec::new()),
        _ => Value::List(Vec::new()),
    }
}

fn length(value: &Value) -> usize {
    match value {
        Value::List(items) => items.len(),
        Value::Table(entries) => entries.len(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use beals_config::{ConfigFile, FileType, KeyPath, Presence, Seg, Shape, Value};
    use gpui_kit::component::button::Button;
    use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
    use gpui_kit::{
        App, AppContext, ElementId, Entity, MouseButton, Task, TestAppContext, point, px,
    };

    use crate::settings::testing::{Memory, Page, both, field, map, open_store, open_view, table};
    use crate::settings::{
        Controls, Failure, FileStore, Form, ListOptions, Options, Preset, SettingsView, Status,
        Store, Stored, key_path,
    };

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Rule {
        name: String,
        limit: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    struct Profile {
        #[file(required)]
        id: String,
        name: String,
        #[file(range = 0..=9)]
        level: i64,
        rules: Vec<Rule>,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Settings {
        profiles: Vec<Profile>,
    }

    impl ConfigFile for Settings {}

    fn settings() -> Settings {
        let profile = |id: &str, name: &str| Profile {
            id: id.to_owned(),
            name: name.to_owned(),
            ..Profile::default()
        };
        Settings {
            profiles: vec![profile("a", "First"), profile("b", "Second")],
        }
    }

    /// Wide enough for both, or not.
    const WIDE: (f32, f32) = (1200., 1500.);
    const NARROW: (f32, f32) = (700., 1500.);

    fn open(cx: &mut TestAppContext) -> (Page, Entity<SettingsView>) {
        open_view(&settings(), WIDE, Controls::new(), Preset::Desktop, cx)
    }

    /// What the items have at `key`.
    fn all(page: &Page, key: &str, cx: &mut TestAppContext) -> Vec<String> {
        let Some(Value::List(items)) = page.get("profiles", cx) else {
            panic!("a list");
        };
        let texts = items.iter().map(|item| {
            let at = crate::settings::values::at(item, &[Seg::Key(key.to_owned())]);
            match at {
                Some(Value::Str(text)) => text.clone(),
                other => format!("{other:?}"),
            }
        });
        texts.collect()
    }

    /// Clicks an entry of a menu that is open.
    fn pick(page: &Page, label: &str, cx: &mut TestAppContext) {
        page.settle(cx);
        page.click_label(label, cx);
        page.settle(cx);
    }

    fn click(page: &Page, id: &str, cx: &mut TestAppContext) {
        page.click(id, cx);
        page.settle(cx);
    }

    fn drag(page: &Page, from: &str, to: &str, cx: &mut TestAppContext) {
        let id = |id: &str| ElementId::Name(id.to_owned().into());
        page.update(cx, |window, cx| window.drag_to(id(from), id(to), cx));
        page.settle(cx);
    }

    /// Four, whose first is chosen.
    fn four() -> Settings {
        let profile = |id: &str| Profile {
            id: id.to_owned(),
            name: id.to_uppercase(),
            ..Profile::default()
        };
        Settings {
            profiles: ["a", "b", "c", "d"].map(profile).into(),
        }
    }

    #[gpui_kit::test]
    fn an_item_is_dragged_to_the_place_of_another(cx: &mut TestAppContext) {
        for controls in both() {
            for size in [WIDE, NARROW] {
                let controls = controls.clone();
                let (page, _) = open_view(&four(), size, controls, Preset::Desktop, cx);
                drag(&page, "entry:0:profiles", "entry:2:profiles", cx);
                assert_eq!(all(&page, "id", cx), ["b", "c", "a", "d"]);
                drag(&page, "entry:3:profiles", "entry:1:profiles", cx);
                assert_eq!(all(&page, "id", cx), ["b", "d", "c", "a"]);
                // To another spot on itself.
                page.update(cx, |window, cx| {
                    let at = window.find("entry:1:profiles").bounds().center();
                    window.drag(at, at + point(px(30.), px(3.)), cx);
                });
                page.settle(cx);
                assert_eq!(all(&page, "id", cx), ["b", "d", "c", "a"]);
                assert_eq!(
                    page.has("up:profiles", cx),
                    size == WIDE,
                    "a drag opens none"
                );
                // The one that was chosen still is.
                if size == NARROW {
                    click(&page, "entry:3:profiles", cx);
                }
                assert_eq!(page.text("Name", cx), "A");
                click(&page, "up:profiles", cx);
                assert_eq!(all(&page, "id", cx), ["b", "d", "a", "c"]);
            }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct TwoLists {
        profiles: Vec<Profile>,
        others: Vec<Profile>,
    }

    impl ConfigFile for TwoLists {}

    #[gpui_kit::test]
    fn an_item_stays_in_its_list(cx: &mut TestAppContext) {
        let two = TwoLists {
            profiles: four().profiles,
            others: settings().profiles,
        };
        let (page, _) = open_view(&two, WIDE, Controls::new(), Preset::Desktop, cx);
        drag(&page, "entry:0:others", "entry:2:profiles", cx);
        for (list, was) in [("profiles", &two.profiles), ("others", &two.others)] {
            assert_eq!(page.get(list, cx), Some(was.to_value()));
        }
    }

    #[gpui_kit::test]
    fn nothing_is_dragged_where_nothing_can_be_moved(cx: &mut TestAppContext) {
        let fixed = ListOptions {
            reorder: false,
            ..ListOptions::default()
        };
        let controls = Controls::new().list("profiles", fixed);
        let (page, _) = open_view(&four(), WIDE, controls, Preset::Desktop, cx);
        drag(&page, "entry:0:profiles", "entry:2:profiles", cx);
        assert_eq!(all(&page, "id", cx), ["a", "b", "c", "d"]);

        let store = Memory::new(&four());
        store.is_read_only.set(true);
        let (page, _) = open_store(store, WIDE, Controls::new(), Preset::Desktop, cx);
        drag(&page, "entry:0:profiles", "entry:2:profiles", cx);
        assert_eq!(all(&page, "id", cx), ["a", "b", "c", "d"]);
    }

    #[gpui_kit::test]
    fn a_reload_in_a_drag_does_not_change_what_is_dragged(cx: &mut TestAppContext) {
        let (page, _) = open_view(&four(), WIDE, Controls::new(), Preset::Desktop, cx);
        let at = |id: &'static str, cx: &mut TestAppContext| {
            page.update(cx, |window, _| window.find(id).bounds().center())
        };
        let (from, to) = (at("entry:0:profiles", cx), at("entry:3:profiles", cx));
        page.update(cx, |window, cx| {
            window.pointer_down(from, MouseButton::Left, cx);
            window.pointer_move(from + point(px(0.), px(9.)), Some(MouseButton::Left), cx);
        });
        let mut other = four();
        other.profiles.swap(0, 1);
        page.form.update(cx, |form, cx| {
            form.reload(other.to_value(), cx);
        });
        page.settle(cx);
        assert_eq!(all(&page, "id", cx), ["b", "a", "c", "d"]);
        page.update(cx, |window, cx| {
            window.pointer_move(to, Some(MouseButton::Left), cx);
            window.pointer_up(to, MouseButton::Left, cx);
        });
        page.settle(cx);
        assert_eq!(all(&page, "id", cx), ["b", "c", "d", "a"]);
    }

    #[gpui_kit::test]
    fn an_edit_changes_only_its_line_in_the_file(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let text = "[[profiles]] # one\nid = \"a\"\nname = \"First\"\n\n\
                    [[profiles]] # two\nid = \"b\"\nname = \"Second\" # mine\n";
        std::fs::write(&path, text).unwrap();
        let store = FileStore::<Settings>::open("test", &path).unwrap();
        let (page, _) = open_store(store, WIDE, Controls::new(), Preset::Live, cx);
        click(&page, "entry:1:profiles", cx);
        page.type_into("Name", "Other", cx);
        page.press("enter", cx);
        cx.run_until_parked();
        let new = std::fs::read_to_string(&path).unwrap();
        assert_eq!(new, text.replace("Second", "Other"));
    }

    #[gpui_kit::test]
    fn items_are_added_copied_moved_and_removed(cx: &mut TestAppContext) {
        let (page, _) = open(cx);
        click(&page, "add:profiles", cx);
        assert_eq!(all(&page, "id", cx), ["a", "b", "profile"]);
        // The new one is open.
        page.type_into("Name", "Third", cx);
        assert_eq!(all(&page, "name", cx), ["First", "Second", "Third"]);
        click(&page, "up:profiles", cx);
        assert_eq!(all(&page, "id", cx), ["a", "profile", "b"]);
        click(&page, "duplicate:profiles", cx);
        assert_eq!(all(&page, "id", cx), ["a", "profile", "profile-2", "b"]);
        page.type_into("Name", "Fourth", cx);
        page.press("alt-down", cx);
        page.settle(cx);
        assert_eq!(
            all(&page, "name", cx),
            ["First", "Third", "Second", "Fourth"]
        );
        click(&page, "remove:profiles", cx);
        assert_eq!(all(&page, "id", cx), ["a", "profile", "b"]);
        assert!(page.shows("Removed Fourth", cx));
        click(&page, "undo:profiles", cx);
        assert_eq!(all(&page, "id", cx), ["a", "profile", "b", "profile-2"]);
        assert!(!page.has("undo:profiles", cx));
    }

    #[gpui_kit::test]
    fn the_names_of_items_are_in_line(cx: &mut TestAppContext) {
        for controls in both() {
            let mut settings = settings();
            settings.profiles[0].name = "A name that is longer than its place ".repeat(4);
            let (page, _) = open_view(&settings, WIDE, controls, Preset::Desktop, cx);
            let mut level = key_path("profiles");
            level
                .0
                .extend([Seg::Index(1), Seg::Key("level".to_owned())]);
            page.form
                .update(cx, |form, cx| form.set(&level, Value::Int(99), cx));
            page.update(cx, |window, _| {
                window.find_by_label("Second, needs attention");
                let texts = gpui_kit::base::test_support::texts(window);
                let [first, second] = [0, 1].map(|index| {
                    let id = ElementId::Name(format!("entry:{index}:profiles").into());
                    let name = texts.iter().find(|text| text.path().contains(&id));
                    let name = name.expect("the name of an item").bounds();
                    // A long one is cut off.
                    assert!(name.right() < window.find(id).bounds().right());
                    name.left()
                });
                assert_eq!(first, second);
            });
        }
    }

    #[gpui_kit::test]
    fn a_problem_in_an_item_is_said_once(cx: &mut TestAppContext) {
        let mut settings = settings();
        settings.profiles[0].rules.push(Rule::default());
        let mut level = key_path("profiles");
        level.0.push(Seg::Index(0));
        let mut name = level.clone();
        level.0.push(Seg::Key("level".to_owned()));
        let rule = [Seg::Key("rules".to_owned()), Seg::Index(0)];
        name.0.extend(rule);
        name.0.push(Seg::Key("name".to_owned()));
        let outer = "problem:profiles";
        let open = |size, path: &KeyPath, cx: &mut TestAppContext| {
            let (page, _) = open_view(&settings, size, Controls::new(), Preset::Desktop, cx);
            page.form
                .update(cx, |form, cx| form.set(path, Value::Int(99), cx));
            page.settle(cx);
            page
        };

        let page = open(WIDE, &level, cx);
        assert!(page.has("problem:profiles[0].level", cx) && !page.has(outer, cx));
        click(&page, "entry:1:profiles", cx);
        assert!(page.has(outer, cx));

        // The item isn't open.
        let page = open(NARROW, &level, cx);
        assert!(page.has(outer, cx));
        click(&page, "entry:0:profiles", cx);
        assert!(!page.has(outer, cx));

        // In a list inside the item: its row says it, and its page only once the rule is open.
        let page = open(WIDE, &name, cx);
        assert!(page.has("problem:profiles[0].rules", cx) && !page.has(outer, cx));
        click(&page, "inside:profiles[0].rules", cx);
        assert!(page.has(outer, cx));
        click(&page, "entry:0:profiles[0].rules", cx);
        assert!(page.has("problem:profiles[0].rules[0].name", cx) && !page.has(outer, cx));
    }

    #[gpui_kit::test]
    fn pending_input_stays_with_its_item(cx: &mut TestAppContext) {
        let (page, _) = open_view(&settings(), WIDE, Controls::new(), Preset::Live, cx);
        click(&page, "entry:1:profiles", cx);
        // Not entered yet.
        page.type_into("Name", "Typed", cx);
        let mut without = settings();
        without.profiles.remove(0);
        page.form
            .update(cx, |form, cx| form.reload(without.to_value(), cx));
        page.settle(cx);
        page.press("enter", cx);
        assert_eq!(all(&page, "id", cx), ["b"]);
        assert_eq!(all(&page, "name", cx), ["Typed"]);
    }

    #[gpui_kit::test]
    fn pending_input_does_not_go_to_an_item_that_took_the_place(cx: &mut TestAppContext) {
        let (page, _) = open_view(&settings(), WIDE, Controls::new(), Preset::Live, cx);
        click(&page, "entry:1:profiles", cx);
        page.type_into("Name", "Typed", cx);
        let mut other = settings();
        other.profiles[1].id = "c".to_owned();
        page.form
            .update(cx, |form, cx| form.reload(other.to_value(), cx));
        page.settle(cx);
        page.blur(cx);
        page.settle(cx);
        assert_eq!(all(&page, "id", cx), ["a", "c"]);
        assert_eq!(all(&page, "name", cx), ["First", "Second"]);
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Rules {
        rules: Vec<Rule>,
    }

    /// Its items are known only by their places, and a click on a button is no blur.
    #[gpui_kit::test]
    fn pending_input_is_finished_before_the_items_move(cx: &mut TestAppContext) {
        for controls in both() {
            for (button, names) in [
                ("remove:rules", vec!["b", "c"]),
                ("down:rules", vec!["b", "Typed", "c"]),
                ("a drag", vec!["b", "c", "Typed"]),
                ("duplicate:rules", vec!["Typed", "Typed", "b", "c"]),
            ] {
                let rule = |name: &str| Rule {
                    name: name.to_owned(),
                    limit: 0,
                };
                let rules = Rules {
                    rules: vec![rule("a"), rule("b"), rule("c")],
                };
                let (page, _) = open_view(&rules, WIDE, controls.clone(), Preset::Live, cx);
                let shown = |page: &Page, cx: &mut TestAppContext| -> Vec<String> {
                    let Some(Value::List(items)) = page.get("rules", cx) else {
                        panic!("a list");
                    };
                    let name = [Seg::Key("name".to_owned())];
                    let names = items
                        .iter()
                        .map(|item| crate::settings::values::at(item, &name));
                    names
                        .map(|name| match name {
                            Some(Value::Str(name)) => name.clone(),
                            other => format!("{other:?}"),
                        })
                        .collect()
                };
                page.type_into("Name", "Typed", cx);
                match button {
                    "a drag" => drag(&page, "entry:0:rules", "entry:2:rules", cx),
                    button => click(&page, button, cx),
                }
                page.blur(cx);
                page.settle(cx);
                assert_eq!(shown(&page, cx), names, "{button}");
                if button == "remove:rules" {
                    page.type_into("Name", "Later", cx);
                    click(&page, "undo:rules", cx);
                    page.settle(cx);
                    assert_eq!(shown(&page, cx), ["Typed", "Later", "c"]);
                }
            }
        }
    }

    #[gpui_kit::test]
    fn an_id_can_be_typed_letter_by_letter(cx: &mut TestAppContext) {
        let (page, _) = open(cx);
        click(&page, "entry:1:profiles", cx);
        page.click_label("Id", cx);
        // The last letter makes it another one's for a moment.
        for keys in ["ctrl-a", "a", "x", "y"] {
            page.press(keys, cx);
        }
        page.settle(cx);
        assert_eq!(all(&page, "id", cx), ["a", "axy"]);
        assert_eq!(all(&page, "name", cx), ["First", "Second"]);
    }

    #[gpui_kit::test]
    fn a_reload_keeps_the_chosen_item(cx: &mut TestAppContext) {
        let (page, _) = open(cx);
        click(&page, "entry:1:profiles", cx);
        let mut more = settings();
        let new = Profile {
            id: "new".to_owned(),
            ..Profile::default()
        };
        more.profiles.insert(0, new);
        page.form
            .update(cx, |form, cx| form.reload(more.to_value(), cx));
        page.settle(cx);
        page.type_into("Name", "Still", cx);
        assert_eq!(all(&page, "name", cx), ["", "First", "Still"]);
    }

    /// The settings with the first profile after the second one.
    fn swapped() -> Value {
        let mut settings = settings();
        settings.profiles.swap(0, 1);
        settings.to_value()
    }

    fn in_profile(index: usize, key: &str) -> KeyPath {
        let mut path = key_path("profiles");
        path.0.extend([Seg::Index(index), Seg::Key(key.to_owned())]);
        path
    }

    #[gpui_kit::test]
    fn a_reload_that_moves_an_item_leaves_the_user_typing(cx: &mut TestAppContext) {
        for controls in both() {
            for preset in [Preset::Desktop, Preset::Live] {
                let (page, _) = open_view(&settings(), WIDE, controls.clone(), preset, cx);
                page.type_into("Name", "wi", cx);
                page.form.update(cx, |form, cx| form.reload(swapped(), cx));
                page.settle(cx);
                page.draw(cx);
                assert_eq!(page.saves(), 0, "it isn't done yet");
                assert_eq!(page.text("Name", cx), "wi");
                page.update(cx, |window, cx| window.input("p", cx));
                page.press("enter", cx);
                assert_eq!(all(&page, "name", cx), ["Second", "wip"], "{preset:?}");
            }
        }
    }

    /// Before the page is drawn again.
    #[gpui_kit::test]
    fn a_reset_after_a_reload_reaches_the_item_that_moved(cx: &mut TestAppContext) {
        for controls in both() {
            for (reset, left) in [(1, ""), (0, "wip")] {
                let (page, _) = open_view(&settings(), WIDE, controls.clone(), Preset::Live, cx);
                page.type_into("Name", "wip", cx);
                page.form.update(cx, |form, cx| {
                    form.reload(swapped(), cx);
                    form.reset(&in_profile(reset, "name"), cx);
                });
                page.settle(cx);
                assert_eq!(page.text("Name", cx), left);
            }
        }
    }

    #[gpui_kit::test]
    fn a_refused_text_stays_with_its_item(cx: &mut TestAppContext) {
        for controls in both() {
            let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
            page.type_into("Level", "abc", cx);
            page.blur(cx);
            page.form.update(cx, |form, cx| form.reload(swapped(), cx));
            page.settle(cx);
            let refused = |cx: &mut TestAppContext| {
                page.form.read_with(cx, |form, _| {
                    let paths = form.problems().iter().map(|problem| problem.path.clone());
                    paths.collect::<Vec<_>>()
                })
            };
            assert_eq!(refused(cx), [in_profile(1, "level")]);
            assert!(page.shows("Not a whole number", cx));
            // And goes with it.
            let mut left = settings();
            left.profiles.remove(0);
            page.form
                .update(cx, |form, cx| form.reload(left.to_value(), cx));
            page.settle(cx);
            assert_eq!(refused(cx), []);
            assert!(!page.shows("Not a whole number", cx));
        }
    }

    /// Where the refused texts are.
    fn refused(page: &Page, cx: &mut TestAppContext) -> Vec<String> {
        page.form.read_with(cx, |form, _| {
            let mut problems = form.problems().iter();
            let refused = problems.by_ref().filter(|problem| problem.text.is_some());
            refused.map(|problem| problem.path.to_string()).collect()
        })
    }

    #[gpui_kit::test]
    fn a_refused_text_stays_with_its_item_when_others_come_move_and_go(cx: &mut TestAppContext) {
        for controls in both() {
            let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
            page.type_into("Level", "abc", cx);
            page.blur(cx);
            assert_eq!(refused(&page, cx), ["profiles[0].level"]);
            click(&page, "down:profiles", cx);
            assert_eq!(refused(&page, cx), ["profiles[1].level"]);
            assert!(page.shows("Not a whole number", cx));
            click(&page, "entry:0:profiles", cx);
            click(&page, "duplicate:profiles", cx);
            assert_eq!(refused(&page, cx), ["profiles[2].level"]);
            // The copy is open.
            click(&page, "remove:profiles", cx);
            assert_eq!(refused(&page, cx), ["profiles[1].level"]);
            click(&page, "undo:profiles", cx);
            assert_eq!(refused(&page, cx), ["profiles[2].level"]);
            click(&page, "add:profiles", cx);
            assert_eq!(refused(&page, cx), ["profiles[2].level"]);
            drag(&page, "entry:0:profiles", "entry:3:profiles", cx);
            assert_eq!(refused(&page, cx), ["profiles[1].level"]);
            drag(&page, "entry:1:profiles", "entry:2:profiles", cx);
            assert_eq!(refused(&page, cx), ["profiles[2].level"]);
            // Only its own item takes it along.
            click(&page, "entry:2:profiles", cx);
            click(&page, "remove:profiles", cx);
            assert_eq!(refused(&page, cx), [""; 0]);
        }
    }

    /// The path that its control was first drawn with is another item's by then.
    #[gpui_kit::test]
    fn pending_input_in_an_item_that_moved_is_counted_with_its_setting(cx: &mut TestAppContext) {
        let controls = Controls::new().at("profiles.*.level", |field, window, cx| {
            let pending = field.pending("own", |_| {}, |_| {}, window, cx);
            Button::new("own").on_click(move |_, _, cx| pending.set(true, cx))
        });
        let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
        click(&page, "entry:1:profiles", cx);
        page.form.update(cx, |form, cx| {
            form.set(&in_profile(1, "level"), Value::Int(3), cx);
        });
        page.click("own", cx);
        let count =
            |cx: &mut TestAppContext| page.form.read_with(cx, |form, _| form.count_unsaved());
        assert_eq!(count(cx), 1);
        let mut more = settings();
        more.profiles.insert(0, Profile::default());
        page.form
            .update(cx, |form, cx| form.reload(more.to_value(), cx));
        page.settle(cx);
        assert_eq!(count(cx), 1);
    }

    #[gpui_kit::test]
    fn a_discard_shows_an_item_with_its_old_id(cx: &mut TestAppContext) {
        for controls in both() {
            let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
            page.type_into("Id", "other", cx);
            page.press("enter", cx);
            page.type_into("Name", "New", cx);
            page.blur(cx);
            page.form.update(cx, |form, cx| form.discard(cx));
            page.settle(cx);
            assert_eq!(page.text("Id", cx), "a");
            assert_eq!(page.text("Name", cx), "First");
        }
    }

    #[gpui_kit::test]
    fn a_narrow_page_shows_one_at_a_time(cx: &mut TestAppContext) {
        let (page, _) = open_view(&settings(), NARROW, Controls::new(), Preset::Desktop, cx);
        assert!(page.has("entry:0:profiles", cx) && !page.has("remove:profiles", cx));
        click(&page, "entry:0:profiles", cx);
        assert!(!page.has("entry:0:profiles", cx) && page.has("remove:profiles", cx));
        click(&page, "back:profiles", cx);
        assert!(page.has("entry:0:profiles", cx));
    }

    #[gpui_kit::test]
    fn a_list_inside_an_item_takes_the_items_place(cx: &mut TestAppContext) {
        let (page, _) = open(cx);
        click(&page, "entry:1:profiles", cx);
        click(&page, "inside:profiles[1].rules", cx);
        assert!(!page.has("remove:profiles", cx));
        click(&page, "add:profiles[1].rules", cx);
        page.type_into("Limit", "7", cx);
        let limit = |cx: &mut TestAppContext| {
            let mut path = key_path("profiles");
            let inside = [Seg::Index(1), Seg::Key("rules".into()), Seg::Index(0)];
            path.0.extend(inside);
            path.0.push(Seg::Key("limit".into()));
            page.form.read_with(cx, |form, _| form.get(&path))
        };
        assert_eq!(limit(cx), Some(Value::Int(7)));
        click(&page, "back:profiles[1].rules", cx);
        assert!(page.has("entry:0:profiles[1].rules", cx));
        click(&page, "back:profiles", cx);
        assert!(page.has("remove:profiles", cx));
    }

    #[gpui_kit::test]
    fn an_apps_control_is_used_in_every_item(cx: &mut TestAppContext) {
        let controls = Controls::new().at("profiles.*.name", |field, _, _| {
            let field = field.clone();
            Button::new(field.id("mine"))
                .on_click(move |_, _, cx| field.set(Value::Str("Mine".into()), cx))
        });
        let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
        click(&page, "entry:1:profiles", cx);
        click(&page, "mine:profiles[1].name", cx);
        assert_eq!(all(&page, "name", cx), ["First", "Mine"]);
    }

    #[gpui_kit::test]
    fn an_app_can_forbid_changes_and_name_the_items(cx: &mut TestAppContext) {
        let options = ListOptions {
            add: false,
            remove: false,
            reorder: false,
            title: Some(std::rc::Rc::new(|_| "An item".to_owned())),
        };
        let controls = Controls::new().list("profiles", options);
        let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
        for part in ["add", "duplicate", "remove", "up", "down"] {
            assert!(!page.has(&format!("{part}:profiles"), cx), "{part}");
        }
        assert!(page.shows("An item", cx));
    }

    #[gpui_kit::test]
    fn an_advanced_setting_in_an_item_can_be_reached(cx: &mut TestAppContext) {
        for controls in both() {
            let controls = controls.hint("profiles.*.level", |hints| hints.advanced = true);
            let (page, view) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
            let level = "setting:profiles[0].level";
            assert!(page.has("settings:advanced", cx) && !page.has(level, cx));
            let mut path = key_path("profiles");
            path.0.extend([Seg::Index(0), Seg::Key("level".to_owned())]);
            page.update(cx, |window, cx| {
                view.update(cx, |view, cx| view.show(&path, window, cx));
            });
            page.settle(cx);
            assert!(page.has(level, cx));
        }
        // Without one, there is nothing to switch.
        let (page, _) = open(cx);
        assert!(!page.has("settings:advanced", cx));
    }

    #[gpui_kit::test]
    fn a_path_to_an_item_that_is_gone_holds_nothing_up(cx: &mut TestAppContext) {
        let (page, view) = open(cx);
        let mut path = key_path("profiles");
        path.0
            .extend([Seg::Index(0), Seg::Key("rules".into()), Seg::Index(5)]);
        page.update(cx, |window, cx| {
            view.update(cx, |view, cx| view.show(&path, window, cx));
        });
        page.settle(cx);
        click(&page, "entry:1:profiles", cx);
        assert!(page.has("setting:profiles[1].name", cx));
    }

    #[gpui_kit::test]
    fn a_search_finds_an_item_by_the_apps_title(cx: &mut TestAppContext) {
        let options = ListOptions {
            title: Some(std::rc::Rc::new(|_| "Lamp".to_owned())),
            ..ListOptions::default()
        };
        let controls = Controls::new().list("profiles", options);
        let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
        page.type_into("Search settings", "lamp", cx);
        page.settle(cx);
        assert!(page.has("setting:profiles", cx));
    }

    #[gpui_kit::test]
    fn a_path_and_a_search_open_the_item(cx: &mut TestAppContext) {
        let (page, view) = open(cx);
        let mut path = key_path("profiles");
        path.0.extend([Seg::Index(1), Seg::Key("name".into())]);
        page.update(cx, |window, cx| {
            view.update(cx, |view, cx| view.show(&path, window, cx));
        });
        page.settle(cx);
        assert!(page.has("setting:profiles[1].name", cx));

        // By a setting inside, and by an item's name.
        page.type_into("Search settings", "level", cx);
        page.settle(cx);
        assert!(page.has("setting:profiles", cx));
        page.type_into("Search settings", "first", cx);
        page.press("enter", cx);
        page.settle(cx);
        assert!(page.has("setting:profiles[0].name", cx));
    }

    /// A store with one map, whose shape the derive can't make.
    fn root(shape: Shape, value: Value) -> Memory {
        let shape = table(vec![field("all", shape, Presence::Required)]);
        Memory::of(Value::Table(vec![("all".to_owned(), value)]), shape)
    }

    fn open_root(store: Memory, cx: &mut TestAppContext) -> Page {
        let options: Options = Preset::Desktop.into();
        open_store(store, WIDE, Controls::new(), options, cx).0
    }

    fn keys(page: &Page, cx: &mut TestAppContext) -> Vec<String> {
        match page.get("all", cx) {
            Some(Value::Table(entries)) => entries.into_iter().map(|(key, _)| key).collect(),
            other => panic!("{other:?}"),
        }
    }

    #[gpui_kit::test]
    fn a_maps_keys_are_asked_for_and_can_change(cx: &mut TestAppContext) {
        let rule = Rule::default().to_value();
        let value = Value::Table(vec![("one".into(), rule.clone()), ("two".into(), rule)]);
        let page = open_root(root(map(Rule::shape()), value), cx);
        click(&page, "entry:1:all", cx);
        page.click("name:all", cx);
        page.press("ctrl-a", cx);
        page.update(cx, |window, cx| window.input("one", cx));
        page.press("enter", cx);
        assert!(page.shows("There is one with this name already", cx));
        assert_eq!(keys(&page, cx), ["one", "two"]);
        page.press("ctrl-a", cx);
        page.update(cx, |window, cx| window.input("three", cx));
        page.press("enter", cx);
        page.settle(cx);
        assert_eq!(keys(&page, cx), ["one", "three"]);
        page.type_into("Limit", "4", cx);
        let limit = page.get("all.three.limit", cx);
        assert_eq!(limit, Some(Value::Int(4)));

        page.type_into("Add to All", "No good", cx);
        page.press("enter", cx);
        assert_eq!(keys(&page, cx), ["one", "three"]);
        page.type_into("Add to All", "four", cx);
        page.press("enter", cx);
        assert_eq!(keys(&page, cx), ["one", "three", "four"]);

        // The new one is open. Its name is typed, not entered, when another one is opened.
        page.click("name:all", cx);
        page.press("ctrl-a", cx);
        page.update(cx, |window, cx| window.input("five", cx));
        click(&page, "entry:0:all", cx);
        assert_eq!(keys(&page, cx), ["one", "three", "five"]);
    }

    #[gpui_kit::test]
    fn a_key_that_was_not_entered_does_not_take_over(cx: &mut TestAppContext) {
        let rule = Rule::default().to_value();
        let value = Value::Table(vec![("one".into(), rule.clone()), ("two".into(), rule)]);
        let store = root(map(Rule::shape()), value);
        let (page, _) = open_store(store, NARROW, Controls::new(), Preset::Desktop, cx);
        page.type_into("Add to All", "three", cx);
        click(&page, "entry:0:all", cx);
        page.type_into("Limit", "4", cx);
        assert_eq!(keys(&page, cx), ["one", "two", "three"]);
        assert_eq!(page.get("all.one.limit", cx), Some(Value::Int(4)));
    }

    /// A map with a table for each key, a map with a value for each, a number and a list of numbers.
    fn refusing() -> Memory {
        let shape = table(vec![
            field("all", map(Rule::shape()), Presence::Required),
            field("flags", map(Shape::Bool), Presence::Required),
            field("limit", i64::shape(), Presence::Required),
            field("numbers", Vec::<i64>::shape(), Presence::Required),
        ]);
        let rule = Rule::default().to_value();
        let entries = vec![("one".into(), rule.clone()), ("two".into(), rule)];
        let value = Value::Table(vec![
            ("all".into(), Value::Table(entries)),
            ("flags".into(), Value::Table(Vec::new())),
            ("limit".into(), Value::Int(0)),
            ("numbers".into(), Value::List(Vec::new())),
        ]);
        Memory::of(value, shape)
    }

    /// How a text that is refused is left before the save.
    #[derive(Clone, Copy, Debug)]
    enum Left {
        Typed,
        Entered,
        Blurred,
    }

    /// The case, what `save_and_wait` answered, and whether the form was dirty before and after it.
    type Said = (String, Option<Result<(), String>>, bool, bool);

    /// For each way to leave a refused `text` in the input with this id, or in the row with it.
    fn waits_with(id: &'static str, text: &str, cx: &mut TestAppContext) -> Vec<Said> {
        let mut said = Vec::new();
        for preset in [Preset::Desktop, Preset::Live] {
            for left in [Left::Typed, Left::Entered, Left::Blurred] {
                let (page, _) = open_store(refusing(), WIDE, Controls::new(), preset, cx);
                click(&page, "entry:1:all", cx);
                if id.starts_with("setting:") {
                    page.type_into_at(id, text, cx);
                } else {
                    page.click(id, cx);
                    page.press("ctrl-a", cx);
                    page.update(cx, |window, cx| window.input(text, cx));
                }
                match left {
                    Left::Typed => {}
                    Left::Entered => page.press("enter", cx),
                    Left::Blurred => page.blur(cx),
                }
                let dirty = |cx: &mut TestAppContext| page.form.read_with(cx, |f, _| f.is_dirty());
                let before = dirty(cx);
                let answer = page.save_and_wait(cx);
                said.push((format!("{preset:?} {left:?}"), answer, before, dirty(cx)));
            }
        }
        said
    }

    /// `waits_with`, if every save says that the refused text isn't saved.
    #[track_caller]
    fn assert_all_say_so(said: &[Said]) {
        let wrong: Vec<_> = said
            .iter()
            .filter(|(_, answer, _, after)| {
                *answer != Some(Err("1 setting needs fixing".to_owned())) || !after
            })
            .collect();
        assert!(
            wrong.is_empty(),
            "(case, answer, dirty before, dirty after): {wrong:#?}"
        );
    }

    #[gpui_kit::test]
    fn a_save_that_is_waited_for_says_that_a_number_was_refused(cx: &mut TestAppContext) {
        assert_all_say_so(&waits_with("setting:limit", "abc", cx));
    }

    #[gpui_kit::test]
    fn a_save_that_is_waited_for_says_that_a_list_entry_was_refused(cx: &mut TestAppContext) {
        assert_all_say_so(&waits_with("control:numbers", "abc", cx));
    }

    #[gpui_kit::test]
    fn a_save_that_is_waited_for_says_that_a_new_items_key_was_refused(cx: &mut TestAppContext) {
        assert_all_say_so(&waits_with("add:all", "one", cx));
    }

    #[gpui_kit::test]
    fn a_save_that_is_waited_for_says_that_a_new_values_key_was_refused(cx: &mut TestAppContext) {
        assert_all_say_so(&waits_with("add:flags", "No good", cx));
    }

    #[gpui_kit::test]
    fn a_save_that_is_waited_for_says_that_a_changed_key_was_refused(cx: &mut TestAppContext) {
        assert_all_say_so(&waits_with("name:all", "one", cx));
    }

    /// Ctrl+S and the save button, with another change to save.
    #[gpui_kit::test]
    fn the_pages_save_says_that_a_key_was_refused(cx: &mut TestAppContext) {
        let mut wrong = Vec::new();
        for (id, text) in [
            ("control:numbers", "abc"),
            ("add:all", "one"),
            ("name:all", "one"),
        ] {
            let (page, view) = open_store(refusing(), WIDE, Controls::new(), Preset::Desktop, cx);
            click(&page, "entry:1:all", cx);
            let limit = key_path("limit");
            page.form
                .update(cx, |form, cx| form.set(&limit, Value::Int(4), cx));
            page.click(id, cx);
            page.press("ctrl-a", cx);
            page.update(cx, |window, cx| window.input(text, cx));
            page.update(cx, |window, cx| {
                view.update(cx, |view, cx| view.save(window, cx));
            });
            page.settle(cx);
            let (status, dirty) = page
                .form
                .read_with(cx, |form, _| (form.status().clone(), form.is_dirty()));
            if status != Status::Failed("1 setting needs fixing".into()) || !dirty {
                wrong.push((id, status, dirty));
            }
        }
        assert!(wrong.is_empty(), "(input, status, dirty): {wrong:#?}");
    }

    /// The refused entry of a list comes back with its reason when the page does.
    #[gpui_kit::test]
    fn a_refused_key_is_still_there_when_its_page_comes_back(cx: &mut TestAppContext) {
        let form = cx.new(|_| Form::new(refusing()));
        let page = Page::with_form(form, Controls::new(), cx);
        let mut texts = Vec::new();
        for (label, text) in [("Add to Numbers", "abc"), ("Add to Flags", "No good")] {
            page.type_into(label, text, cx);
            page.press("enter", cx);
            page.show(false, cx);
            page.show(true, cx);
            texts.push(page.text(label, cx));
        }
        assert_eq!(texts, ["abc", "No good"]);
    }

    #[gpui_kit::test]
    fn a_refused_key_says_why_once(cx: &mut TestAppContext) {
        let reason = "There is one with this name already";
        let (page, _) = open_store(refusing(), WIDE, Controls::new(), Preset::Desktop, cx);
        click(&page, "entry:1:all", cx);
        for id in ["add:all", "name:all"] {
            page.click(id, cx);
            page.press("ctrl-a", cx);
            page.update(cx, |window, cx| window.input("one", cx));
            page.press("enter", cx);
            page.settle(cx);
            assert_eq!(page.texts(reason, cx).len(), 1, "{id}");
            assert!(!page.has("problem:all", cx), "{id}");
            page.form.update(cx, |form, cx| form.discard(cx));
            page.settle(cx);
            assert!(!page.shows(reason, cx), "{id}");
        }
    }

    /// It is the map's, and not that of the entry that came or went.
    #[gpui_kit::test]
    fn a_refused_key_stays_when_another_entry_is_added_or_removed(cx: &mut TestAppContext) {
        let (page, _) = open_store(refusing(), WIDE, Controls::new(), Preset::Desktop, cx);
        page.type_into("Add to All", "one", cx);
        page.press("enter", cx);
        // The copy is open, and then removed.
        for button in ["duplicate:all", "remove:all"] {
            click(&page, button, cx);
            assert_eq!(page.text("Add to All", cx), "one", "{button}");
            let held_up = Some(Err("1 setting needs fixing".to_owned()));
            assert_eq!(page.save_and_wait(cx), held_up, "{button}");
        }
    }

    /// As when an app clears it and sets it again, or after two reloads while the window is hidden.
    #[gpui_kit::test]
    fn an_entry_that_went_and_came_back_before_the_next_frame_is_drawn_anew(
        cx: &mut TestAppContext,
    ) {
        let shape = table(vec![field(
            "names",
            map(String::shape()),
            Presence::Required,
        )]);
        let text = |text: &str| Value::Str(text.to_owned());
        let names = |b: &str| {
            let entries = vec![("a".into(), text("one")), ("b".into(), text(b))];
            Value::Table(vec![("names".into(), Value::Table(entries))])
        };
        let store = Memory::of(names("two"), shape);
        let (page, _) = open_store(store, WIDE, Controls::new(), Preset::Desktop, cx);
        // A reload by itself leaves what is being typed, and the focus.
        page.type_into("a", "five", cx);
        page.form
            .update(cx, |form, cx| form.reload(names("three"), cx));
        page.settle(cx);
        assert_eq!(page.text("a", cx), "five");
        page.press("enter", cx);
        assert_eq!(page.get("names.a", cx), Some(text("five")));
        let a = key_path("names.a");
        page.form.update(cx, |form, cx| {
            form.clear(&a, cx);
            form.set(&a, text("seven"), cx);
        });
        page.settle(cx);
        assert_eq!(page.text("a", cx), "seven");
        page.type_into("a", "eight", cx);
        page.press("enter", cx);
        assert_eq!(page.get("names.a", cx), Some(text("eight")));
    }

    /// Nothing is pending then, but its reason may be gone.
    #[gpui_kit::test]
    fn enter_tries_a_refused_key_again(cx: &mut TestAppContext) {
        let (page, _) = open_store(refusing(), WIDE, Controls::new(), Preset::Desktop, cx);
        page.type_into("Add to All", "one", cx);
        page.press("enter", cx);
        // The entry that has this name.
        click(&page, "remove:all", cx);
        assert_eq!(page.get("all.one", cx), None);
        assert_eq!(page.text("Add to All", cx), "one");
        page.click_label("Add to All", cx);
        page.press("enter", cx);
        page.settle(cx);
        assert!(page.get("all.one", cx).is_some());
        assert_eq!(refused(&page, cx), [""; 0]);
        assert_eq!(page.save_and_wait(cx), Some(Ok(())));
    }

    #[gpui_kit::test]
    fn a_refused_text_stays_with_an_entry_that_gets_another_name(cx: &mut TestAppContext) {
        let rule = Rule::default().to_value();
        let value = Value::Table(vec![("one".into(), rule.clone()), ("two".into(), rule)]);
        let page = open_root(root(map(Rule::shape()), value), cx);
        click(&page, "entry:1:all", cx);
        page.type_into("Limit", "abc", cx);
        page.click("name:all", cx);
        page.press("ctrl-a", cx);
        page.update(cx, |window, cx| window.input("three", cx));
        page.press("enter", cx);
        page.settle(cx);
        assert_eq!(keys(&page, cx), ["one", "three"]);
        assert_eq!(refused(&page, cx), ["all.three.limit"]);
        assert!(page.shows("Not a whole number", cx));
    }

    #[gpui_kit::test]
    fn a_map_of_values_has_a_row_for_each(cx: &mut TestAppContext) {
        let value = Value::Table(vec![("one".into(), Value::Bool(false))]);
        let page = open_root(root(map(Shape::Bool), value), cx);
        page.click("control:all.one", cx);
        assert_eq!(page.get("all.one", cx), Some(Value::Bool(true)));
        page.type_into("Add to All", "two", cx);
        page.press("enter", cx);
        assert_eq!(keys(&page, cx), ["one", "two"]);
        click(&page, "remove:all.one", cx);
        assert_eq!(keys(&page, cx), ["two"]);
    }

    #[gpui_kit::test]
    fn a_shipped_item_is_reset_and_not_removed(cx: &mut TestAppContext) {
        fn curve(id: &str, gain: i64) -> Value {
            Value::Table(vec![
                ("id".into(), Value::Str(id.into())),
                ("gain".into(), Value::Int(gain)),
            ])
        }
        let item = table(vec![
            field("id", String::shape(), Presence::Required),
            field("gain", Shape::Int(0..=9), Presence::Required),
        ]);
        let shape = Shape::List {
            item: Box::new(item),
            id_key: Some("id"),
            kind_key: None,
            fixed: false,
            shipped: Some(|| vec![curve("soft", 2)]),
            variants: None,
        };
        let value = Value::List(vec![curve("soft", 5), curve("mine", 1)]);
        let page = open_root(root(shape, value), cx);
        click(&page, "remove:all", cx);
        let after = Value::List(vec![curve("soft", 2), curve("mine", 1)]);
        assert_eq!(page.get("all", cx), Some(after));
        assert!(!page.has("remove:all", cx) && !page.has("undo:all", cx));
    }

    // ---- Kinds ----

    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(tag = "type")]
    enum Action {
        Volume {
            step: i64,
            device: String,
            amount: i64,
        },
        OpenApp {
            device: String,
            amount: String,
        },
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Actions {
        all: Vec<Action>,
        #[file(fixed)]
        pair: Vec<Rule>,
        one: Option<Action>,
    }

    fn device(page: &Page, path: &KeyPath, cx: &mut TestAppContext) -> Option<Value> {
        page.form.read_with(cx, |form, _| form.get(path))
    }

    #[gpui_kit::test]
    fn an_item_has_a_kind_that_can_change(cx: &mut TestAppContext) {
        let (page, _) = open_view(
            &Actions::default(),
            WIDE,
            Controls::new(),
            Preset::Desktop,
            cx,
        );
        page.click("add:all", cx);
        pick(&page, "Volume", cx);
        page.type_into("Device", "speaker", cx);
        assert!(page.has("setting:all[0].step", cx));
        page.click("kind:all", cx);
        pick(&page, "Open app", cx);
        assert!(!page.has("setting:all[0].step", cx));
        // The other kind has a text there, not a number.
        page.type_into("Amount", "much", cx);
        let mut amount = key_path("all");
        amount.0.extend([Seg::Index(0), Seg::Key("amount".into())]);
        assert_eq!(device(&page, &amount, cx), Some(Value::Str("much".into())));
        let mut path = key_path("all");
        path.0.extend([Seg::Index(0), Seg::Key("device".into())]);
        assert_eq!(device(&page, &path, cx), Some(Value::Str("speaker".into())));
    }

    #[gpui_kit::test]
    fn one_table_has_a_kind_or_none(cx: &mut TestAppContext) {
        let (page, _) = open_view(
            &Actions::default(),
            WIDE,
            Controls::new(),
            Preset::Desktop,
            cx,
        );
        assert_eq!(page.get("one", cx), None);
        page.click("control:one", cx);
        pick(&page, "Volume", cx);
        page.type_into("Device", "speaker", cx);
        let device = page.get("one.device", cx);
        assert_eq!(device, Some(Value::Str("speaker".into())));
        page.click("control:one", cx);
        pick(&page, "Not set", cx);
        assert_eq!(page.get("one", cx), None);
    }

    /// How the user picks an entry of a menu: the button's id, the entry and the keys that go to it. Whether the first
    /// one is chosen when the menu opens isn't the same everywhere, so they go up from it, around to the last one.
    #[derive(Clone, Copy, Debug)]
    enum By {
        Mouse,
        /// Shift+Tab goes back to the button first.
        Keys,
    }

    impl By {
        fn pick(
            self,
            page: &Page,
            (id, label, keys): (&str, &str, &[&str]),
            cx: &mut TestAppContext,
        ) {
            match self {
                By::Mouse => page.click(id, cx),
                By::Keys => {
                    let is_there = |cx: &mut TestAppContext| {
                        page.update(cx, |window, _| {
                            let button = window.find(ElementId::Name(id.to_owned().into()));
                            button.focused() == Some(true)
                        })
                    };
                    for _ in 0..9 {
                        if !is_there(cx) {
                            page.press("shift-tab", cx);
                        }
                    }
                    assert!(is_there(cx));
                    page.press("enter", cx);
                }
            }
            match self {
                By::Mouse => pick(page, label, cx),
                By::Keys => {
                    page.settle(cx);
                    for key in keys {
                        page.press(key, cx);
                    }
                    page.press("enter", cx);
                    page.settle(cx);
                }
            }
            // An input that is gone by now writes when it is dropped.
            page.draw(cx);
        }
    }

    /// Opening the menu leaves the input, so it writes before the kind changes.
    #[gpui_kit::test]
    fn pending_input_does_not_go_into_another_kind(cx: &mut TestAppContext) {
        let volume = || Action::Volume {
            step: 1,
            device: "speaker".to_owned(),
            amount: 2,
        };
        let app = Action::OpenApp {
            device: "speaker".to_owned(),
            amount: String::new(),
        };
        let value = Actions {
            all: vec![volume()],
            one: Some(volume()),
            ..Actions::default()
        };
        for controls in both() {
            for by in [By::Mouse, By::Keys] {
                // A step that is none is refused, and that goes with its field too.
                for typed in ["99", "x"] {
                    let open = |cx: &mut TestAppContext| {
                        open_view(&value, WIDE, controls.clone(), Preset::Live, cx).0
                    };
                    let case = format!("{by:?} {typed}");
                    let page = open(cx);
                    page.type_into_at("setting:all[0].step", typed, cx);
                    by.pick(&page, ("kind:all", "Open app", &["up"]), cx);
                    let wanted = Some(Value::List(vec![app.to_value()]));
                    assert_eq!(page.get("all", cx), wanted, "{case}");
                    let problems = page.form.read_with(cx, |form, _| form.problems().to_vec());
                    assert_eq!(problems, [], "{case}");

                    let page = open(cx);
                    page.type_into_at("setting:one.step", typed, cx);
                    by.pick(&page, ("control:one", "Open app", &["up"]), cx);
                    assert_eq!(page.get("one", cx), Some(app.to_value()), "{case}");

                    let page = open(cx);
                    page.type_into_at("setting:one.step", typed, cx);
                    by.pick(&page, ("control:one", "Not set", &["up", "down"]), cx);
                    assert_eq!(page.get("one", cx), None, "{case}");
                    let problems = page.form.read_with(cx, |form, _| form.problems().to_vec());
                    assert_eq!(problems, [], "{case}");
                }
            }
        }
    }

    /// The file or an app's own button does it, so the input still has the focus and its text.
    #[gpui_kit::test]
    fn pending_input_does_not_go_into_a_kind_that_the_app_set(cx: &mut TestAppContext) {
        let volume = Action::Volume {
            step: 1,
            device: "speaker".to_owned(),
            amount: 2,
        };
        let app = Action::OpenApp {
            device: "speaker".to_owned(),
            amount: "much".to_owned(),
        };
        let value = Actions {
            all: vec![volume.clone()],
            one: Some(volume),
            ..Actions::default()
        };
        for controls in both() {
            for (row, path) in [("all[0]", "all"), ("one", "one")] {
                // The other kind has an `amount` too, which is a text.
                for setting in ["step", "amount"] {
                    for to in [Some(app.to_value()), None] {
                        for reloads in [false, true] {
                            let case = format!("{row} {setting} {to:?} {reloads}");
                            let (page, _) =
                                open_view(&value, WIDE, controls.clone(), Preset::Live, cx);
                            page.type_into_at(&format!("setting:{row}.{setting}"), "99", cx);
                            let to = match path {
                                "all" => Some(Value::List(to.clone().into_iter().collect())),
                                _ => to.clone(),
                            };
                            page.form.update(cx, |form, cx| {
                                let path = key_path(path);
                                if reloads {
                                    let mut all = value.to_value();
                                    let Value::Table(fields) = &mut all else {
                                        unreachable!()
                                    };
                                    fields.retain(|(key, _)| *key != path.to_string());
                                    fields.extend(to.clone().map(|to| (path.to_string(), to)));
                                    form.reload(all, cx);
                                } else {
                                    match to.clone() {
                                        Some(to) => form.set(&path, to, cx),
                                        None => form.clear(&path, cx),
                                    }
                                }
                            });
                            cx.run_until_parked();
                            page.draw(cx);
                            page.blur(cx);
                            page.draw(cx);
                            assert_eq!(page.get(path, cx), to, "{case}");
                            let problems =
                                page.form.read_with(cx, |form, _| form.problems().to_vec());
                            assert_eq!(problems, [], "{case}");
                        }
                    }
                }
            }
        }
    }

    #[gpui_kit::test]
    fn pending_input_stays_when_an_item_is_added(cx: &mut TestAppContext) {
        for controls in both() {
            let (page, _) = open_view(&settings(), WIDE, controls, Preset::Live, cx);
            page.type_into("Name", "Typed", cx);
            click(&page, "add:profiles", cx);
            page.draw(cx);
            assert_eq!(all(&page, "name", cx)[..2], ["Typed", "Second"]);
            // One for the text and one for the item, or both at once.
            assert!(page.saves() <= 2, "{}", page.saves());
            let last = page.sent.borrow().last().cloned();
            assert_eq!(
                last,
                page.form
                    .read_with(cx, |form, _| form.get(&KeyPath::default()))
            );
        }
    }

    /// An item's inputs go with it, and the focus was in one of them.
    #[gpui_kit::test]
    fn the_keys_work_after_the_item_with_the_focus_is_gone(cx: &mut TestAppContext) {
        for controls in both() {
            let (page, _) = open_view(&settings(), WIDE, controls, Preset::Desktop, cx);
            page.type_into("Name", "Typed", cx);
            click(&page, "entry:1:profiles", cx);
            page.press("ctrl-s", cx);
            page.settle(cx);
            assert_eq!(page.saves(), 1, "after another item was chosen");

            page.type_into("Name", "Other", cx);
            click(&page, "remove:profiles", cx);
            page.press("ctrl-s", cx);
            page.settle(cx);
            assert_eq!(page.saves(), 2, "after the item was removed");
        }
    }

    /// One click on the row's button takes every item away, and with `Preset::Live` that is saved at once.
    #[gpui_kit::test]
    fn a_reset_of_the_whole_list_can_be_undone(cx: &mut TestAppContext) {
        for controls in both() {
            let (page, _) = open_view(&settings(), WIDE, controls, Preset::Live, cx);
            click(&page, "reset:profiles", cx);
            assert!(all(&page, "id", cx).is_empty());
            assert!(page.shows("Reset to the default", cx));
            click(&page, "undo:profiles", cx);
            assert_eq!(all(&page, "id", cx), ["a", "b"]);
            assert!(!page.has("undo:profiles", cx));
        }
    }

    struct Locked(Memory);

    impl Store for Locked {
        fn value(&self) -> Value {
            self.0.value()
        }

        fn shape(&self) -> Shape {
            self.0.shape()
        }

        fn read_only(&self) -> Option<String> {
            Some("locked".to_owned())
        }

        fn save(
            &mut self,
            saved: &Value,
            draft: &Value,
            cx: &mut App,
        ) -> Task<Result<Stored, Failure>> {
            self.0.save(saved, draft, cx)
        }
    }

    #[gpui_kit::test]
    fn a_kind_that_cannot_change_opens_no_menu(cx: &mut TestAppContext) {
        let action = || Action::OpenApp {
            device: String::new(),
            amount: String::new(),
        };
        let value = Actions {
            all: vec![action()],
            one: Some(action()),
            ..Actions::default()
        };
        // Not only drawn as disabled.
        for controls in both() {
            for (button, locked) in [
                ("kind:all", false),
                ("kind:all", true),
                ("control:one", false),
                ("control:one", true),
            ] {
                let memory = Memory::new(&value);
                let controls = controls.clone();
                let (page, _) = match locked {
                    true => open_store(Locked(memory), WIDE, controls, Preset::Desktop, cx),
                    false => open_store(memory, WIDE, controls, Preset::Desktop, cx),
                };
                page.click(button, cx);
                page.settle(cx);
                let is_open =
                    page.update(cx, |window, _| window.try_find_by_label("Volume").is_some());
                assert_eq!(is_open, !locked, "{button}");
            }
        }
    }

    #[gpui_kit::test]
    fn a_fixed_list_keeps_its_items(cx: &mut TestAppContext) {
        let value = Actions {
            pair: vec![Rule::default(), Rule::default()],
            ..Actions::default()
        };
        let (page, _) = open_view(&value, WIDE, Controls::new(), Preset::Desktop, cx);
        assert!(page.has("entry:1:pair", cx));
        for part in ["add", "duplicate", "remove", "up", "down"] {
            assert!(!page.has(&format!("{part}:pair"), cx), "{part}");
        }
    }
}
