//! Buttons, with a label, an icon or both.

use std::rc::Rc;

use gpui_kit::base::{Button as Base, GlobalState, Selectable, TestTextExt};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Refineable, RenderOnce, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, accesskit::Toggled, div, px,
};

use crate::around::Around;
use crate::dimmed::is_dimmed;
use crate::style::{Drawn, focus_ring, on_press, warn_once};
use crate::{FocusRing, Kind, Look, Spinner, State, style, tooltip};

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type Change = Rc<dyn Fn(&mut Look)>;

/// A button that looks as [`Style::button`](crate::Style::button) says.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: Option<SharedString>,
    name: Option<SharedString>,
    kind: Kind,
    size: Kind,
    icon: Option<Icon>,
    end_icon: Option<Icon>,
    content: Option<AnyElement>,
    icon_color: Option<Hsla>,
    icon_size: Option<Pixels>,
    dot: Option<Hsla>,
    toggled: Option<bool>,
    expanded: Option<bool>,
    open: bool,
    disabled: bool,
    loading: bool,
    tooltip: Option<SharedString>,
    on_click: Option<OnClick>,
    change: Option<Change>,
    focus: Option<FocusHandle>,
    style: StyleRefinement,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Button {
            id: id.into(),
            label: None,
            name: None,
            kind: Kind::DEFAULT,
            size: Kind::DEFAULT,
            icon: None,
            end_icon: None,
            content: None,
            icon_color: None,
            icon_size: None,
            dot: None,
            toggled: None,
            expanded: None,
            open: false,
            disabled: false,
            loading: false,
            tooltip: None,
            on_click: None,
            change: None,
            focus: None,
            style: StyleRefinement::default(),
        }
    }

    /// One of [`Kind::ICON`]. It needs a tooltip or a name.
    pub fn icon_only(id: impl Into<ElementId>, icon: impl Into<Icon>) -> Self {
        Button::new(id).kind(Kind::ICON).icon(icon)
    }

    #[must_use]
    pub fn label(mut self, text: impl Into<SharedString>) -> Self {
        self.label = Some(text.into());
        self
    }

    /// For screen readers. Else the label, or the tooltip.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// One of [`Style::sizes`](crate::Style::sizes).
    #[must_use]
    pub fn size(mut self, size: Kind) -> Self {
        self.size = size;
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// After a label: the arrow of a menu.
    #[must_use]
    pub fn end_icon(mut self, icon: impl Into<Icon>) -> Self {
        self.end_icon = Some(icon.into());
        self
    }

    /// In place of icon and label, over the button's whole width: a row of a list, or a heading that folds. In the
    /// button's font and text colour. It needs a [`Button::name`].
    #[must_use]
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    /// In every state.
    #[must_use]
    pub fn icon_color(mut self, color: Hsla) -> Self {
        self.icon_color = Some(color);
        self
    }

    #[must_use]
    pub fn icon_size(mut self, side: Pixels) -> Self {
        self.icon_size = Some(side);
        self
    }

    /// A dot before the icon and the label.
    #[must_use]
    pub fn dot(mut self, color: Hsla) -> Self {
        self.dot = Some(color);
        self
    }

    /// For a button that stays on: whether it is.
    #[must_use]
    pub fn toggled(mut self, on: bool) -> Self {
        self.toggled = Some(on);
        self
    }

    /// For a button that shows and hides something, to screen readers: whether that is shown.
    #[must_use]
    pub fn expanded(mut self, shown: bool) -> Self {
        self.expanded = Some(shown);
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Shows a spinner in the icon's place.
    #[must_use]
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Also shown when disabled.
    #[must_use]
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    #[must_use]
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// For a widget around it that has to know when it has the focus.
    #[must_use]
    pub(crate) fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl Fn(&mut Look) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

/// So that it can open a popover or a menu: it is selected while that is open.
impl Selectable for Button {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

/// Over the look: for margins and the like.
impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).button.get(self.kind).clone();
        style(cx).sizes.get(self.size)(&mut look.shape);
        if let Some(change) = &self.change {
            change(&mut look);
        }
        if is_dimmed() {
            look.disabled.opacity = None;
        }
        let shape = &look.shape;

        // GPUI gives the hover's text colour to text and icons too late, so the button itself knows the pointer.
        let id = ElementId::NamedChild(self.id.clone().into(), "hover".into());
        let hovered = window.use_keyed_state(id, cx, |_, _| false);
        let hovers = !self.open || look.open_hovers;
        let state = State {
            hover: hovers && *hovered.read(cx),
            pressed: false,
            selected: self.toggled == Some(true) || (self.open && look.open_selects),
            disabled: self.disabled,
            loading: self.loading,
        };
        let mut face = look.face(state);
        let on = |hover, pressed| {
            look.face(State {
                hover: hover && hovers,
                pressed: pressed && hovers,
                ..state
            })
        };
        // Also as GPUI's own states: while a press is held, it says "not hovered" at the first move.
        let (mut over, mut pressed) = (on(true, false), on(true, true));

        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = self.focus.unwrap_or_else(|| focus.read(cx).clone());
        let is_focused = (shape.focus.as_ref()).is_some_and(|ring| ring.shows(&focus, window));
        if is_focused {
            for face in [&mut face, &mut over, &mut pressed] {
                FocusRing::on_border(shape, face);
            }
        }

        let name = self.name.or_else(|| self.label.clone());
        let name = name.or_else(|| self.tooltip.clone());
        if cfg!(debug_assertions) && name.is_none() {
            let id = self.id.to_string();
            warn_once(&id, || {
                format!("the button `{id}` has no label, tooltip or name")
            });
        }

        let spinner = self.loading.then(|| {
            let spinner = Spinner::new("spinner");
            match look.spinner.clone() {
                Some(look) => spinner.look(look),
                None => spinner,
            }
        });
        let (before, inside) = match look.loading_gap {
            Some(gap) => (spinner.map(|spinner| (spinner, gap)), None),
            None => (None, spinner),
        };
        let draw = |icon: Icon| {
            let side = self.icon_size.unwrap_or(shape.icon);
            let icon = icon.size(side).flex_none();
            icon.when_some(self.icon_color.or(face.icon), Styled::text_color)
        };
        let icon = self.icon.filter(|_| !self.loading).map(draw);
        let end_icon = self.end_icon.map(draw);
        let dot = self.dot.map(|color| {
            let dot = div().flex_none().size(px(8.)).mr(px(4.));
            dot.rounded_full().bg(color)
        });
        let label = self.label.map(|label| {
            div()
                .whitespace_nowrap()
                .when(shape.shrinks, |label| label.min_w_0().truncate())
                .child(label.clone())
                .test_text(label)
        });
        let row = || {
            let row = div().flex().items_center();
            row.when(shape.shrinks, |row| row.min_w_0())
        };
        let is_filled = self.content.is_some();
        let has_parts = dot.is_some() || icon.is_some() || inside.is_some() || label.is_some();
        let content = match self.content {
            Some(content) => Some(div().flex_1().min_w_0().child(content)),
            None => has_parts.then(|| {
                row()
                    .gap(shape.gap)
                    .children(dot)
                    .children(inside)
                    .children(icon)
                    .children(label)
                    .children(end_icon)
            }),
        };

        let blocked = self.loading && look.loading_blocks;
        // The base button's own line height is the font's size.
        let line = window.text_style().line_height;
        let mut button = Base::new(self.id)
            .line_height(line)
            .map(|button| match shape.shrinks || is_filled {
                true => button.flex_shrink(1.).min_w_0(),
                false => button.flex_none(),
            })
            .draw_shape(shape)
            .draw_face(&face)
            .hover(|style| style.draw_face(&over))
            .active(|style| style.draw_face(&pressed))
            .disabled(self.disabled)
            .track_focus(&focus)
            .when_some(name, |button, name| button.accessibility_label(name))
            .when_some(self.toggled, |button, on| {
                button.aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .when_some(self.expanded, |button, shown| button.aria_expanded(shown))
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |hovered, cx| {
                    *hovered = *over;
                    cx.notify();
                });
            })
            .when(!self.disabled, |button| {
                button.on_any_mouse_down(move |event, window, cx| {
                    on_press(window, cx);
                    if event.button == MouseButton::Left {
                        GlobalState::suppress_text_selection(cx);
                    }
                })
            })
            // The base button keeps such a press to itself.
            .when(self.disabled && style(cx).press_moves_focus, |button| {
                button.capture_any_mouse_down(move |_, window, cx| focus.focus(window, cx))
            })
            .when_some(self.on_click, |button, on_click| {
                button.on_click(move |event, window, cx| match blocked {
                    true => cx.stop_propagation(),
                    false => on_click(event, window, cx),
                })
            })
            .when_some(self.tooltip, |button, text| button.tooltip(tooltip(text)))
            .map(|button| match before {
                Some((spinner, gap)) => {
                    button.child(row().gap(gap).child(spinner).children(content))
                }
                None => button.children(content),
            })
            .when(is_focused, |button| button.children(focus_ring(shape)));
        button.style().refine(&self.style);
        Around::guarding(button)
    }
}
