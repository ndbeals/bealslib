//! One or several of a long list, by searching it: apps, audio devices.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::TestTextExt;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, Context, Div, Edges, ElementId, Entity, Focusable, Hsla, ImageSource,
    InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, StyledImage, Subscription, TestSupportExt,
    Window, div, hsla, img, linear_color_stop, linear_gradient, white,
};

use crate::dialog::{ENTER_AS_KEY, bind_enter_as_key};
use crate::middle_scroll::with_middle_scroll;
use crate::rows::Step;
use crate::style::Drawn;
use crate::{
    Checkbox, Face, Font, Input, InputLook, Look, SelectLook, State, Surface, TextLook, style,
};

type OnPick = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;
type OnChange = Rc<dyn Fn(Vec<SharedString>, &mut Window, &mut App)>;
type Change = Box<dyn FnOnce(&mut PickerLook)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerLook {
    /// Around it, unless it is [`Picker::bare`].
    pub surface: Surface,
    pub search: InputLook,
    pub search_icon: Option<SharedString>,
    pub search_margin: Edges<Pixels>,
    /// Under the search field.
    pub line: Option<Hsla>,
    /// How many are chosen, beside the search field.
    pub count: Surface,
    /// A chosen one has the selected face.
    pub row: Look,
    /// Over the face of the row that the keys are on.
    pub keys: Face,
    /// Of the rows. More of them scroll.
    pub max_height: Pixels,
    /// The side of an item's image, and of the letter in its place.
    pub tile: Pixels,
    pub tile_radius: Pixels,
    pub tile_font: Font,
    pub detail: TextLook,
    /// At the end of the chosen row, if there can be only one: an icon with its size.
    pub check: Option<(SharedString, Pixels)>,
    pub empty: TextLook,
}

impl PickerLook {
    /// As the list of a select, with room for a tile in each row.
    #[must_use]
    pub fn of(select: &SelectLook, input: &InputLook) -> PickerLook {
        let mut row = select.row.clone();
        let height = row.shape.font.size.unwrap_or(gpui_kit::px(14.));
        row.shape.gap = height * 0.6;
        PickerLook {
            surface: select.list.clone(),
            search: input.clone(),
            search_icon: select.search.icon.clone(),
            search_margin: Edges {
                bottom: height * 0.4,
                ..Edges::default()
            },
            line: None,
            count: select.badge.clone(),
            keys: select.keys.clone(),
            max_height: select.max_height,
            tile: height * 1.7,
            tile_radius: height * 0.4,
            tile_font: Font {
                size: Some(height * 0.85),
                ..Font::default()
            },
            detail: select.detail.clone(),
            check: select.check.clone(),
            empty: select.empty.clone(),
            row,
        }
    }
}

/// What a [`Picker`] lists.
#[derive(Clone)]
pub struct PickerItem {
    /// What the handlers are given. Each item has its own. A search looks at it too.
    pub key: SharedString,
    pub label: SharedString,
    /// Dim text at the end: "OUTPUT".
    pub detail: Option<SharedString>,
    /// Else the label's first letter, on a colour that is made from it.
    pub image: Option<ImageSource>,
}

impl PickerItem {
    pub fn new(key: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        PickerItem {
            key: key.into(),
            label: label.into(),
            detail: None,
            image: None,
        }
    }

    fn is_found(&self, query: &str) -> bool {
        self.label.to_lowercase().contains(query) || self.key.to_lowercase().contains(query)
    }
}

/// A list with a search field above it, all in sight: mostly the content of a [`Popover`](crate::Popover), which the
/// caller closes after a pick. The caller passes what is chosen back in.
#[derive(IntoElement)]
pub struct Picker {
    id: ElementId,
    items: Vec<PickerItem>,
    selected: Vec<SharedString>,
    bare: bool,
    focused: bool,
    placeholder: SharedString,
    empty_text: SharedString,
    on_pick: Option<OnPick>,
    on_change: Option<OnChange>,
    change: Option<Change>,
}

impl Picker {
    pub fn new(id: impl Into<ElementId>, items: Vec<PickerItem>) -> Self {
        Picker {
            id: id.into(),
            items,
            selected: Vec::new(),
            bare: false,
            focused: false,
            placeholder: "Search…".into(),
            empty_text: "Nothing found".into(),
            on_pick: None,
            on_change: None,
            change: None,
        }
    }

    /// The keys of what is chosen.
    #[must_use]
    pub fn selected(mut self, keys: impl IntoIterator<Item = SharedString>) -> Self {
        self.selected = keys.into_iter().collect();
        self
    }

    /// Without a box of its own, in something that has one.
    #[must_use]
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// The search field gets the focus when the picker appears, as it should in a popover.
    #[must_use]
    pub fn focused(mut self) -> Self {
        self.focused = true;
        self
    }

    #[must_use]
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Shown if nothing is found.
    #[must_use]
    pub fn empty_text(mut self, text: impl Into<SharedString>) -> Self {
        self.empty_text = text.into();
        self
    }

    /// For one of them: given the key of the one that is chosen.
    #[must_use]
    pub fn on_pick(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    /// For several, each with a checkbox: given all that are chosen now, a new one last.
    #[must_use]
    pub fn on_change(
        mut self,
        handler: impl Fn(Vec<SharedString>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl FnOnce(&mut PickerLook) + 'static) -> Self {
        self.change = Some(Box::new(change));
        self
    }
}

struct Memory {
    query: Entity<InputState>,
    /// Its placeholder.
    hint: SharedString,
    /// The row that the keys are on, of those that are found.
    lit: Option<usize>,
    scroll: ScrollHandle,
    _typed: Subscription,
}

impl Memory {
    fn new(focused: bool, window: &mut Window, cx: &mut Context<Memory>) -> Memory {
        let query = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe(&query, |memory: &mut Memory, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                memory.lit = None;
                memory.scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        if focused {
            // Behind what opened it, which may give the focus to its own content.
            let field = query.clone();
            window.on_next_frame(move |window, cx| {
                let focus = field.focus_handle(cx);
                window.focus(&focus, cx);
            });
        }
        Memory {
            query,
            hint: SharedString::default(),
            lit: None,
            scroll: ScrollHandle::new(),
            _typed: typed,
        }
    }
}

/// The new choice after a click on `key`.
fn toggled(selected: &[SharedString], key: &SharedString) -> Vec<SharedString> {
    let mut new = selected.to_vec();
    match new.iter().position(|chosen| chosen == key) {
        Some(at) => drop(new.remove(at)),
        None => new.push(key.clone()),
    }
    new
}

/// The same for the same label, in every run of the app.
fn hue(label: &str) -> f32 {
    let hue = label.chars().fold(0_u32, |hue, letter| {
        (hue * 31 + letter as u32 % 0xffff) % 360
    });
    hue as f32
}

fn letter(label: &str) -> SharedString {
    let first = label.trim().chars().next();
    first
        .map_or_else(|| "?".to_owned(), |first| first.to_uppercase().collect())
        .into()
}

fn tile(item: &PickerItem, look: &PickerLook) -> Div {
    let tile = div().flex_none().size(look.tile).rounded(look.tile_radius);
    if let Some(image) = item.image.clone() {
        let image = img(image)
            .size_full()
            .object_fit(gpui_kit::ObjectFit::Contain);
        return tile.child(image);
    }
    let hue = hue(&item.label);
    let color = |hue: f32, light| hsla(hue % 360. / 360., 0.55, light, 1.);
    tile.flex()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            135.,
            linear_color_stop(color(hue, 0.45), 0.),
            linear_color_stop(color(hue + 28., 0.34), 1.),
        ))
        .draw_font(&look.tile_font)
        .font_weight(gpui_kit::FontWeight::BOLD)
        .text_color(white())
        .child(letter(&item.label))
}

impl RenderOnce for Picker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        bind_enter_as_key(cx);
        let mut look = style(cx).picker.clone();
        if let Some(change) = self.change {
            change(&mut look);
        }
        let focused = self.focused;
        let memory = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            Memory::new(focused, window, cx)
        });
        let Memory {
            query, lit, scroll, ..
        } = memory.read(cx);
        let (query, lit, scroll) = (query.clone(), *lit, scroll.clone());
        if memory.read(cx).hint != self.placeholder {
            let hint = self.placeholder.clone();
            memory.update(cx, |memory, _| memory.hint = hint.clone());
            query.update(cx, |query, cx| query.set_placeholder(hint, window, cx));
        }
        let text = query.read(cx).value().trim().to_lowercase();
        let found: Vec<&PickerItem> = self
            .items
            .iter()
            .filter(|item| item.is_found(&text))
            .collect();
        let lit = lit.filter(|lit| *lit < found.len());

        let many = self.on_change.is_some();
        let selected: Rc<[SharedString]> = self.selected.into();
        let choose = {
            let (on_pick, on_change, selected) = (self.on_pick, self.on_change, selected.clone());
            Rc::new(
                move |key: &SharedString, window: &mut Window, cx: &mut App| {
                    if let Some(on_change) = &on_change {
                        on_change(toggled(&selected, key), window, cx);
                    } else if let Some(on_pick) = &on_pick {
                        on_pick(key.clone(), window, cx);
                    }
                },
            )
        };
        let parent = Arc::new(self.id.clone());
        let rows: Vec<_> = found
            .iter()
            .enumerate()
            .map(|(at, item)| {
                let chosen = selected.contains(&item.key);
                let state = State {
                    selected: chosen,
                    ..State::default()
                };
                let mut face = look.row.face(state);
                if lit == Some(at) {
                    face = look.keys.clone().over(&face);
                }
                let over = look.row.hover.clone().over(&face);
                let (key, choose) = (item.key.clone(), choose.clone());
                let end =
                    match many {
                        true => {
                            let id = ElementId::NamedChild(
                                parent.clone(),
                                format!("{}+box", item.key).into(),
                            );
                            let label = item.label.clone();
                            let mark = Checkbox::new(id, chosen).name(label).tab_stop(false);
                            Some(mark.into_any_element())
                        }
                        false => look.check.clone().filter(|_| chosen).map(|(path, side)| {
                            Icon::empty().path(path).size(side).into_any_element()
                        }),
                    };
                let label = div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(item.label.clone());
                div()
                    .id(ElementId::NamedChild(parent.clone(), item.key.clone()))
                    .test_support()
                    .role(Role::ListBoxOption)
                    .aria_label(item.label.clone())
                    .aria_selected(chosen)
                    .w_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(look.row.shape.gap)
                    .draw_shape(&look.row.shape)
                    .draw_face(&face)
                    .hover(|row| row.draw_face(&over))
                    .on_click(move |_, window, cx| choose(&key, window, cx))
                    .child(tile(item, &look))
                    .child(label.test_text(item.label.clone()))
                    .children(item.detail.clone().map(|detail| look.detail.draw(detail)))
                    .children(end.map(|end| div().flex_none().child(end)))
            })
            .collect();
        let nothing = found.is_empty().then(|| {
            let text = look.empty.draw(self.empty_text.clone());
            div().w_full().flex().justify_center().child(text)
        });
        let list = div()
            .id(ElementId::NamedChild(parent.clone(), "+rows".into()))
            .role(Role::ListBox)
            .flex()
            .flex_col()
            .max_h(look.max_height)
            .children(rows)
            .children(nothing);
        let list = with_middle_scroll(list, &scroll, window, cx);

        let step = |step: Step| {
            let (memory, can) = (memory.clone(), vec![true; found.len()]);
            move |cx: &mut App| {
                memory.update(cx, |memory, cx| {
                    memory.lit = step.from(lit, &can);
                    if let Some(lit) = memory.lit {
                        memory.scroll.scroll_to_item(lit);
                    }
                    cx.notify();
                });
            }
        };
        let (up, down) = (step(Step::Up), step(Step::Down));
        // Enter takes the first one that a search finds.
        let first = (!text.is_empty()).then_some(0);
        let taken = lit.or(first).and_then(|at| found.get(at));
        let taken = taken.map(|item| item.key.clone());
        let icon = look
            .search_icon
            .clone()
            .map(|path| Icon::empty().path(path));
        let search_look = look.search.clone();
        let search = Input::new(&query)
            .name(self.placeholder)
            .when_some(icon, Input::prefix_icon)
            .look(move |look| *look = search_look);
        let count = (many && !selected.is_empty()).then(|| {
            let text = SharedString::from(format!("{} selected", selected.len()));
            let count = div().flex_none().draw_surface(&look.count);
            count.child(text.clone()).test_text(text)
        });
        let margin = look.search_margin;
        let head = div()
            .flex()
            .items_center()
            .gap(look.row.shape.gap)
            .pt(margin.top)
            .pr(margin.right)
            .pb(margin.bottom)
            .pl(margin.left)
            .when_some(look.line, |head, line| head.border_b_1().border_color(line))
            .child(div().flex_1().min_w_0().child(search))
            .children(count);
        div()
            .id(self.id)
            .test_support()
            .key_context(ENTER_AS_KEY)
            .capture_action(move |_: &MoveUp, _, cx| {
                cx.stop_propagation();
                up(cx);
            })
            .capture_action(move |_: &MoveDown, _, cx| {
                cx.stop_propagation();
                down(cx);
            })
            .capture_key_down(move |event, window, cx| {
                if event.keystroke.key == "enter" {
                    window.prevent_default();
                    cx.stop_propagation();
                    if let Some(key) = taken.as_ref().filter(|_| !event.is_held) {
                        choose(key, window, cx);
                    }
                }
            })
            .w_full()
            .flex()
            .flex_col()
            .when(!self.bare, |picker| {
                picker.draw_surface(&look.surface).overflow_hidden()
            })
            .child(head)
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::SharedString;

    use super::{hue, letter, toggled};

    #[test]
    fn a_click_adds_at_the_end_and_takes_out_again() {
        let keys = |keys: &[&str]| -> Vec<SharedString> {
            keys.iter()
                .map(|key| SharedString::from((*key).to_owned()))
                .collect()
        };
        assert_eq!(toggled(&keys(&["a"]), &"b".into()), keys(&["a", "b"]));
        assert_eq!(toggled(&keys(&["a", "b"]), &"a".into()), keys(&["b"]));
    }

    #[test]
    fn every_label_has_a_letter_and_a_colour() {
        assert_eq!([letter("  spotify"), letter("")], ["S", "?"]);
        for label in ["spotify.exe", "", "Ünïcödé", "🎧 Headset"] {
            assert!((0. ..360.).contains(&hue(label)), "{label}");
        }
        assert_ne!(hue("Spotify") as u32, hue("Discord") as u32);
    }
}
