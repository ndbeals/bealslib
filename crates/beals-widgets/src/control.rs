//! What all controls do the same way: how they show the focus, what a press does to it, and that they fade once.

use gpui_kit::{
    App, Div, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, Window,
};

use crate::around::Around;
use crate::dimmed::is_dimmed;
use crate::style::focus_ring;
use crate::{Face, Look, Shape, State, style};

/// The face of a control in this state. In a [`Dimmed`](crate::Dimmed) part it doesn't fade itself too.
pub(crate) fn face(look: &Look, state: State) -> Face {
    match state.disabled && is_dimmed() {
        false => look.face(state),
        true => {
            let mut look = look.clone();
            look.disabled.opacity = None;
            look.face(state)
        }
    }
}

/// The focus handle that the control keeps under its id.
pub(crate) fn focus_of(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    let focus = window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle());
    focus.read(cx).clone()
}

/// What is around the content of a control.
pub(crate) struct Frame {
    focus: FocusHandle,
    /// Whether a press gives it the focus in any style.
    always: bool,
    ring: Vec<Div>,
}

impl Frame {
    /// `faces` are all that it is drawn with: their borders are a part of the ring.
    pub(crate) fn new<const N: usize>(
        shape: &Shape,
        focus: &FocusHandle,
        faces: [&mut Face; N],
        window: &Window,
    ) -> Frame {
        let ring = shape.focus.as_ref();
        let shows = ring.is_some_and(|ring| ring.shows(focus, window));
        Frame::showing(shows, shape, focus, faces)
    }

    /// For one that shows it by a rule of its own.
    pub(crate) fn showing<const N: usize>(
        shows: bool,
        shape: &Shape,
        focus: &FocusHandle,
        faces: [&mut Face; N],
    ) -> Frame {
        Frame {
            focus: focus.clone(),
            always: shape.focus.as_ref().is_some_and(|ring| ring.always),
            ring: match shows {
                true => focus_ring(shape, faces),
                false => Vec::new(),
            },
        }
    }

    /// For the control, and for what counts as a part of it: a press gives it the focus if the style says so. Else what has
    /// it keeps it.
    pub(crate) fn pressed<E: InteractiveElement>(&self, part: E, disabled: bool) -> E {
        let (focus, always) = (self.focus.clone(), self.always);
        part.on_any_mouse_down(move |_, window, cx| {
            if !disabled && (always || style(cx).press_moves_focus) {
                focus.focus(window, cx);
            }
            window.prevent_default();
        })
    }

    /// For one that has the ring around a part of it.
    pub(crate) fn take_ring(&mut self) -> Vec<Div> {
        std::mem::take(&mut self.ring)
    }

    /// Puts the ring around `control`, which is `relative`.
    pub(crate) fn around(self, control: impl ParentElement + IntoElement) -> Around {
        Around::guarding(control.children(self.ring))
    }
}
