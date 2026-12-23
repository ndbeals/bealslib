//! The switch.

use std::rc::Rc;

use gpui_kit::base::{Switch as Base, SwitchThumb, SwitchTrack, spring};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Background, BoxShadow, CursorStyle, ElementId, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, RenderOnce, SharedString, Size, StatefulInteractiveElement, Styled,
    TestSupportExt, Window, div,
};

use crate::dimmed::is_dimmed;
use crate::style::{Drawn, focus_ring, on_press};
use crate::{FocusRing, Font, Kind, Shape, style};

type OnChange = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type Change = Rc<dyn Fn(&mut SwitchLook)>;

#[derive(Clone, Debug, PartialEq)]
pub struct SwitchLook {
    pub track: Size<Pixels>,
    pub knob: Pixels,
    /// Between the knob and the track's edge.
    pub inset: Pixels,
    /// Of the track and the knob, which are round without one.
    pub radius: Option<Pixels>,
    pub on: SwitchFace,
    pub off: SwitchFace,
    /// Inside a [`Dimmed`](crate::Dimmed) part the enabled faces are drawn.
    pub disabled_on: SwitchFace,
    pub disabled_off: SwitchFace,
    /// Of the whole switch. It shows the track through the knob: for a knob that hides it, fade the faces instead.
    pub disabled_opacity: f32,
    pub cursor: CursorStyle,
    pub disabled_cursor: CursorStyle,
    pub label: Font,
    /// Its colour while disabled.
    pub label_disabled: Option<Hsla>,
    pub label_disabled_opacity: f32,
    /// Between the switch and its label.
    pub gap: Pixels,
    pub focus: Option<FocusRing>,
    /// Whether the knob slides to its other end, or is there at once.
    pub slides: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SwitchFace {
    pub track: Background,
    pub knob: Background,
    /// The track's.
    pub shadow: Vec<BoxShadow>,
}

/// On or off. The caller passes the new value back in.
#[derive(Clone, IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    kind: Kind,
    label: Option<SharedString>,
    name: Option<SharedString>,
    disabled: bool,
    on_change: Option<OnChange>,
    change: Option<Change>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Switch {
            id: id.into(),
            on,
            kind: Kind::DEFAULT,
            label: None,
            name: None,
            disabled: false,
            on_change: None,
            change: None,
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

    /// Given the new value.
    #[must_use]
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl Fn(&mut SwitchLook) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).switch.get(self.kind).clone();
        if let Some(change) = &self.change {
            change(&mut look);
        }
        let (on, disabled) = (self.on, self.disabled);
        let fades = disabled && !is_dimmed();
        let face = match (on, fades) {
            (true, false) => look.on,
            (false, false) => look.off,
            (true, true) => look.disabled_on,
            (false, true) => look.disabled_off,
        };

        let handler = self.on_change.filter(|_| !disabled);
        let label = self.label.clone().map(|label| {
            let id = ElementId::NamedChild(self.id.clone().into(), "label".into());
            div()
                .id(id)
                .test_support()
                .draw_font(&look.label)
                .when(fades, |label| {
                    let label = label.opacity(look.label_disabled_opacity);
                    label.when_some(look.label_disabled, Styled::text_color)
                })
                .when_some(handler.clone(), |label, handler| {
                    label.on_click(move |_, window, cx| handler(&!on, window, cx))
                })
                .child(label)
        });

        let end = look.track.width - look.knob - look.inset;
        let left = if on { end } else { look.inset };
        let left = match look.slides {
            true => {
                let motion = cx.theme().motion_tokens().spring_move;
                spring((self.id.clone(), "knob"), left, motion, window, cx)
            }
            false => left,
        };

        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let clicks_focus = look.focus.as_ref().is_some_and(|ring| ring.always);
        let shape = Shape {
            radius: look.radius.unwrap_or(look.track.height / 2.),
            focus: look.focus.filter(|ring| ring.shows(&focus, window)),
            ..Shape::default()
        };
        let track = SwitchTrack::new((self.id.clone(), "track"))
            .relative()
            .size_full()
            .rounded(shape.radius)
            .bg(face.track)
            .shadow(face.shadow)
            .child(
                SwitchThumb::new(on)
                    .absolute()
                    .top((look.track.height - look.knob) / 2.)
                    .left(left)
                    .size(look.knob)
                    .rounded(shape.radius)
                    .bg(face.knob),
            )
            .children(focus_ring(&shape));
        let switch = Base::new(self.id)
            .checked(on)
            .disabled(disabled)
            .track_focus(&focus)
            .flex_none()
            .w(look.track.width)
            .h(look.track.height)
            .cursor(if disabled {
                look.disabled_cursor
            } else {
                look.cursor
            })
            .when(fades, |switch| switch.opacity(look.disabled_opacity))
            .when(!clicks_focus, |switch| {
                switch.on_any_mouse_down(|_, window, cx| on_press(window, cx))
            })
            .when_some(self.name.or(self.label), |switch, name| {
                switch.accessibility_label(name)
            })
            .when_some(handler, |switch, handler| {
                switch.on_change(move |on, _, window, cx| handler(&on, window, cx))
            })
            .child(track);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(look.gap)
            .child(switch)
            .children(label)
    }
}
