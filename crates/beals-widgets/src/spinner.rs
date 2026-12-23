//! What turns while something is going on.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};
use std::time::Duration;

use gpui_kit::component::{Icon, Sizable, spinner::Spinner as KitSpinner};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt, App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, Pixels, Point, RenderOnce, SharedString, Styled, Window, canvas, div, point,
};

use crate::style;

#[derive(Clone, Debug, PartialEq)]
pub struct SpinnerLook {
    pub size: Pixels,
    pub draw: SpinnerDraw,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpinnerDraw {
    /// A quarter arc going round on a ring.
    Ring {
        width: Pixels,
        track: Hsla,
        arc: Hsla,
    },
    /// The icon at `path` turning, in the text's colour if it has none.
    Icon {
        path: SharedString,
        color: Option<Hsla>,
    },
}

/// Turns, unless the kit's reduced motion is on.
#[derive(IntoElement)]
pub struct Spinner {
    id: ElementId,
    size: Option<Pixels>,
    look: Option<SpinnerLook>,
}

impl Spinner {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Spinner {
            id: id.into(),
            size: None,
            look: None,
        }
    }

    #[must_use]
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    /// This one only.
    #[must_use]
    pub fn look(mut self, look: SpinnerLook) -> Self {
        self.look = Some(look);
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = self.look.unwrap_or_else(|| style(cx).spinner.clone());
        let size = self.size.unwrap_or(look.size);
        let frame = div().id(self.id).flex_none().size(size);
        match look.draw {
            SpinnerDraw::Icon { path, color } => frame.child(
                KitSpinner::new()
                    .icon(Icon::empty().path(path))
                    .with_size(size)
                    .when_some(color, |spinner, color| spinner.color(color)),
            ),
            SpinnerDraw::Ring { width, track, arc } => frame.child(div().with_animation(
                "turn",
                Animation::new(Duration::from_millis(800)).repeat(),
                move |turn, at| turn.child(ring(size, width, [track, arc], at * TAU)),
            )),
        }
    }
}

fn ring(size: Pixels, width: Pixels, [track, arc]: [Hsla; 2], angle: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let radius = (size - width) / 2.;
            let centre = bounds.center();
            stroke(window, centre, radius, 0., TAU, width, track);
            // The quarter starts centred on 12 o'clock.
            let from = angle - FRAC_PI_2 - FRAC_PI_4;
            stroke(window, centre, radius, from, FRAC_PI_2, width, arc);
        },
    )
    .size(size)
}

fn stroke(
    window: &mut Window,
    centre: Point<Pixels>,
    radius: Pixels,
    from: f32,
    sweep: f32,
    width: Pixels,
    color: Hsla,
) {
    let at = |angle: f32| {
        point(
            centre.x + radius * angle.cos(),
            centre.y + radius * angle.sin(),
        )
    };
    let radii = point(radius, radius);
    let mut path = PathBuilder::stroke(width);
    path.move_to(at(from));
    if sweep >= TAU {
        // One arc back to where it starts is none.
        path.arc_to(radii, Pixels::ZERO, false, true, at(from + PI));
        path.arc_to(radii, Pixels::ZERO, false, true, at(from));
    } else {
        path.arc_to(radii, Pixels::ZERO, sweep > PI, true, at(from + sweep));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
