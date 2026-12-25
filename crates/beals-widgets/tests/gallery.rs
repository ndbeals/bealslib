//! Draws the gallery example in every look, headless, so that it can't rot.
#![cfg(not(target_os = "macos"))]

#[path = "../examples/widget-gallery/page/mod.rs"]
mod page;

use std::sync::Arc;

use beals_gui::testing::TestWindow;
use beals_widgets::{close_dialogs, dialog_is_open};
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, ElementId, Entity, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    PlatformInput, TestAppContext, point, px, rgb, size,
};
use page::Page;

fn part(id: &'static str, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(id.into()), name.into())
}

fn open(cx: &mut TestAppContext) -> (TestWindow, Entity<Page>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        page::init(cx);
    });
    // Tall enough for all of it: what is scrolled away can't be clicked.
    TestWindow::open(size(px(1100.), px(4000.)), cx, |window, cx| {
        cx.new(|cx| Page::new(&["tavo"], window, cx))
    })
}

#[gpui_kit::test]
fn the_slider_can_be_dragged(cx: &mut TestAppContext) {
    let (window, page) = open(cx);
    let slider = window.update(cx, |window, _| window.find("slider").bounds());
    let value = |cx: &mut TestAppContext| {
        let slider = page.read_with(cx, |page, _| page.fields.slider.clone());
        slider.read_with(cx, |state, _| state.value().end())
    };
    let at = |x| slider.origin + point(px(x), slider.size.height / 2.);
    let (button, click_count) = (MouseButton::Left, 1);
    let to = |x| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: at(x),
            pressed_button: Some(button),
            ..MouseMoveEvent::default()
        })
    };
    let down = PlatformInput::MouseDown(MouseDownEvent {
        button,
        position: at(20.),
        click_count,
        ..MouseDownEvent::default()
    });
    let mut values = Vec::new();
    for event in [down, to(40.), to(80.)] {
        window.update(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
        values.push(value(cx));
    }
    // The first move only starts the drag.
    assert!(0. < values[0] && values[0] < values[2], "{values:?}");
}

#[gpui_kit::test]
fn every_section_in_every_look(cx: &mut TestAppContext) {
    let (window, _) = open(cx);

    let plain = cx.update(|cx| cx.theme().colors.background);
    let looks: [(_, _, Hsla); 3] = [
        ("tavo", "own button", rgb(0x1a1b26).into()),
        ("PCPanel-rs", "own button", rgb(0x0b0c0f).into()),
        ("Plain", "menu button", plain),
    ];
    for (look, menu, fill) in looks {
        window.update(cx, |window, cx| window.click(part("look", look), cx));
        window.update(cx, |window, _| {
            let quads = window.painted_quads();
            assert!(
                quads.iter().any(|quad| quad.background == fill.into()),
                "{look}"
            );
            // One of each section.
            for id in [
                "default Chosen",
                "default switch",
                "dead select",
                "dead picker",
            ] {
                assert!(window.try_find(id).is_some(), "{look}: {id}");
            }
        });
        for control in ["default Chosen", "default switch", "checkbox", "row switch"] {
            window.update(cx, |window, cx| window.click(control, cx));
        }
        let painted =
            |cx: &mut TestAppContext| window.update(cx, |window, _| window.painted_quads().len());
        for opener in [
            "popover button",
            "above button",
            "default select",
            "rich select",
            "long select",
            "menu button",
            menu,
            "area",
            "colour picker",
            "full picker",
        ] {
            let before = painted(cx);
            window.update(cx, |window, cx| match opener {
                "area" => window.right_click(opener, cx),
                _ => window.click(opener, cx),
            });
            // Not always more: what lies under it is left out.
            assert_ne!(painted(cx), before, "{look}: {opener} opens");
            window.update(cx, |window, cx| window.press("escape", cx));
        }
        window.update(cx, |window, cx| window.click("default notice", cx));
        window.update(cx, |window, cx| window.click("danger dialog", cx));
        window.update(cx, |window, cx| {
            assert!(!window.notifications(cx).is_empty(), "{look}");
            assert!(dialog_is_open(window, cx), "{look}");
            window.clear_notifications(cx);
            close_dialogs(window, cx);
        });
    }
}
