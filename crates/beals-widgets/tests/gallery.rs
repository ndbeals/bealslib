//! Draws the gallery example in every look, headless, so that it can't rot.
#![cfg(not(target_os = "macos"))]

#[path = "../examples/widget-gallery/page/mod.rs"]
mod page;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use beals_widgets::{close_dialogs, dialog_is_open};
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, Hsla, TestAppContext, Window,
    WindowBounds, WindowOptions, point, px, rgb, size,
};
use page::Page;

fn part(id: &'static str, name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(id.into()), name.into())
}

fn update<R>(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    act: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    let result = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        act(window, cx)
    });
    cx.run_until_parked();
    result.expect("the window is open")
}

#[gpui_kit::test]
fn every_section_in_every_look(cx: &mut TestAppContext) {
    let opened = Rc::new(RefCell::new(None));
    cx.update(|cx| {
        gpui_kit::init(cx);
        page::init(cx);
        let options = WindowOptions {
            // Tall enough for all of it: what is scrolled away can't be clicked.
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1100.), px(4000.)),
            ))),
            ..WindowOptions::default()
        };
        let task = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Page::new(&["tavo"], window, cx))
        });
        let opened = opened.clone();
        cx.spawn(async move |_| *opened.borrow_mut() = task.await.ok())
            .detach();
    });
    cx.run_until_parked();
    let window = opened.take().expect("the window opened").0;
    update(window, cx, |window, _| window.activate_window());

    let plain = cx.update(|cx| cx.theme().colors.background);
    let looks: [(_, _, Hsla); 3] = [
        ("tavo", "own button", rgb(0x1a1b26).into()),
        ("PCPanel-rs", "own button", rgb(0x0b0c0f).into()),
        ("Plain", "menu button", plain),
    ];
    for (look, menu, fill) in looks {
        update(window, cx, |window, cx| {
            window.click(part("look", look), cx)
        });
        update(window, cx, |window, _| {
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
            update(window, cx, |window, cx| window.click(control, cx));
        }
        let painted =
            |cx: &mut TestAppContext| update(window, cx, |window, _| window.painted_quads().len());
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
            update(window, cx, |window, cx| match opener {
                "area" => window.right_click(opener, cx),
                _ => window.click(opener, cx),
            });
            // Not always more: what lies under it is left out.
            assert_ne!(painted(cx), before, "{look}: {opener} opens");
            update(window, cx, |window, cx| window.press("escape", cx));
        }
        update(window, cx, |window, cx| window.click("default notice", cx));
        update(window, cx, |window, cx| window.click("danger dialog", cx));
        update(window, cx, |window, cx| {
            assert!(!window.notifications(cx).is_empty(), "{look}");
            assert!(dialog_is_open(window, cx), "{look}");
            window.clear_notifications(cx);
            close_dialogs(window, cx);
        });
    }
}
