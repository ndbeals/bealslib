//! Popovers.

use std::cell::Cell;
use std::rc::Rc;

use beals_widgets::{Button, Popover, Side, Style};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, ElementId, InteractiveElement, ParentElement, Pixels, Styled, TestAppContext,
    TestSupportExt, div, point, px, size,
};

use super::{Bench, Log, color, fill, open, pcpanel, tavo};

fn popover() -> Popover {
    Popover::new("popover")
        .trigger(Button::new("open").label("Open"))
        .content(|_, _| {
            div()
                .id("content")
                .test_support()
                .size(px(50.))
                .child(Button::new("inside").label("In"))
        })
}

fn shows(bench: &Bench, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
    bench.update(cx, |window, _| window.try_find(id).is_some())
}

fn bounds(bench: &Bench, id: impl Into<ElementId>, cx: &mut TestAppContext) -> Bounds<Pixels> {
    bench.update(cx, |window, _| window.find(id).bounds())
}

#[gpui_kit::test]
fn both_apps_popovers(cx: &mut TestAppContext) {
    // The style, the gap (tavo's 3.5 lands on a whole pixel), the padding with the border, and the colours.
    let looks = [
        (tavo::style(), 4., 1., 0x1a1b26ff, 0x3d4462ff),
        (pcpanel::style(), 6., 7., 0x16181dff, 0x2a2e37ff),
    ];
    for (style, gap, inset, inside, edge) in looks {
        let bench = open(style, popover, cx);
        bench.update(cx, |window, cx| window.click("open", cx));
        let (trigger, content) = (bounds(&bench, "open", cx), bounds(&bench, "content", cx));
        let corner = trigger.bottom_left() + point(px(inset), px(gap + inset));
        assert_eq!(content.origin, corner);
        let surface = Bounds::new(
            corner - point(px(inset), px(inset)),
            content.size + size(px(2. * inset), px(2. * inset)),
        );
        let quads = bench.painted(surface, cx);
        assert!(
            quads
                .iter()
                .any(|quad| Some(quad.background) == fill(inside))
        );
        assert!(quads.iter().any(|quad| quad.border_color == color(edge)));
    }
}

#[gpui_kit::test]
fn a_popover_closes_and_gives_the_focus_back(cx: &mut TestAppContext) {
    let bench = open(Style::plain(&Theme::default()), popover, cx);
    let field = bench.field.clone();
    let has_focus =
        |cx: &mut TestAppContext| bench.update(cx, |window, _| field.is_focused(window));
    bench.update(cx, |window, cx| field.focus(window, cx));

    bench.update(cx, |window, cx| window.click("open", cx));
    assert!(shows(&bench, "content", cx));
    assert!(!has_focus(cx));
    // A click inside leaves it open.
    bench.update(cx, |window, cx| window.click("inside", cx));
    assert!(shows(&bench, "content", cx));
    bench.press("escape", cx);
    assert!(!shows(&bench, "content", cx));
    assert!(has_focus(cx));

    bench.update(cx, |window, cx| window.click("open", cx));
    bench.update(cx, |window, cx| window.click("field", cx));
    assert!(!shows(&bench, "content", cx));

    // On its trigger it closes, and doesn't open again.
    for open in [true, false] {
        bench.update(cx, |window, cx| window.click("open", cx));
        assert_eq!(shows(&bench, "content", cx), open);
    }
    // By the keyboard.
    bench.update(cx, |window, cx| field.focus(window, cx));
    bench.press("tab", cx);
    bench.press("enter", cx);
    assert!(shows(&bench, "content", cx));
}

#[gpui_kit::test]
fn an_app_can_keep_what_is_open(cx: &mut TestAppContext) {
    let (log, is_open) = (Log::default(), Rc::new(Cell::new(false)));
    let build = {
        let (log, is_open) = (log.clone(), is_open.clone());
        move || {
            let (log, set) = (log.clone(), is_open.clone());
            popover()
                .open(is_open.get())
                .side(Side::Above)
                .at_end()
                .on_open_change(move |open, window, _| {
                    log.borrow_mut().push(open.to_string());
                    set.set(open);
                    window.refresh();
                })
        }
    };
    let bench = open(
        tavo::style(),
        move || div().mt(px(100.)).ml(px(100.)).child(build()),
        cx,
    );
    is_open.set(true);
    bench.update(cx, |window, _| window.refresh());
    let (trigger, content) = (bounds(&bench, "open", cx), bounds(&bench, "content", cx));
    assert_eq!(content.bottom(), trigger.top() - px(5.));
    assert_eq!(content.right(), trigger.right() - px(1.));
    bench.press("escape", cx);
    assert!(!shows(&bench, "content", cx));
    bench.update(cx, |window, cx| window.click("open", cx));
    assert!(shows(&bench, "content", cx));
    assert_eq!(*log.borrow(), ["false", "true"]);
}

#[gpui_kit::test]
fn a_disabled_trigger_opens_nothing(cx: &mut TestAppContext) {
    let build = || {
        Popover::new("popover")
            .trigger(Button::new("open").label("Open").disabled(true))
            .content(|_, _| div().id("content").test_support().size(px(50.)))
    };
    let bench = open(tavo::style(), build, cx);
    bench.update(cx, |window, cx| window.click("open", cx));
    assert!(!shows(&bench, "content", cx));
}

#[gpui_kit::test]
fn a_press_outside_only_closes_it_in_pcpanel(cx: &mut TestAppContext) {
    for (style, clicks) in [(tavo::style(), 1), (pcpanel::style(), 0)] {
        let clicked = Rc::new(Cell::new(0));
        let count = clicked.clone();
        let build = move || {
            let count = count.clone();
            let other = Button::new("other").label("Other");
            let other = other.on_click(move |_, _, _| count.set(count.get() + 1));
            div().flex().gap(px(100.)).child(popover()).child(other)
        };
        let bench = open(style, build, cx);
        let click = |id: &'static str, cx: &mut TestAppContext| {
            bench.update(cx, |window, cx| window.click(id, cx));
        };
        click("open", cx);
        click("inside", cx);
        assert!(shows(&bench, "content", cx));
        click("other", cx);
        assert!(!shows(&bench, "content", cx));
        assert_eq!(clicked.get(), clicks);
        click("other", cx);
        assert_eq!(clicked.get(), clicks + 1);
        // On its trigger it closes, and doesn't open again.
        for open in [true, false] {
            click("open", cx);
            assert_eq!(shows(&bench, "content", cx), open);
        }
    }
}
