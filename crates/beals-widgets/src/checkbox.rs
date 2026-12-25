//! The checkbox.

use std::rc::Rc;

use gpui_kit::base::{Checkbox as Base, CheckboxIndicator, CheckboxState, spring};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Background, CursorStyle, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, SharedString, Styled, Window, px,
};

use crate::around::Around;
use crate::dimmed::is_dimmed;
use crate::style::{focus_ring, on_press};
use crate::{FocusRing, Kind, Shape, TextLook, style};

type OnChange = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq)]
pub struct CheckboxLook {
    /// The box's side, with its border of 1.
    pub size: Pixels,
    pub radius: Pixels,
    /// The mark's side.
    pub mark: Pixels,
    pub on: CheckboxFace,
    pub off: CheckboxFace,
    /// Inside a [`Dimmed`](crate::Dimmed) part the enabled faces are drawn.
    pub disabled_on: CheckboxFace,
    pub disabled_off: CheckboxFace,
    pub cursor: Option<CursorStyle>,
    pub label: TextLook,
    pub label_disabled: Option<Hsla>,
    /// How far under the label's top the box is.
    pub top: Pixels,
    /// Between the box and its label.
    pub gap: Pixels,
    /// Around both.
    pub focus: Option<FocusRing>,
    pub focus_radius: Pixels,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckboxFace {
    pub fill: Background,
    pub border: Hsla,
    pub mark: Hsla,
}

/// On or off, with a mark. The caller passes the new value back in.
#[derive(Clone, IntoElement)]
pub struct Checkbox {
    id: ElementId,
    on: bool,
    kind: Kind,
    label: Option<SharedString>,
    name: Option<SharedString>,
    disabled: bool,
    tab_stop: bool,
    on_change: Option<OnChange>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Checkbox {
            id: id.into(),
            on,
            kind: Kind::DEFAULT,
            label: None,
            name: None,
            disabled: false,
            tab_stop: true,
            on_change: None,
        }
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// Beside it. A click on it counts too.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// For screen readers, where there is no label.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// For one that only shows what its row is, which the keys work on.
    #[must_use]
    pub(crate) fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// Given the new value.
    #[must_use]
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).checkbox.get(self.kind).clone();
        let (on, disabled) = (self.on, self.disabled);
        let fades = disabled && !is_dimmed();
        let face = match (on, fades) {
            (true, false) => look.on,
            (false, false) => look.off,
            (true, true) => look.disabled_on,
            (false, true) => look.disabled_off,
        };
        if fades {
            look.label.color = look.label_disabled.or(look.label.color);
        }
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let ring = Shape {
            radius: look.focus_radius,
            focus: look.focus.filter(|ring| ring.shows(&focus, window)),
            ..Shape::default()
        };
        let motion = cx.theme().motion_tokens().spring_control;
        let shown = if on { 1. } else { 0. };
        let shown = spring((self.id.clone(), "mark"), shown, motion, window, cx);
        let mark = (shown > 0.).then(|| {
            Icon::empty()
                .path("icons/check.svg")
                .absolute()
                .top(px(1.))
                .left(px(1.))
                .size(look.mark)
                .text_color(face.mark)
                .opacity(shown)
        });
        let square = CheckboxIndicator::new()
            .checked(on)
            .disabled(disabled)
            .relative()
            .flex_none()
            .size(look.size)
            .border_1()
            .border_color(face.border)
            .rounded(look.radius)
            .bg(face.fill)
            .when(self.label.is_some(), |square| square.mt(look.top))
            .children(mark);
        let label = self.label.clone();
        let label = label.map(|text| look.label.around().flex_shrink_1().min_w_0().child(text));
        let checkbox = Base::new(self.id)
            .state(if on {
                CheckboxState::Checked
            } else {
                CheckboxState::Unchecked
            })
            .disabled(disabled)
            .tab_stop(self.tab_stop)
            .track_focus(&focus)
            .relative()
            .flex()
            .items_start()
            .gap(look.gap)
            .when_some(look.cursor.filter(|_| !disabled), Styled::cursor)
            .on_any_mouse_down(|_, window, cx| on_press(window, cx))
            .when_some(self.name.or(self.label), Base::accessibility_label)
            .when_some(self.on_change.filter(|_| !disabled), |checkbox, handler| {
                checkbox.on_change(move |_, _, window, cx| handler(&!on, window, cx))
            })
            .child(square)
            .children(label)
            .children(focus_ring(&ring));
        Around::guarding(checkbox)
    }
}
