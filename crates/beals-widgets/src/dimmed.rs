//! Inside a part of the window drawn at reduced strength. GPUI multiplies nested opacities, so the widgets there
//! leave off the opacity of their own disabled look, or it would count twice.

use std::cell::Cell;
use std::panic::Location;

use gpui_kit::*;

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

// A list builds its rows as it is prepainted, so all three passes are marked.
fn inside<R>(pass: impl FnOnce() -> R) -> R {
    let outer = INSIDE.replace(true);
    let result = pass();
    INSIDE.set(outer);
    result
}

/// Whether this is inside a [`Dimmed`], while it is laid out and drawn. For an app's own widgets.
#[must_use]
pub fn is_dimmed() -> bool {
    INSIDE.get()
}

/// Marks `content` as drawn at reduced strength: disabled widgets in it don't dim themselves again. The caller sets
/// the opacity; layout and drawing are `content`'s own.
pub struct Dimmed(AnyElement);

impl Dimmed {
    pub fn new(content: impl IntoElement) -> Self {
        Dimmed(content.into_any_element())
    }
}

impl Element for Dimmed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    // Widgets are built as they are laid out.
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (inside(|| self.0.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        inside(|| self.0.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        inside(|| self.0.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    // No glob: it would bring gpui's `test` in over the standard one.
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, RenderOnce, TestAppContext, Window, div,
    };

    use super::{Dimmed, is_dimmed};

    #[derive(gpui_kit::IntoElement)]
    struct Probe(Rc<RefCell<Vec<bool>>>);

    impl RenderOnce for Probe {
        fn render(self, _: &mut Window, _: &mut gpui_kit::App) -> impl IntoElement {
            self.0.borrow_mut().push(is_dimmed());
            div()
        }
    }

    struct Two(Rc<RefCell<Vec<bool>>>);

    impl Render for Two {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(Dimmed::new(div().child(Probe(self.0.clone()))))
                .child(Probe(self.0.clone()))
        }
    }

    #[gpui_kit::test]
    fn only_the_dimmed_part_loses_its_own_disabled_look(cx: &mut TestAppContext) {
        let seen = Rc::<RefCell<Vec<bool>>>::default();
        let probes = seen.clone();
        cx.add_window(move |_, _| Two(probes));
        cx.run_until_parked();
        assert_eq!(seen.borrow()[..2], [true, false]);
    }
}
