//! The slider.

use std::rc::Rc;

use gpui_kit::base::slider::SliderState;
use gpui_kit::base::{
    Slider as Base, SliderIndicator, SliderThumb, SliderTrack, TestTextExt, spring,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Background, BoxShadow, CursorStyle, Entity, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px, relative,
};

use crate::dimmed::is_dimmed;
use crate::{FocusRing, TextLook, style};

type Change = Rc<dyn Fn(&mut SliderLook)>;

#[derive(Clone, Debug, PartialEq)]
pub struct SliderLook {
    pub track: Hsla,
    /// While it is pressed.
    pub track_pressed: Option<Hsla>,
    pub fill: Background,
    /// The fill's shadow.
    pub glow: Vec<BoxShadow>,
    /// The track's.
    pub height: Pixels,
    /// How high the part is that can be pressed.
    pub hit: Pixels,
    pub radius: Pixels,
    pub thumb: Hsla,
    pub thumb_size: Pixels,
    pub thumb_border: Option<(Pixels, Hsla)>,
    pub thumb_shadow: Vec<BoxShadow>,
    pub cursor: Option<CursorStyle>,
    /// Around the thumb.
    pub focus: Option<FocusRing>,
    /// Whether the ring grows under the pointer too.
    pub ring_on_hover: bool,
    pub value: TextLook,
    /// Between the slider and the value beside it.
    pub value_gap: Pixels,
    /// The least that the value takes. It is at the right of it.
    pub value_width: Pixels,
}

/// The pointer on the thumb.
#[derive(Default)]
struct Pointer {
    over: bool,
    pressed: bool,
}

/// Over the kit's `SliderState`, for one value. As wide as what it is in. Two on one page need a state each: it
/// knows where its slider is, and a press or drag counts from there.
#[derive(Clone, IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    value: Option<SharedString>,
    name: Option<SharedString>,
    disabled: bool,
    change: Option<Change>,
}

impl Slider {
    pub fn new(state: &Entity<SliderState>) -> Self {
        Slider {
            state: state.clone(),
            value: None,
            name: None,
            disabled: false,
            change: None,
        }
    }

    /// Beside it: "50 %".
    #[must_use]
    pub fn value_text(mut self, text: impl Into<SharedString>) -> Self {
        self.value = Some(text.into());
        self
    }

    /// For screen readers.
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

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl Fn(&mut SliderLook) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).slider.clone();
        if let Some(change) = &self.change {
            change(&mut look);
        }
        let disabled = self.disabled;
        let id = self.state.entity_id();
        let at = self.state.read(cx).percentage().end.clamp(0., 1.);
        let focus = window.use_keyed_state(("slider-focus", id), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let is_focused = focus.is_focused(window);
        let pointer = window.use_keyed_state(("slider-pointer", id), cx, |_, _| Pointer::default());

        // Nothing says so any more when the pointer leaves it.
        if disabled && (pointer.read(cx).over || pointer.read(cx).pressed) {
            pointer.update(cx, |pointer, _| *pointer = Pointer::default());
        }

        let edge = look
            .focus
            .as_ref()
            .filter(|ring| ring.shows(&focus, window));
        let edge = edge.and_then(|ring| ring.edge).map(|color| {
            let line = div().absolute().inset_0().rounded_full();
            line.border_1().border_color(color)
        });
        let ring = look.focus.map(|ring| {
            let Pointer { over, pressed } = *pointer.read(cx);
            // Pressed too: a drag moves the thumb from under the pointer for a frame.
            let under = look.ring_on_hover && (over || pressed);
            let shown = if ring.shows(&focus, window) || under {
                1.
            } else {
                0.
            };
            let shown = match look.ring_on_hover {
                true => {
                    let motion = cx.theme().motion_tokens().spring_control;
                    spring((("slider", id), "ring"), shown, motion, window, cx)
                }
                false => shown,
            };
            let width = ring.width * shown;
            div()
                .absolute()
                .inset(-width)
                .rounded_full()
                .border(width)
                .border_color(ring.color.opacity(shown))
        });
        let press = |pressed| {
            let pointer = pointer.clone();
            move |cx: &mut App| {
                pointer.update(cx, |pointer, cx| {
                    pointer.pressed = pressed;
                    cx.notify();
                });
            }
        };
        let (down, up, up_out) = (press(true), press(false), press(false));
        let cursor = look.cursor.filter(|_| !disabled);
        let thumb = SliderThumb::new(&self.state)
            .disabled(disabled)
            .absolute()
            .top((look.height - look.thumb_size) / 2.)
            .left(relative(at))
            .ml(-look.thumb_size / 2.)
            .size(look.thumb_size)
            .rounded_full()
            .shadow(look.thumb_shadow)
            .when_some(cursor, Styled::cursor)
            .map(|thumb| match look.thumb_border {
                // Behind the fill, so that a translucent one lies on the track.
                Some((width, color)) => {
                    let fill = div().size_full().rounded_full().bg(look.thumb);
                    thumb.p(width).bg(color).child(fill)
                }
                None => thumb.bg(look.thumb),
            })
            .when(!disabled && look.ring_on_hover, |thumb| {
                thumb
                    .on_hover(move |over, _, cx| {
                        pointer.update(cx, |pointer, cx| {
                            pointer.over = *over;
                            cx.notify();
                        });
                    })
                    // The base thumb keeps the press to itself, so it is read before.
                    .capture_any_mouse_down(move |event, _, cx| {
                        if event.button == MouseButton::Left {
                            down(cx);
                        }
                    })
                    .capture_any_mouse_up(move |_, _, cx| up(cx))
                    .on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(cx))
            })
            .children(ring)
            .children(edge);
        let fill = div()
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(relative(at))
            .rounded(look.radius)
            .bg(look.fill)
            .shadow(look.glow);
        let track = SliderIndicator::new(&self.state)
            .relative()
            .w_full()
            .h(look.height)
            .rounded(look.radius)
            .bg(look.track)
            .when_some(look.track_pressed.filter(|_| !disabled), |track, color| {
                track.active(move |style| style.bg(color))
            })
            .child(fill)
            .child(thumb);
        let slider = Base::new(&self.state)
            .disabled(disabled)
            // Also while it is disabled with the focus on it, so that Tab can leave.
            .when(!disabled || is_focused, |slider| {
                slider.track_focus(&focus.tab_index(0).tab_stop(!disabled))
            })
            .when_some(self.name, Base::accessibility_label)
            .w_full()
            .child(
                SliderTrack::new(&self.state)
                    .disabled(disabled)
                    .flex()
                    .items_center()
                    .w_full()
                    .h(look.hit)
                    .when_some(cursor, Styled::cursor)
                    .child(track),
            );
        let value = self.value.map(|text| {
            let value = look.value.around().flex().justify_end();
            let value = value.min_w(look.value_width).child(text.clone());
            value.test_text(text)
        });
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(look.value_gap)
            .when(disabled && !is_dimmed(), |row| row.opacity(0.5))
            .child(div().flex_1().min_w(px(0.)).child(slider))
            .children(value)
    }
}
