//! What a widget needs around an element, without a box of its own in the layout.

use std::panic::Location;

use gpui_kit::base::{POPUP_PRIORITY, layer_priority};
use gpui_kit::*;

use crate::press;

type OnRight = Box<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

pub(crate) struct Around {
    child: AnyElement,
    covers: bool,
    guards: bool,
    on_right: Option<OnRight>,
}

impl Around {
    /// Covers the window, over `child` and under the popup that it opened.
    pub(crate) fn covering(child: impl IntoElement) -> Self {
        Around {
            child: child.into_any_element(),
            covers: true,
            guards: false,
            on_right: None,
        }
    }

    /// Keeps the repeats of a key that went down elsewhere from `child`: see [`press`].
    pub(crate) fn guarding(child: impl IntoElement) -> Self {
        Around {
            child: child.into_any_element(),
            covers: false,
            guards: true,
            on_right: None,
        }
    }

    /// Takes a right click in `child`, after its own handlers. Those around it don't get it.
    pub(crate) fn on_right(
        child: impl IntoElement,
        handler: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        Around {
            child: child.into_any_element(),
            covers: false,
            guards: false,
            on_right: Some(Box::new(handler)),
        }
    }
}

impl Element for Around {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Option<AnyElement>);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.child.prepaint(window, cx);
        let cover = self.covers.then(|| {
            let Size { width, height } = window.viewport_size();
            let cover = div().w(width).h(height).occlude();
            let cover = anchored().position(Point::default()).child(cover);
            // As high as the popup, which comes after it.
            let priority = layer_priority(POPUP_PRIORITY);
            let mut cover = deferred(cover).with_priority(priority).into_any_element();
            cover.prepaint_as_root(Point::default(), AvailableSpace::min_size(), window, cx);
            cover
        });
        (window.insert_hitbox(bounds, HitboxBehavior::Normal), cover)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        (hitbox, cover): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(handler) = self.on_right.take() {
            let hitbox = hitbox.clone();
            // Before the child's own, as the last one gets a press first.
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                let right = phase.bubble() && event.button == MouseButton::Right;
                if right && hitbox.is_hovered(window) {
                    cx.stop_propagation();
                    handler(event.position, window, cx);
                }
            });
        }
        if self.guards {
            press::guard(window, cx);
        }
        self.child.paint(window, cx);
        if let Some(cover) = cover {
            cover.paint(window, cx);
        }
    }
}
