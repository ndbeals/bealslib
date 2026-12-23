//! Text fields.

use beals_widgets::{Input, Kind, NumberField, Style, TextArea};
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Entity, Focusable, InteractiveElement, ParentElement, Styled, TestAppContext,
    TestSupportExt, div, px,
};

use crate::{Bench, open, pcpanel, tavo};

#[gpui_kit::test]
fn text_fields_have_the_apps_boxes(cx: &mut TestAppContext) {
    // The kinds and how high they are, the fill, and the border with the focus.
    let cases = [
        (
            tavo::style(),
            [
                (Kind::DEFAULT, 28., 0x1a1b26ff),
                (tavo::SUNKEN, 28., 0x161720ff),
            ],
            0x7aa2f7ff,
        ),
        (
            pcpanel::style(),
            [
                (Kind::DEFAULT, 34., 0x0e0f12ff),
                (pcpanel::MONO, 34., 0x0e0f12ff),
            ],
            0xffb02066,
        ),
    ];
    for (style, kinds, focused) in cases {
        let (bench, states) = fields(
            style,
            move |states| {
                let [(first, ..), (second, ..)] = kinds;
                let inputs = [first, second].into_iter().zip(states).enumerate();
                let inputs = inputs.map(|(at, (kind, state))| {
                    let around = div().id(["first", "second"][at]).test_support();
                    around.w(px(200.)).child(Input::new(state).kind(kind))
                });
                div().children(inputs)
            },
            cx,
        );
        for ((_, height, back), id) in kinds.into_iter().zip(["first", "second"]) {
            assert_eq!(bench.size(id, cx), (200., height), "{id}");
            assert_eq!(bench.boxed(id, cx).0, back, "{id}");
        }
        bench.update(cx, |window, cx| window.click("first", cx));
        bench.update(cx, |window, cx| {
            assert!(states[0].focus_handle(cx).is_focused(window));
        });
        assert_eq!(bench.boxed("first", cx).1, focused);
    }
}

fn fields(
    style: Style,
    build: impl Fn(&[Entity<InputState>; 2]) -> gpui_kit::Div + 'static,
    cx: &mut TestAppContext,
) -> (Bench, [Entity<InputState>; 2]) {
    let states = std::rc::Rc::new(std::cell::RefCell::new(None));
    let made = states.clone();
    let build = move || match &*made.borrow() {
        Some(states) => build(states),
        None => div(),
    };
    let bench = open(style, build, cx);
    let new = bench.update(cx, |window, cx| {
        [(); 2].map(|()| cx.new(|cx| InputState::new(window, cx)))
    });
    *states.borrow_mut() = Some(new.clone());
    bench.update(cx, |window, _| window.refresh());
    (bench, new)
}

#[gpui_kit::test]
fn labelled_and_number_fields(cx: &mut TestAppContext) {
    let build = |states: &[Entity<InputState>; 2]| {
        let labelled = Input::new(&states[0]).kind(pcpanel::FIELD).label("Port");
        div().child(div().id("box").test_support().w(px(200.)).child(labelled))
    };
    let (bench, _) = fields(pcpanel::style(), build, cx);
    assert_eq!(bench.boxed("box", cx), (0x0e0f12ff, 0x2a2e37ff));

    let build = |states: &[Entity<InputState>; 2]| {
        let number = NumberField::new(&states[0]).unit("DPI").right();
        div().child(div().id("box").test_support().w(px(200.)).child(number))
    };
    let (bench, _) = fields(tavo::style(), build, cx);
    assert_eq!(bench.size("box", cx), (200., 28.));
}

/// The box of the app's text field, though neither app has several lines.
#[gpui_kit::test]
fn several_lines_have_the_same_box(cx: &mut TestAppContext) {
    let looks = [
        (tavo::style(), 0x1a1b26ff, 0x292e42ff, 0x7aa2f7ff),
        (pcpanel::style(), 0x0e0f12ff, 0x2a2e37ff, 0xffb02066),
    ];
    for (style, fill, border, focused) in looks {
        let state = std::rc::Rc::new(std::cell::RefCell::new(None));
        let made = state.clone();
        let build = move || {
            let area = made.borrow().as_ref().map(TextArea::new);
            let around = div().id("lines").test_support().w(px(200.));
            div().child(around.children(area))
        };
        let bench = open(style, build, cx);
        bench.update(cx, |window, cx| {
            let lines = cx.new(|cx| TextareaState::new(window, cx).rows(3));
            *state.borrow_mut() = Some(lines);
            window.refresh();
        });
        assert_eq!(bench.boxed("lines", cx), (fill, border));
        bench.update(cx, |window, cx| window.click("lines", cx));
        assert_eq!(bench.boxed("lines", cx), (fill, focused));
    }
}
