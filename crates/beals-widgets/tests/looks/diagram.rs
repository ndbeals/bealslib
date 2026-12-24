//! Diagrams.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use beals_widgets::{Diagram, DiagramBox, Style};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, ElementId, Modifiers, ParentElement, Pixels, PlatformInput, ScrollDelta, ScrollEvent,
    SharedString, Styled, TestAppContext, div, point, px, red,
};

use crate::{Bench, open};

type Said = Rc<RefCell<Vec<Option<SharedString>>>>;

fn node(key: &'static str, inputs: Vec<DiagramBox>) -> DiagramBox {
    DiagramBox {
        key: key.into(),
        title: key.into(),
        mark: None,
        color: red(),
        mono: false,
        inputs: inputs.into_iter().map(|input| ("".into(), input)).collect(),
    }
}

fn diagram(cx: &mut TestAppContext) -> (Bench, Said) {
    let said = Said::default();
    let says = said.clone();
    let build = move || {
        let root = node("and", vec![node("a", vec![]), node("b", vec![])]);
        let says = says.clone();
        let diagram = Diagram::new("diagram", Some(root));
        let diagram = diagram.on_select(move |key, _, _| says.borrow_mut().push(key));
        div().w(px(600.)).h(px(300.)).child(diagram)
    };
    (open(Style::plain(&Theme::default()), build, cx), said)
}

fn at(key: &'static str, bench: &Bench, cx: &mut TestAppContext) -> Bounds<Pixels> {
    let id = ElementId::NamedChild(Arc::new("diagram".into()), key.into());
    bench.update(cx, |window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn a_press_chooses_a_box_or_none(cx: &mut TestAppContext) {
    let (bench, said) = diagram(cx);
    let id = ElementId::NamedChild(Arc::new("diagram".into()), "b".into());
    bench.update(cx, |window, cx| window.click(id, cx));
    bench.update(cx, |window, cx| {
        window.click_at("diagram", point(px(5.), px(290.)), cx);
    });
    assert_eq!(*said.borrow(), [Some("b".into()), None]);
}

#[gpui_kit::test]
fn a_drag_of_the_background_moves_all(cx: &mut TestAppContext) {
    let (bench, _) = diagram(cx);
    let (a, and) = (at("a", &bench, cx), at("and", &bench, cx));
    assert!(a.right() < and.left());
    let from = bench.update(cx, |window, _| window.find("diagram").bounds().origin);
    let from = from + point(px(5.), px(200.));
    let by = point(px(40.), px(-20.));
    bench.drag(from, from + by, cx);
    assert_eq!(at("a", &bench, cx).origin, a.origin + by);
    assert_eq!(at("and", &bench, cx).origin, and.origin + by);
}

#[gpui_kit::test]
fn the_wheel_zooms_with_ctrl_to_where_the_pointer_is(cx: &mut TestAppContext) {
    let (bench, _) = diagram(cx);
    let before = at("b", &bench, cx);
    let scroll = ScrollEvent {
        position: before.origin,
        delta: ScrollDelta::Pixels(point(px(0.), px(100.))),
        modifiers: cx.update(|cx| Modifiers::secondary_key(cx)),
        ..ScrollEvent::default()
    };
    bench.update(cx, |window, cx| {
        window.dispatch_event(PlatformInput::Scroll(scroll), cx);
    });
    let after = at("b", &bench, cx);
    assert_eq!(after.origin, before.origin);
    assert_eq!(after.size.width, before.size.width * 1.5);
}
