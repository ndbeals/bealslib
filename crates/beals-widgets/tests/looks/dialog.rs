//! Dialogs.

use std::rc::Rc;

use beals_widgets::{Confirm, Dialog, Entry, Select, close_dialogs, open_dialog};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    InteractiveElement, PlatformInput, ScrollDelta, ScrollEvent, Styled, TestAppContext,
    TestSupportExt, div, point, px,
};

use crate::{Log, hex, open, pcpanel, tavo};

#[gpui_kit::test]
fn dialogs_have_the_apps_cards(cx: &mut TestAppContext) {
    // How wide, how high with a body of 20 besides its button, the fill, the border and the scrim.
    let cases = [
        // 14, a title of 20, 8, the body, 16, then a line, 12, the button, 12, and the border.
        (
            tavo::style(),
            460.,
            105.,
            0x1a1b26ff,
            0x3d4462ff,
            0x00000080,
        ),
        (
            pcpanel::style(),
            360.,
            97.5,
            0x16181dff,
            0x2a2e37ff,
            0x0000008c,
        ),
    ];
    for (style, width, height, fill, border, scrim) in cases {
        let bench = open(style, div, cx);
        let mut dialog = Dialog::new("Delete?", |_, _| div().h(px(20.)));
        dialog.confirm = Some(Confirm::new("Delete"));
        bench.update(cx, |window, cx| {
            open_dialog(dialog, window, cx).detach();
        });
        bench.settle(cx);
        let card = bench.size("dialog-card", cx);
        assert_eq!(card.0, width);
        let button = bench.size("dialog-confirm", cx).1;
        assert_eq!(bench.size("dialog-cancel", cx).1, button);
        assert!((card.1 - height - button).abs() < 0.6, "{card:?} {button}");
        assert_eq!(bench.boxed("dialog-card", cx), (fill, border));
        let quads = bench.update(cx, |window, _| window.painted_quads());
        let mut fills = quads.iter().filter_map(|quad| quad.background.as_solid());
        assert!(fills.any(|is| hex(is) == scrim));
    }
}

#[gpui_kit::test]
fn enter_in_an_open_select_is_not_the_dialogs(cx: &mut TestAppContext) {
    let log = Log::default();
    let (picked, answered) = (log.clone(), log.clone());
    let bench = open(tavo::style(), div, cx);
    let mut dialog = Dialog::new("New profile", move |_, _| {
        let to = picked.clone();
        let entries = [Entry::new("a", "A"), Entry::new("b", "B")];
        let select = Select::new("pick", entries, Some("a"));
        select.on_change(move |value, _, _| to.borrow_mut().push(value.to_owned()))
    });
    dialog.confirm = Some(Confirm::new("Create"));
    bench.update(cx, |window, cx| {
        let answer = open_dialog(dialog, window, cx);
        cx.spawn(async move |_| {
            let answer = answer.await;
            answered.borrow_mut().push(answer.to_string());
        })
        .detach();
    });
    bench.settle(cx);
    bench.update(cx, |window, cx| window.click("pick", cx));
    bench.settle(cx);
    bench.press("down", cx);
    bench.press("enter", cx);
    assert_eq!(*log.borrow(), ["b"]);
    bench.settle(cx);
    // Closed, it is a button again: Enter opens it.
    bench.press("enter", cx);
    assert_eq!(*log.borrow(), ["b"]);
}

#[gpui_kit::test]
fn pcpanels_confirm_is_narrower_than_its_dialog(cx: &mut TestAppContext) {
    let bench = open(pcpanel::style(), div, cx);
    let text = || div().id("text").test_support().w_full().h(px(20.));
    let mut dialog = Dialog::new("Delete?", move |_, _| text());
    dialog.confirm = Some(Confirm::new("Delete"));
    dialog.look = Some(Rc::new(pcpanel::narrow_dialog));
    bench.update(cx, |window, cx| {
        open_dialog(dialog, window, cx).detach();
    });
    bench.settle(cx);
    assert_eq!(bench.size("text", cx).0, 280.);
    bench.update(cx, |window, _| {
        // Only the text is: the buttons end at the card's 18 of padding, and its border.
        let right = window.find("dialog-card").bounds().right();
        assert_eq!(
            window.find("dialog-confirm").bounds().right(),
            right - px(19.)
        );
    });
}

#[gpui_kit::test]
fn a_list_in_a_dialog_goes_as_the_dialog_closes(cx: &mut TestAppContext) {
    for way in ["handle", "all", "confirm"] {
        let log = Log::default();
        let bench = open(tavo::style(), div, cx);
        let to = log.clone();
        let mut dialog = Dialog::new("New profile", move |_, _| {
            let to = to.clone();
            let select = Select::new("pick", [Entry::new("a", "A")], Some("a"));
            select.on_open_change(move |open, _, _| to.borrow_mut().push(open.to_string()))
        });
        dialog.confirm = Some(Confirm::new("Create"));
        let handle = dialog.handle.clone();
        bench.update(cx, |window, cx| {
            open_dialog(dialog, window, cx).detach();
        });
        bench.settle(cx);
        bench.update(cx, |window, cx| window.click("pick", cx));
        let list =
            || gpui_kit::ElementId::NamedChild(std::sync::Arc::new("pick".into()), "list".into());
        assert!(bench.update(cx, |window, _| window.try_find(list()).is_some()));
        match way {
            "handle" => bench.update(cx, |window, cx| handle.close(window, cx)),
            "all" => bench.update(cx, close_dialogs),
            _ => bench.update(cx, |window, cx| window.click("dialog-confirm", cx)),
        }
        // The dialog itself is still on its way out.
        assert!(bench.update(cx, |window, _| window.try_find("dialog-card").is_some()));
        assert!(
            bench.update(cx, |window, _| window.try_find(list()).is_none()),
            "{way}"
        );
        bench.settle(cx);
        assert_eq!(log.take(), ["true", "false"], "{way}");
    }
}

#[gpui_kit::test]
fn a_dialog_leaves_the_scroll_of_the_one_below(cx: &mut TestAppContext) {
    let bench = open(tavo::style(), div, cx);
    let show = |dialog, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| open_dialog(dialog, window, cx).detach());
        bench.settle(cx);
    };
    let tall = |_: &mut _, _: &mut _| div().id("tall").test_support().h(px(3000.));
    show(Dialog::new("Long", tall), cx);
    let top = |cx: &mut TestAppContext| bench.update(cx, |w, _| w.find("tall").bounds().top());
    let at_first = top(cx);
    bench.hover("dialog-card", cx);
    bench.update(cx, |window, cx| {
        let wheel = ScrollEvent {
            position: window.mouse_position(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
            ..ScrollEvent::default()
        };
        window.dispatch_event(PlatformInput::Scroll(wheel), cx);
    });
    bench.settle(cx);
    let scrolled = top(cx);
    assert!(scrolled < at_first);
    show(Dialog::new("Short", |_, _| div()), cx);
    assert_eq!(top(cx), scrolled);
}
