//! Checkboxes.

use beals_widgets::{Checkbox, Dimmed};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{ParentElement, TestAppContext, div, point, px};

use crate::{Log, hex, open, tavo};

#[gpui_kit::test]
fn checkboxes_are_clicked_and_pressed(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let build = move || {
        let checkbox = |id: &'static str, on| {
            let to = to.clone();
            Checkbox::new(id, on)
                .label(id)
                .on_change(move |on, _, _| to.borrow_mut().push(format!("{id} {on}")))
        };
        div()
            .child(checkbox("one", false))
            .child(checkbox("dead", true).disabled(true))
            .child(checkbox("two", true))
    };
    let bench = open(tavo::style(), build, cx);
    // The label's line.
    assert_eq!(bench.size("one", cx).1, 18.);
    for id in ["one", "dead", "two"] {
        // The box, and the label beside it.
        for x in [5., 24.] {
            bench.update(cx, |window, cx| {
                window.click_at(id, point(px(x), px(8.)), cx);
            });
        }
    }
    let took = || std::mem::take(&mut *log.borrow_mut());
    assert_eq!(took(), ["one true", "one true", "two false", "two false"]);
    for key in ["tab", "space", "tab", "space"] {
        bench.press(key, cx);
    }
    assert_eq!(took(), ["one true", "two false"]);
    bench.update(cx, |window, _| {
        let one = window.find("one");
        assert_eq!((one.label(), one.checked()), (Some("one"), Some(false)));
    });
}

#[gpui_kit::test]
fn a_checkbox_has_the_apps_box(cx: &mut TestAppContext) {
    let build = || {
        div()
            .child(Checkbox::new("on", true))
            .child(Checkbox::new("off", true).disabled(true))
            .child(Dimmed::new(Checkbox::new("dim", true).disabled(true)))
    };
    let bench = open(tavo::style(), build, cx);
    for (id, wanted) in [("on", 0x7aa2f7ff), ("off", 0x7aa2f780), ("dim", 0x7aa2f7ff)] {
        let mut square = bench.update(cx, |window, _| window.find(id).bounds());
        square.size.width = px(14.);
        square.size.height = px(14.);
        let quads = bench.painted(square, cx);
        let fills = quads.iter().filter_map(|quad| quad.background.as_solid());
        assert!(fills.map(hex).any(|fill| fill == wanted), "{id} {quads:?}");
    }
}
