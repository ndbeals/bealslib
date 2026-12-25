//! Popovers.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use beals_widgets::{
    Button, ColourPicker, Entry, Menu, MenuItem, Popover, Rgba8, Select, Side, Style,
};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Styled, TestAppContext, TestSupportExt, Window, div, point, px, size,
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

#[gpui_kit::test]
fn a_popover_under_a_whole_row(cx: &mut TestAppContext) {
    for (style, side, gap) in [
        (pcpanel::style(), Side::Below, 6.),
        // 3.5 lands on a whole pixel.
        (tavo::style(), Side::Above, 4.),
    ] {
        let log = Log::default();
        let build = {
            let log = log.clone();
            move || {
                let (clicked, told) = (log.clone(), log.clone());
                let chip = Button::new("chip").label("Chip");
                let chip = chip.on_click(move |_, _, _| clicked.borrow_mut().push("chip".into()));
                let popover = popover()
                    .row(div().flex().child(chip))
                    .side(side)
                    .look(|look| look.surface = beals_widgets::Surface::default())
                    .content(|_, _| div().id("content").test_support().h(px(50.)))
                    .on_open_change(move |open, _, _| told.borrow_mut().push(open.to_string()));
                let around = div().id("around").test_support().w(px(400.));
                div().mt(px(100.)).child(around.child(popover))
            }
        };
        let bench = open(style, build, cx);
        let click = |id: &'static str, cx: &mut TestAppContext| {
            bench.update(cx, |window, cx| window.click(id, cx));
        };
        // The rest of the row doesn't open it.
        click("chip", cx);
        assert_eq!(log.take(), ["chip"]);
        click("open", cx);
        let (row, content) = (bounds(&bench, "around", cx), bounds(&bench, "content", cx));
        assert_eq!((content.left(), content.right()), (row.left(), row.right()));
        let space = match side {
            Side::Below => content.top() - row.bottom(),
            Side::Above => row.top() - content.bottom(),
        };
        assert!((space - px(gap)).abs() < px(1.), "{space}");
        // At its trigger, by Escape, and by the keyboard.
        click("open", cx);
        assert!(!shows(&bench, "content", cx));
        click("open", cx);
        bench.press("escape", cx);
        assert_eq!(log.take(), ["true", "false", "true", "false"]);
        bench.update(cx, |window, cx| window.blur(cx));
        for key in ["tab", "tab", "enter"] {
            bench.press(key, cx);
        }
        assert!(shows(&bench, "content", cx));
    }
}

/// One of each that opens, with `also` between, and what they tell.
fn each(log: &Log, shown: bool, open: Option<bool>) -> gpui_kit::AnyElement {
    use beals_widgets::{ColourPicker, Menu, MenuItem, Rgba8, Select, close_popover};
    use gpui_kit::IntoElement;
    if !shown {
        return div().into_any_element();
    }
    let tell = |name: &'static str| {
        let log = log.clone();
        move |open: bool, _: &mut _, _: &mut _| log.borrow_mut().push(format!("{name} {open}"))
    };
    let popover = Popover::new("pop")
        .trigger(Button::new("popover").label("Popover"))
        .content(|_, _| {
            let choice = Select::new("nested", [beals_widgets::Entry::new(1, "One")], None);
            let choice = choice.on_change(|_, window, cx| close_popover(window, cx));
            let done = Button::new("done").label("Done");
            div()
                .id("content")
                .test_support()
                .child(done.on_click(|_, window, cx| close_popover(window, cx)))
                .child(choice)
        })
        .on_open_change(tell("popover"));
    let popover = match open {
        Some(open) => popover.open(open),
        None => popover,
    };
    let entries = [beals_widgets::Entry::new(1, "One")];
    let item = |_: &mut _| vec![MenuItem::new("Item", |_, _| {}).into()];
    div()
        .flex()
        .gap(px(20.))
        .child(popover)
        .child(Select::new("select", entries, None).on_open_change(tell("select")))
        .child(Menu::new("m", Button::new("menu").label("Menu"), item).on_open_change(tell("menu")))
        .child(ColourPicker::new("picker", Rgba8::rgb(1, 2, 3)).on_open_change(tell("picker")))
        .into_any_element()
}

#[gpui_kit::test]
fn every_way_of_closing_is_told_once(cx: &mut TestAppContext) {
    let (log, shown) = (Log::default(), Rc::new(Cell::new(true)));
    let build = {
        let (log, shown) = (log.clone(), shown.clone());
        move || each(&log, shown.get(), None)
    };
    let bench = open(pcpanel::style(), build, cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| window.click(id, cx));
    };
    for id in ["popover", "select", "menu", "picker"] {
        for way in ["escape", "outside", "trigger", "app", "gone"] {
            click(id, cx);
            assert_eq!(log.take(), [format!("{id} true")], "{way}");
            match way {
                "escape" => bench.press("escape", cx),
                "outside" => click("field", cx),
                "trigger" => click(id, cx),
                "app" => bench.update(cx, beals_widgets::close_popovers),
                _ => {
                    for there in [false, true] {
                        shown.set(there);
                        bench.update(cx, |window, _| window.refresh());
                    }
                }
            }
            bench.update(cx, |window, _| window.refresh());
            assert_eq!(log.take(), [format!("{id} false")], "{way}");
        }
    }
}

#[gpui_kit::test]
fn what_is_in_a_popover_closes_it(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let bench = open(tavo::style(), move || each(&to, true, None), cx);
    let click = |id: ElementId, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| window.click(id, cx));
    };
    click("popover".into(), cx);
    click("done".into(), cx);
    assert!(!shows(&bench, "content", cx));
    // By a choice in a list of its own.
    let one = ElementId::NamedChild(std::sync::Arc::new("nested".into()), "One".into());
    click("popover".into(), cx);
    click("nested".into(), cx);
    assert!(shows(&bench, "content", cx));
    click(one, cx);
    assert!(!shows(&bench, "content", cx));
    let told = ["popover true", "popover false"];
    assert_eq!(log.take(), [told, told].concat());
}

#[gpui_kit::test]
fn closing_it_by_the_apps_own_flag_is_told_too(cx: &mut TestAppContext) {
    let (log, is_open) = (Log::default(), Rc::new(Cell::new(true)));
    let (to, flag) = (log.clone(), is_open.clone());
    let bench = open(tavo::style(), move || each(&to, true, Some(flag.get())), cx);
    assert!(shows(&bench, "content", cx));
    is_open.set(false);
    for _ in 0..2 {
        bench.update(cx, |window, _| window.refresh());
    }
    assert!(!shows(&bench, "content", cx));
    assert_eq!(log.take(), ["popover false"]);
}

#[gpui_kit::test]
fn an_app_can_close_it_in_an_update_of_its_own(cx: &mut TestAppContext) {
    let count = cx.new(|_| 0);
    let told = count.clone();
    let build = move || {
        let told = told.clone();
        popover().on_open_change(move |_, _, cx| told.update(cx, |count, _| *count += 1))
    };
    let bench = open(tavo::style(), build, cx);
    bench.update(cx, |window, cx| window.click("open", cx));
    bench.update(cx, |window, cx| {
        count.update(cx, |_, cx| beals_widgets::close_popovers(window, cx));
    });
    assert_eq!(count.read_with(cx, |count, _| *count), 2);
}

#[gpui_kit::test]
fn what_its_content_does_after_closing_it_comes_first(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let build = move || {
        let (edits, told) = (to.clone(), to.clone());
        Popover::new("popover")
            .trigger(Button::new("open").label("Open"))
            .content(move |_, _| {
                Button::new("done")
                    .label("Done")
                    .on_click(move |_, window, cx| {
                        beals_widgets::close_popover(window, cx);
                        edits.borrow_mut().push("edit".into());
                    })
            })
            .on_open_change(move |open, _, _| told.borrow_mut().push(open.to_string()))
    };
    let bench = open(tavo::style(), build, cx);
    for id in ["open", "done"] {
        bench.update(cx, |window, cx| window.click(id, cx));
    }
    assert_eq!(log.take(), ["true", "edit", "false"]);
}

#[gpui_kit::test]
fn one_that_goes_as_it_opens_is_told_to_close(cx: &mut TestAppContext) {
    use beals_widgets::{ColourPicker, Entry, Menu, MenuItem, Rgba8, Select};
    use gpui_kit::IntoElement;
    // The menu isn't drawn then, the popover is closed by its app, and the others are disabled.
    for (what, key) in [
        ("popover", "enter"),
        ("menu", "enter"),
        ("picker", "enter"),
        ("select", "enter"),
        ("select", "down"),
    ] {
        let (log, off) = (Log::default(), Rc::new(Cell::new(false)));
        let build = {
            let (log, off) = (log.clone(), off.clone());
            move || {
                let (log, set, off) = (log.clone(), off.clone(), off.get());
                let tell =
                    move |open: bool, window: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
                        log.borrow_mut().push(open.to_string());
                        set.set(true);
                        window.refresh();
                    };
                let button = Button::new("open").label("Open");
                match what {
                    "popover" => {
                        let content = |_: &mut _, _: &mut _| div().id("content").test_support();
                        let popover = Popover::new("popover").trigger(button).content(content);
                        popover.open(false).on_open_change(tell).into_any_element()
                    }
                    "menu" if off => div().into_any_element(),
                    "menu" => {
                        let item = |_: &mut _| vec![MenuItem::new("Item", |_, _| {}).into()];
                        let menu = Menu::new("menu", button, item);
                        menu.on_open_change(tell).into_any_element()
                    }
                    "picker" => ColourPicker::new("open", Rgba8::rgb(1, 2, 3))
                        .disabled(off)
                        .on_open_change(tell)
                        .into_any_element(),
                    _ => Select::new("open", [Entry::new(1, "One")], None)
                        .disabled(off)
                        .on_open_change(tell)
                        .into_any_element(),
                }
            }
        };
        let bench = open(tavo::style(), build, cx);
        bench.update(cx, |window, cx| window.focus_next(cx));
        bench.press(key, cx);
        bench.update(cx, |_, _| {});
        assert_eq!(log.take(), ["true", "false"], "{what} {key}");
        // It stays closed.
        off.set(false);
        bench.update(cx, |window, _| window.refresh());
        bench.update(cx, |_, _| {});
        assert!(log.borrow().is_empty(), "{what} {key}");
        for part in ["list", "panel"] {
            let part = ElementId::NamedChild(std::sync::Arc::new("open".into()), part.into());
            assert!(!shows(&bench, part, cx), "{what} {key}");
        }
    }
}

/// A select, a menu and a colour picker, and what is there only while each is open.
fn widgets(at: usize, off: bool, log: &Log) -> (gpui_kit::AnyElement, ElementId) {
    let part = |name: &'static str| ElementId::NamedChild(Arc::new("one".into()), name.into());
    let to = log.clone();
    let tell =
        move |open: bool, _: &mut Window, _: &mut App| to.borrow_mut().push(open.to_string());
    match at {
        0 => {
            let select = Select::new("one", [Entry::new(1, "One")], None).disabled(off);
            let select = select.searchable(true).on_open_change(tell);
            (select.into_any_element(), part("list"))
        }
        1 => {
            let picker = ColourPicker::new("one", Rgba8::rgb(1, 2, 3)).disabled(off);
            (
                picker.on_open_change(tell).into_any_element(),
                part("panel"),
            )
        }
        _ => {
            let item = |_: &mut App| vec![MenuItem::new("Copy", |_, _| {}).into()];
            let menu = Menu::new("one", Button::new("open").label("Open"), item);
            (menu.on_open_change(tell).into_any_element(), part("menu"))
        }
    }
}

#[gpui_kit::test]
fn one_that_tab_leaves_closes_and_the_focus_stays_there(cx: &mut TestAppContext) {
    for at in 0..3 {
        for key in ["tab", "shift-tab"] {
            let log = Log::default();
            let to = log.clone();
            let build = move || {
                let button = |id| Button::new(id).label(id).on_click(|_, _, _| {});
                let one = widgets(at, false, &to).0;
                div()
                    .child(button("before"))
                    .child(one)
                    .child(button("after"))
            };
            let bench = open(Style::plain(&Theme::default()), build, cx);
            let shown = widgets(at, false, &log).1;
            bench.update(cx, |window, cx| window.focus(&bench.field, cx));
            for key in ["tab", "tab", "enter"] {
                bench.press(key, cx);
            }
            assert!(shows(&bench, shown.clone(), cx), "{at}");
            // The panel's own fields come first.
            let mut presses = 0;
            while shows(&bench, shown.clone(), cx) {
                bench.press(key, cx);
                bench.settle(cx);
                presses += 1;
                assert!(presses < 9, "{at} {key}: it never closes");
            }
            assert_eq!(
                presses > 1,
                at == 1 && key == "tab",
                "{at} {key}: {presses}"
            );
            assert_eq!(log.take(), ["true", "false"], "{at} {key}");
            // What is open comes last in the window, so there Tab goes on at its other end.
            let end = if key == "tab" { "before" } else { "after" };
            let focused = bench.update(cx, |window, _| window.find(end).focused());
            assert_eq!(focused, Some(true), "{at} {key}");
        }
    }
}

#[gpui_kit::test]
fn one_that_is_disabled_while_open_gives_the_focus_back(cx: &mut TestAppContext) {
    for at in 0..2 {
        let (log, off) = (Log::default(), Rc::new(Cell::new(false)));
        let (to, now) = (log.clone(), off.clone());
        let build = move || {
            let after = Button::new("after").label("After").on_click(|_, _, _| {});
            div().child(widgets(at, now.get(), &to).0).child(after)
        };
        let bench = open(Style::plain(&Theme::default()), build, cx);
        let shown = widgets(at, false, &log).1;
        bench.press("tab", cx);
        bench.press("enter", cx);
        assert!(shows(&bench, shown.clone(), cx), "{at}");
        off.set(true);
        bench.update(cx, |window, _| window.refresh());
        bench.settle(cx);
        assert!(!shows(&bench, shown, cx), "{at}");
        assert_eq!(log.take(), ["true", "false"], "{at}");
        // It has the focus, though it can't be pressed, and Tab goes on from there.
        bench.press("enter", cx);
        assert!(log.borrow().is_empty(), "{at}");
        bench.press("tab", cx);
        let after = bench.update(cx, |window, _| window.find("after").focused());
        assert_eq!(after, Some(true), "{at}");
    }
}
