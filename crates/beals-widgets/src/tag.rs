//! Tags and chips.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::accesskit::Toggled;
use gpui_kit::base::{Button as Base, Selectable};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    div,
};

use crate::around::Around;
use crate::dimmed::is_dimmed;
use crate::style::{Drawn, focus_ring, on_press};
use crate::{Kind, Look, Shape, State, style};

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type OnRemove = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagLook {
    /// Nothing changes under the pointer.
    pub look: Look,
    /// After the icon, besides the gap.
    pub icon_margin: Pixels,
    /// The dot's side.
    pub dot: Pixels,
    /// Else the text's.
    pub suffix: Option<Hsla>,
    /// The icon that removes it, its side and its colour, else the text's.
    pub remove: (SharedString, Pixels, Option<Hsla>),
}

/// A short text in a box, which may be clicked or removed.
#[derive(Clone, IntoElement)]
pub struct Tag {
    id: ElementId,
    kind: Kind,
    text: SharedString,
    icon: Option<Icon>,
    dot: Option<Hsla>,
    suffix: Option<SharedString>,
    toggled: Option<bool>,
    open: Option<bool>,
    disabled: bool,
    on_click: Option<OnClick>,
    on_remove: Option<OnRemove>,
    remove_id: Option<ElementId>,
}

impl Tag {
    pub fn new(kind: Kind, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        Tag {
            id: ElementId::Name(text.clone()),
            kind,
            text,
            icon: None,
            dot: None,
            suffix: None,
            toggled: None,
            open: None,
            disabled: false,
            on_click: None,
            on_remove: None,
            remove_id: None,
        }
    }

    /// Else its text, which two that are clicked or removed can't share.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    #[must_use]
    pub fn dot(mut self, color: Hsla) -> Self {
        self.dot = Some(color);
        self
    }

    /// Paler text after its own.
    #[must_use]
    pub fn suffix(mut self, text: impl Into<SharedString>) -> Self {
        self.suffix = Some(text.into());
        self
    }

    /// For one that stays on: whether it is.
    #[must_use]
    pub fn toggled(mut self, on: bool) -> Self {
        self.toggled = Some(on);
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Makes it a button.
    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Shows the icon that removes it. Better not in one that is clicked: screen readers don't find a button in a
    /// button.
    #[must_use]
    pub fn on_remove(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_remove = Some(Rc::new(handler));
        self
    }

    /// Of the button that removes it. Else a child of the tag's id, named "remove".
    #[must_use]
    pub fn remove_id(mut self, id: impl Into<ElementId>) -> Self {
        self.remove_id = Some(id.into());
        self
    }
}

/// So that it can open a popover, which makes it a button.
impl Selectable for Tag {
    fn selected(mut self, selected: bool) -> Self {
        self.open = Some(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.open == Some(true)
    }
}

impl RenderOnce for Tag {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).tag.get(self.kind).clone();
        if is_dimmed() {
            look.look.disabled.opacity = None;
        }
        let shape = &look.look.shape;
        let face = look.look.face(State {
            selected: self.toggled == Some(true),
            disabled: self.disabled,
            ..State::default()
        });
        let is_button = self.on_click.is_some() || self.open.is_some();
        let remove = self.on_remove.map(|on_remove| {
            let id = self.remove_id.unwrap_or_else(|| {
                ElementId::NamedChild(Arc::new(self.id.clone()), "remove".into())
            });
            let focus = window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle());
            let focus = focus.read(cx).clone();
            let (path, side, color) = look.remove.clone();
            let ring = Shape {
                radius: side / 2.,
                focus: (shape.focus.clone()).filter(|ring| ring.shows(&focus, window)),
                ..Shape::default()
            };
            let icon = Icon::empty().path(path).size(side).flex_none();
            let button = Base::new(id)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .disabled(self.disabled)
                .track_focus(&focus)
                .accessibility_label(format!("Remove {}", self.text))
                .when(!self.disabled, |button| {
                    button
                        .cursor_pointer()
                        .on_any_mouse_down(move |_, window, cx| {
                            on_press(window, cx);
                            if is_button {
                                cx.stop_propagation();
                            }
                        })
                })
                .on_click(move |_, window, cx| {
                    // Not a click on the tag too.
                    if is_button {
                        cx.stop_propagation();
                    }
                    on_remove(window, cx);
                })
                .child(icon.when_some(color, Styled::text_color));
            button.children(focus_ring(&ring)).into_any_element()
        });
        let icon = self.icon.map(|icon| {
            let icon = icon.size(shape.icon).flex_none().mr(look.icon_margin);
            icon.when_some(face.icon, Styled::text_color)
                .into_any_element()
        });
        let dot = self.dot.map(|color| {
            let dot = div().flex_none().size(look.dot).rounded_full().bg(color);
            dot.into_any_element()
        });
        let name = match &self.suffix {
            Some(suffix) => format!("{}{suffix}", self.text).into(),
            None => self.text.clone(),
        };
        let suffix = self.suffix.map(|text| {
            let suffix = div().when_some(look.suffix, Styled::text_color);
            suffix.child(text).into_any_element()
        });
        let text = self.text.clone().into_any_element();
        let parts: Vec<AnyElement> = [dot, icon, Some(text), suffix, remove]
            .into_iter()
            .flatten()
            .collect();
        if !is_button {
            return div()
                .id(self.id)
                .test_support()
                .flex()
                .flex_none()
                .items_center()
                .gap(shape.gap)
                .draw_shape(shape)
                .draw_face(&face)
                .aria_label(name)
                .children(parts)
                .into_any_element();
        }
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let is_focused = (shape.focus.as_ref()).is_some_and(|ring| ring.shows(&focus, window));
        // The base button's own line height is the font's size.
        let line = window.text_style().line_height;
        let tag = Base::new(self.id)
            .line_height(line)
            .flex()
            .flex_none()
            .items_center()
            .gap(shape.gap)
            .draw_shape(shape)
            .draw_face(&face)
            .disabled(self.disabled)
            .track_focus(&focus)
            .accessibility_label(name)
            .when_some(self.toggled, |button, on| {
                button.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .when(!self.disabled, |button| {
                button.on_any_mouse_down(|_, window, cx| on_press(window, cx))
            })
            .when_some(self.on_click, |button, on_click| {
                button.on_click(move |event, window, cx| on_click(event, window, cx))
            })
            .children(parts)
            .when(is_focused, |button| button.children(focus_ring(shape)));
        Around::guarding(tag).into_any_element()
    }
}
