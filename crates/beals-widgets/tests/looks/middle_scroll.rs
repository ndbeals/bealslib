//! Scrolling with the middle button.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use beals_widgets::{Style, with_middle_scroll};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, PlatformInput, RenderOnce, ScrollHandle,
    StatefulInteractiveElement, Styled, TestAppContext, TestSupportExt, Window, div, point, px,
};

use crate::{Bench, open};

#[derive(IntoElement)]
struct Area {
    scroll: ScrollHandle,
    height: f32,
    clicks: Rc<Cell<u32>>,
}

impl RenderOnce for Area {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let clicks = self.clicks;
        let content = div().id("content").w_full().h(px(self.height)).flex_none();
        let content = content.on_click(move |_, _, _| clicks.set(clicks.get() + 1));
        let area = div().id("area").test_support().w(px(200.)).h(px(200.));
        let area = area.flex().flex_col().gap(px(28.)).p(px(24.));
        with_middle_scroll(area.child(content), &self.scroll, window, cx)
    }
}

struct Scene {
    bench: Bench,
    scroll: ScrollHandle,
    clicks: Rc<Cell<u32>>,
}

impl Scene {
    fn new(height: f32, cx: &mut TestAppContext) -> Scene {
        let (scroll, clicks) = (ScrollHandle::new(), Rc::new(Cell::new(0)));
        let (shown, counted) = (scroll.clone(), clicks.clone());
        let build = move || Area {
            scroll: shown.clone(),
            height,
            clicks: counted.clone(),
        };
        let bench = open(Style::plain(&Theme::default()), build, cx);
        Scene {
            bench,
            scroll,
            clicks,
        }
    }

    /// The button at a height in the area. It goes down, or up.
    fn button(&self, button: MouseButton, y: f32, is_down: bool, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, cx| {
            let position = window.find("area").bounds().origin + point(px(100.), px(y));
            let click_count = 1;
            let event = match is_down {
                true => PlatformInput::MouseDown(MouseDownEvent {
                    button,
                    position,
                    click_count,
                    ..MouseDownEvent::default()
                }),
                false => PlatformInput::MouseUp(MouseUpEvent {
                    button,
                    position,
                    click_count,
                    ..MouseUpEvent::default()
                }),
            };
            window.dispatch_event(event, cx);
        });
    }

    fn click(&self, button: MouseButton, y: f32, cx: &mut TestAppContext) {
        self.button(button, y, true, cx);
        self.button(button, y, false, cx);
    }

    fn move_to(&self, y: f32, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, cx| {
            let position = window.find("area").bounds().origin + point(px(100.), px(y));
            let event = MouseMoveEvent {
                position,
                ..MouseMoveEvent::default()
            };
            window.dispatch_event(PlatformInput::MouseMove(event), cx);
        });
    }

    /// How far it scrolls in a tenth of a second.
    fn moved(&self, cx: &mut TestAppContext) -> f32 {
        let at = |cx: &mut TestAppContext| {
            self.bench
                .update(cx, |_, _| f32::from(self.scroll.offset().y))
        };
        let before = at(cx);
        for _ in 0..5 {
            cx.executor().advance_clock(Duration::from_millis(20));
            self.bench
                .update(cx, |window, cx| window.simulate_next_frame(cx));
        }
        before - at(cx)
    }
}

#[gpui_kit::test]
fn a_middle_click_scrolls_until_the_next_click(cx: &mut TestAppContext) {
    let scene = Scene::new(2000., cx);
    scene.click(MouseButton::Middle, 100., cx);
    scene.move_to(105., cx);
    assert_eq!(scene.moved(cx), 0., "near the start it rests");
    scene.move_to(150., cx);
    let slow = scene.moved(cx);
    scene.move_to(190., cx);
    let fast = scene.moved(cx);
    assert!(0. < slow && slow < fast, "{slow} {fast}");
    scene.move_to(10., cx);
    assert!(scene.moved(cx) < 0., "up");
    // The click that ends it is no click on what is there.
    scene.click(MouseButton::Left, 10., cx);
    assert_eq!((scene.moved(cx), scene.clicks.get()), (0., 0));
    scene.click(MouseButton::Left, 10., cx);
    assert_eq!(scene.clicks.get(), 1);
}

#[gpui_kit::test]
fn a_held_button_scrolls_until_it_is_let_go(cx: &mut TestAppContext) {
    let scene = Scene::new(2000., cx);
    scene.button(MouseButton::Middle, 100., true, cx);
    // Outside of the area too.
    scene.move_to(300., cx);
    assert!(scene.moved(cx) > 0.);
    scene.button(MouseButton::Middle, 300., false, cx);
    assert_eq!(scene.moved(cx), 0.);
}

#[gpui_kit::test]
fn it_ends_at_a_key_and_stays_in_the_area(cx: &mut TestAppContext) {
    // With the padding, 30 more than fit.
    let scene = Scene::new(182., cx);
    scene.click(MouseButton::Middle, 100., cx);
    scene.move_to(190., cx);
    scene.moved(cx);
    let end = scene.bench.update(cx, |_, _| scene.scroll.offset().y);
    assert_eq!(end, px(-30.));
    scene.move_to(10., cx);
    scene.bench.press("escape", cx);
    assert_eq!(scene.moved(cx), 0.);
}

#[gpui_kit::test]
fn what_fits_does_not_scroll(cx: &mut TestAppContext) {
    let scene = Scene::new(100., cx);
    scene.click(MouseButton::Middle, 50., cx);
    // Nothing began, so this click counts.
    scene.click(MouseButton::Left, 50., cx);
    assert_eq!(scene.clicks.get(), 1);
}
