//! Menus.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use beals_widgets::{Button, Kind, Menu, MenuEntry, MenuItem, Style, with_context_menu};
use gpui_kit::component::{Icon, Theme};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, InteractiveElement, ParentElement, Styled, TestAppContext, TestSupportExt, div, px,
};

use super::{Bench, Log, fill, open, pcpanel, tavo};

fn row(label: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new("menu".into()), label.into())
}

/// Of the menu that the row "More" opens.
fn sub(label: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new(row("More")), label.into())
}

fn shows(bench: &Bench, id: ElementId, cx: &mut TestAppContext) -> bool {
    bench.update(cx, |window, _| window.try_find(id).is_some())
}

fn click(bench: &Bench, id: impl Into<ElementId>, cx: &mut TestAppContext) {
    bench.update(cx, |window, cx| window.click(id, cx));
}

fn right_click(bench: &Bench, id: &'static str, cx: &mut TestAppContext) {
    bench.update(cx, |window, cx| window.right_click(id, cx));
}

fn keys(bench: &Bench, keys: &str, cx: &mut TestAppContext) {
    for key in keys.split(' ') {
        bench.press(key, cx);
    }
}

fn entries(log: &Log) -> Vec<MenuEntry> {
    let item = |label: &'static str| {
        let log = log.clone();
        MenuItem::new(label, move |_, _| log.borrow_mut().push(label.into()))
    };
    vec![
        item("Copy").into(),
        item("Paste").off(true).into(),
        MenuEntry::Line,
        MenuEntry::sub(
            "More",
            vec![
                item("Blue").into(),
                item("Green").into(),
                MenuEntry::sub("Deep", vec![item("Deepest").into()]),
            ],
        ),
        item("Delete").kind(Kind::DANGER).into(),
    ]
}

fn menu(style: Style, cx: &mut TestAppContext) -> (Bench, Log) {
    let log = Log::default();
    let build = {
        let log = log.clone();
        move || {
            let log = log.clone();
            let button = Button::new("open").label("Open");
            Menu::new("menu", button, move |_| entries(&log))
        }
    };
    (open(style, build, cx), log)
}

fn plain() -> Style {
    Style::plain(&Theme::default())
}

#[gpui_kit::test]
fn tavos_menu(cx: &mut TestAppContext) {
    let (bench, _) = menu(tavo::style(), cx);
    click(&bench, "open", cx);
    let (width, height) = bench.size(row("Copy"), cx);
    // 112 with the padding of 3.5, or as wide as "Delete" needs.
    assert!((105. ..200.).contains(&width));
    assert!((height - 22.75).abs() < 0.5);
    bench.hover(row("Copy"), cx);
    assert_eq!(
        Some(bench.quad(row("Copy"), cx).background),
        fill(0x2c3045ff)
    );
}

#[gpui_kit::test]
fn pcpanels_menu(cx: &mut TestAppContext) {
    let log = Log::default();
    let build = move || {
        let log = log.clone();
        let icon = Icon::empty().path("icons/ellipsis-vertical.svg");
        let button = Button::icon_only("open", icon).kind(pcpanel::MORE);
        let menu = Menu::new("menu", button.name("More"), move |_| entries(&log));
        div().ml(px(300.)).child(menu.at_end())
    };
    let bench = open(pcpanel::style(), build, cx);
    assert_eq!(bench.size("open", cx), (26., 26.));
    click(&bench, "open", cx);
    // 188 without the padding and the border.
    assert_eq!(bench.size(row("Copy"), cx).0, 176.);
    bench.hover(row("Delete"), cx);
    assert_eq!(
        Some(bench.quad(row("Delete"), cx).background),
        fill(0x23262eff)
    );
    let right = |id: ElementId, cx: &mut TestAppContext| {
        bench.update(cx, |window, _| window.find(id).bounds().right())
    };
    assert_eq!(right(row("Copy"), cx) + px(6.), right("open".into(), cx));
}

#[gpui_kit::test]
fn an_item_runs_after_the_menu_closed(cx: &mut TestAppContext) {
    let (bench, log) = menu(plain(), cx);
    click(&bench, "open", cx);
    click(&bench, row("Paste"), cx);
    assert!(shows(&bench, row("Paste"), cx) && log.borrow().is_empty());
    click(&bench, row("Copy"), cx);
    assert_eq!(log.take(), ["Copy"]);
    assert!(!shows(&bench, row("Copy"), cx));
    click(&bench, "open", cx);
    click(&bench, "field", cx);
    assert!(!shows(&bench, row("Copy"), cx));
}

#[gpui_kit::test]
fn a_menu_in_a_menu_by_the_pointer(cx: &mut TestAppContext) {
    let (bench, log) = menu(plain(), cx);
    click(&bench, "open", cx);
    assert!(!shows(&bench, sub("Blue"), cx));
    bench.hover(row("More"), cx);
    assert!(shows(&bench, sub("Blue"), cx));
    bench.update(cx, |window, _| {
        let (row, first) = (window.find(row("More")), window.find(sub("Blue")));
        let (row, first) = (row.bounds(), first.bounds());
        // In line with it, and past the edge of the menu.
        assert!((row.top() - first.top()).abs() < px(1.));
        assert!(first.left() > row.right() + px(8.));
    });
    bench.hover(sub("Deep"), cx);
    let deepest = ElementId::NamedChild(Arc::new(sub("Deep")), "Deepest".into());
    assert!(shows(&bench, deepest.clone(), cx));
    // Another row closes them.
    bench.hover(row("Copy"), cx);
    assert!(!shows(&bench, sub("Blue"), cx));

    bench.hover(row("More"), cx);
    click(&bench, sub("Green"), cx);
    assert_eq!(log.take(), ["Green"]);
    assert!(!shows(&bench, row("Copy"), cx));
    // The deepest one too.
    click(&bench, "open", cx);
    bench.hover(row("More"), cx);
    bench.hover(sub("Deep"), cx);
    click(&bench, deepest, cx);
    assert_eq!(log.take(), ["Deepest"]);
    // A click outside closes all.
    click(&bench, "open", cx);
    bench.hover(row("More"), cx);
    click(&bench, "field", cx);
    assert!(!shows(&bench, row("Copy"), cx) && !shows(&bench, sub("Blue"), cx));
}

#[gpui_kit::test]
fn the_keys_of_a_menu(cx: &mut TestAppContext) {
    let (bench, log) = menu(plain(), cx);
    keys(&bench, "tab tab", cx);
    let focused = |cx: &mut TestAppContext| bench.update(cx, |window, cx| window.focused(cx));
    let button = focused(cx);
    keys(&bench, "enter", cx);
    assert!(shows(&bench, row("Copy"), cx));
    keys(&bench, "enter", cx);
    assert_eq!(log.take(), ["Copy"]);
    assert_eq!(focused(cx), button);
    // Past the one that is off and the line, into the next menu, and out again.
    keys(&bench, "enter down", cx);
    assert!(shows(&bench, sub("Blue"), cx));
    keys(&bench, "right down enter", cx);
    assert_eq!(log.take(), ["Green"]);
    keys(&bench, "enter down right left up enter", cx);
    assert_eq!(log.take(), ["Copy"]);
    keys(&bench, "enter end enter", cx);
    assert_eq!(log.take(), ["Delete"]);
    keys(&bench, "enter m right g space", cx);
    assert_eq!(log.take(), ["Green"]);
    keys(&bench, "enter down right escape", cx);
    assert!(!shows(&bench, row("Copy"), cx));
    assert_eq!(focused(cx), button);
    assert!(log.borrow().is_empty());
}

#[gpui_kit::test]
fn a_right_click_opens_the_innermost_menu(cx: &mut TestAppContext) {
    let (log, made) = (Log::default(), Rc::new(Cell::new(0)));
    let build = {
        let (log, made) = (log.clone(), made.clone());
        move || {
            let item = |label: &'static str| {
                let log = log.clone();
                move || {
                    let log = log.clone();
                    MenuItem::new(label, move |_, _| log.borrow_mut().push(label.into()))
                }
            };
            let (outer, inner, made) = (item("Outer"), item("Inner"), made.clone());
            let child = div().id("child").test_support().size(px(40.));
            let child = with_context_menu(child, move |_| {
                made.set(made.get() + 1);
                let more = MenuEntry::sub("More", vec![inner().into()]);
                vec![inner().into(), more]
            });
            let other = div().id("other").test_support().size(px(40.));
            let parent = div().id("parent").w(px(300.)).child(child).child(other);
            with_context_menu(parent, move |_| vec![outer().into()])
        }
    };
    let bench = open(plain(), build, cx);
    let of = |parent: &'static str, label: &'static str| {
        let menu = ElementId::NamedChild(Arc::new(parent.into()), "context-menu".into());
        ElementId::NamedChild(Arc::new(menu), label.into())
    };
    let (outer, inner) = (of("parent", "Outer"), of("child", "Inner"));
    assert_eq!(made.get(), 0);
    right_click(&bench, "child", cx);
    // Made once, when it opened.
    bench.update(cx, |window, _| window.refresh());
    assert_eq!(made.get(), 1);
    assert!(shows(&bench, inner.clone(), cx) && !shows(&bench, outer.clone(), cx));
    // At the pointer, with its padding.
    bench.update(cx, |window, _| {
        let at = window.find("child").bounds().center();
        let row = window.find(inner.clone()).bounds();
        assert_eq!((row.left(), row.top()), (at.x + px(4.), at.y + px(4.)));
    });
    click(&bench, inner.clone(), cx);
    assert_eq!(log.take(), ["Inner"]);
    assert!(!shows(&bench, inner.clone(), cx));

    // From one to the other, also with a row's menu open.
    right_click(&bench, "child", cx);
    bench.hover(of("child", "More"), cx);
    bench.update(cx, |window, cx| {
        let left = gpui_kit::point(px(1.), px(1.));
        let options = gpui_kit::test::ClickOptions::new();
        let options = options
            .with_button(gpui_kit::MouseButton::Right)
            .with_offset(left);
        window.click_with_options("child", options, cx);
    });
    assert_eq!(made.get(), 3);
    assert!(shows(&bench, inner.clone(), cx));
    bench.press("escape", cx);
    assert!(!shows(&bench, inner, cx));
    right_click(&bench, "other", cx);
    assert!(shows(&bench, outer, cx));
}

#[gpui_kit::test]
fn a_right_clicks_menu_opens_by_the_keyboard(cx: &mut TestAppContext) {
    let log = Log::default();
    let build = {
        let log = log.clone();
        move || {
            let log = log.clone();
            let area = div().id("area").child(Button::new("inside").label("In"));
            with_context_menu(area, move |_| entries(&log))
        }
    };
    let bench = open(plain(), build, cx);
    keys(&bench, "tab tab shift-f10 enter", cx);
    assert_eq!(log.take(), ["Copy"]);
}

#[gpui_kit::test]
fn the_keys_scroll_a_menu_that_is_too_tall(cx: &mut TestAppContext) {
    let entries = |_: &mut gpui_kit::App| {
        let item = |ix: usize| MenuEntry::from(MenuItem::new(format!("Row {ix}"), |_, _| {}));
        let more = MenuEntry::sub("More", (100..200).map(item).collect());
        let mut entries: Vec<_> = (0..100).map(item).collect();
        entries.push(more);
        entries
    };
    let build = move || Menu::new("menu", Button::new("open").label("Open"), entries);
    let bench = open(plain(), build, cx);
    click(&bench, "open", cx);
    let in_sight = |id: ElementId, cx: &mut TestAppContext| {
        bench.update(cx, |window, _| {
            let row = window.find(id).bounds();
            row.top() >= px(0.) && row.bottom() <= window.viewport_size().height
        })
    };
    assert!(in_sight(row("Row 0"), cx) && !in_sight(row("More"), cx));
    keys(&bench, "end", cx);
    assert!(in_sight(row("More"), cx) && !in_sight(row("Row 0"), cx));
    // The menu in it has its own place, and this one keeps its.
    keys(&bench, "right", cx);
    assert!(in_sight(sub("Row 100"), cx) && in_sight(row("More"), cx));
    keys(&bench, "up", cx);
    assert!(in_sight(sub("Row 199"), cx) && in_sight(row("More"), cx));
    keys(&bench, "left home", cx);
    assert!(in_sight(row("Row 0"), cx));
}

#[gpui_kit::test]
fn a_right_click_runs_the_elements_own_handler_first(cx: &mut TestAppContext) {
    let log = Log::default();
    let build = {
        let log = log.clone();
        move || {
            let (own, made, outer) = (log.clone(), log.clone(), log.clone());
            let child = div().id("child").test_support().size(px(40.));
            let child = child.on_mouse_down(gpui_kit::MouseButton::Right, move |_, _, _| {
                own.borrow_mut().push("own".into());
            });
            let child = with_context_menu(child, move |_| {
                made.borrow_mut().push("menu".into());
                vec![MenuItem::new("Item", |_, _| {}).into()]
            });
            let parent = div().id("parent").child(child);
            parent.on_mouse_down(gpui_kit::MouseButton::Right, move |_, _, _| {
                outer.borrow_mut().push("outer".into());
            })
        }
    };
    let bench = open(plain(), build, cx);
    right_click(&bench, "child", cx);
    assert_eq!(log.take(), ["own", "menu"]);
}

#[gpui_kit::test]
fn tavos_menus_are_the_kits(cx: &mut TestAppContext) {
    let build = |rows: usize, with_sub: bool| {
        move || {
            let entries = move |_: &mut gpui_kit::App| {
                let name = "A row that is wider than the least width";
                let item =
                    |ix: usize| MenuEntry::from(MenuItem::new(format!("Row {ix}"), |_, _| {}));
                let first = match with_sub {
                    true => MenuEntry::sub(name, vec![item(0)]),
                    false => MenuItem::new(name, |_, _| {}).into(),
                };
                std::iter::once(first).chain((1..rows).map(item)).collect()
            };
            Menu::new("menu", Button::new("open").label("Open"), entries)
        }
    };
    let mut size = |rows, with_sub| {
        let bench = open(tavo::style(), build(rows, with_sub), cx);
        click(&bench, "open", cx);
        bench.size(
            ElementId::NamedChild(Arc::new("menu".into()), "menu".into()),
            cx,
        )
    };
    // The chevron of 10.5, 7 after the label.
    let (with, without) = (size(1, true).0, size(1, false).0);
    assert!((with - without - 17.5).abs() < 0.6, "{with} {without}");
    // 20 rows of 22.75 and more between them. With one more they scroll.
    let (all, scrolls) = (size(20, false).1, size(21, false).1);
    assert!(all > 480., "{all}");
    assert!((scrolls - 393.75).abs() < 0.6, "{scrolls}");
}

#[gpui_kit::test]
fn a_held_key_chooses_no_item(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let (bench, log) = menu(plain(), cx);
        bench.update(cx, |window, cx| window.focus_next(cx));
        bench.hold(key, cx);
        assert!(log.borrow().is_empty(), "{key}");
        assert!(shows(&bench, row("Copy"), cx), "{key}");
        // A press of its own does, once.
        bench.hold(key, cx);
        assert_eq!(log.take(), ["Copy"], "{key}");
        // Its repeats don't open the menu again, and the next press does.
        assert!(!shows(&bench, row("Copy"), cx), "{key}");
        bench.press(key, cx);
        assert!(shows(&bench, row("Copy"), cx), "{key}");
    }
}
