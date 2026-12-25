//! The picker.

use std::cell::RefCell;
use std::rc::Rc;

use beals_widgets::{Face, Picker, PickerItem, Style};
use gpui_kit::component::{Theme, ThemeColor};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ElementId, ParentElement, SharedString, Styled, TestAppContext, div, px};

use crate::{Bench, open, pcpanel, tavo};

type Said = Rc<RefCell<Vec<SharedString>>>;

fn items() -> Vec<PickerItem> {
    let item = |key: &'static str, label: &'static str| PickerItem::new(key, label);
    vec![
        item("spotify.exe", "Spotify"),
        item("discord.exe", "Discord"),
        item("steam.exe", "Steam"),
    ]
}

fn row(key: &'static str) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new("picker".into()), key.into())
}

fn picker(style: Style, many: bool, cx: &mut TestAppContext) -> (Bench, Said) {
    let said = Said::default();
    let says = said.clone();
    let build = move || {
        let picker = Picker::new("picker", items()).focused();
        let (chosen, says) = (says.borrow().clone(), says.clone());
        let picker = picker.selected(chosen);
        let picker = match many {
            true => picker.on_change(move |keys, _, _| *says.borrow_mut() = keys),
            false => picker.on_pick(move |key, _, _| *says.borrow_mut() = vec![key]),
        };
        div().w(px(300.)).child(picker)
    };
    let bench = open(style, build, cx);
    bench.settle(cx);
    (bench, said)
}

#[gpui_kit::test]
fn a_search_finds_labels_and_keys_and_enter_takes_the_first(cx: &mut TestAppContext) {
    let (bench, said) = picker(Style::plain(&Theme::default()), false, cx);
    let shown = |cx: &mut TestAppContext| {
        ["spotify.exe", "discord.exe", "steam.exe"]
            .map(|key| bench.update(cx, |window, _| window.try_find(row(key)).is_some()))
    };
    // Nothing is taken before a search or a key.
    bench.press("enter", cx);
    assert!(said.borrow().is_empty());
    // It has the focus at once.
    bench.update(cx, |window, cx| window.input("DISC", cx));
    bench.settle(cx);
    assert_eq!(shown(cx), [false, true, false]);
    bench.press("enter", cx);
    assert_eq!(*said.borrow(), ["discord.exe"]);
    for _ in 0..4 {
        bench.press("backspace", cx);
    }
    bench.update(cx, |window, cx| window.input(".exe", cx));
    bench.settle(cx);
    assert_eq!(shown(cx), [true; 3]);
    // From the first, which is lit.
    for key in ["down", "down", "enter"] {
        bench.press(key, cx);
    }
    assert_eq!(*said.borrow(), ["steam.exe"]);
}

#[gpui_kit::test]
fn several_are_added_and_taken_out(cx: &mut TestAppContext) {
    for style in [tavo::style(), pcpanel::style()] {
        let (bench, said) = picker(style, true, cx);
        for key in ["steam.exe", "spotify.exe", "steam.exe"] {
            bench.update(cx, |window, cx| window.click(row(key), cx));
            bench.update(cx, |window, _| window.refresh());
        }
        assert_eq!(*said.borrow(), ["spotify.exe"]);
    }
}

#[gpui_kit::test]
fn a_checkbox_is_a_part_of_its_row(cx: &mut TestAppContext) {
    let (bench, said) = picker(Style::plain(&Theme::default()), true, cx);
    bench.update(cx, |window, cx| window.click(row("steam.exe+box"), cx));
    assert_eq!(*said.borrow(), ["steam.exe"]);
    // Tab doesn't stop at it, so the search field has the keys again.
    bench.press("tab", cx);
    bench.update(cx, |window, cx| window.input("disc", cx));
    bench.settle(cx);
    assert!(bench.update(cx, |window, _| window.try_find(row("steam.exe")).is_none()));
}

#[gpui_kit::test]
fn a_row_has_pcpanels_size(cx: &mut TestAppContext) {
    let (bench, _) = picker(pcpanel::style(), false, cx);
    // Its tile of 28 and 10 above and below, inside the border.
    assert_eq!(bench.size(row("steam.exe"), cx), (298., 48.));
}

#[gpui_kit::test]
fn enter_takes_the_row_that_the_pointer_or_the_keys_lit_last(cx: &mut TestAppContext) {
    let (bench, said) = picker(Style::plain(&Theme::default()), false, cx);
    bench.press("down", cx);
    bench.hover(row("steam.exe"), cx);
    bench.press("enter", cx);
    assert_eq!(said.take(), ["steam.exe"]);
    // The keys go on from there.
    bench.press("up", cx);
    bench.press("enter", cx);
    assert_eq!(said.take(), ["discord.exe"]);
    // The pointer takes its light along.
    bench.hover(row("steam.exe"), cx);
    bench.hover("field", cx);
    bench.press("enter", cx);
    assert!(said.borrow().is_empty());
}

#[gpui_kit::test]
fn the_row_that_enter_takes_looks_lit(cx: &mut TestAppContext) {
    // Not `Theme::default()`, whose colours are empty.
    let mut plain = Style::plain(&Theme::from(&*ThemeColor::light()));
    // `painted_quads` misses what a round corner cuts.
    plain.picker.surface.radius = px(0.);
    // One whose keys add nothing to the hover face.
    let mut bare = plain.clone();
    bare.picker.keys = Face::default();
    for style in [plain, bare] {
        let (bench, _) = picker(style, false, cx);
        let lit = |cx: &mut TestAppContext| {
            let mut lit = vec!["spotify.exe", "discord.exe", "steam.exe"];
            lit.retain(|key| {
                let is_there = bench.update(cx, |window, _| window.try_find(row(key)).is_some());
                is_there && bench.boxed(row(key), cx).0 != 0
            });
            lit
        };
        assert!(lit(cx).is_empty());
        bench.press("down", cx);
        assert_eq!(lit(cx), ["spotify.exe"]);
        bench.hover(row("steam.exe"), cx);
        assert_eq!(lit(cx), ["steam.exe"]);
        bench.press("up", cx);
        assert_eq!(lit(cx), ["discord.exe"]);
        bench.update(cx, |window, cx| window.input("s", cx));
        assert_eq!(lit(cx), ["spotify.exe"]);
    }
}
