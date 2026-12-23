//! Settings rows.

use beals_widgets::{SettingRow, Style};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Bounds, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, TestAppContext,
    TestSupportExt, div, px,
};

use crate::{Bench, open, pcpanel, tavo};

fn rows(bench: &Bench, cx: &mut TestAppContext) -> [Bounds<Pixels>; 3] {
    ["row", "a", "b"].map(|id| bench.update(cx, |window, _| window.find(id).bounds()))
}

fn row() -> impl IntoElement {
    let part = |id: &'static str, width: f32, height: f32| {
        let part = div().id(id).test_support().flex_none();
        part.w(px(width)).h(px(height))
    };
    let row = SettingRow::new("Theme")
        .hint("Pick a look")
        .control(part("a", 20., 20.))
        .control(part("b", 30., 20.));
    div().id("row").test_support().w(px(500.)).child(row)
}

#[gpui_kit::test]
fn rows_share_out_their_width_as_in_the_apps(cx: &mut TestAppContext) {
    let bench = open(tavo::style(), row, cx);
    let [row_box, a, b] = rows(&bench, cx);
    assert_eq!(a.left() - row_box.left(), px(260.));
    assert_eq!(b.left() - a.right(), px(8.));
    // 4 above, and in the middle of 28.
    assert_eq!(a.top() - row_box.top(), px(8.));
    // 4, then 5 above a line of 18, 1 above one of 16, and 4.
    assert_eq!(row_box.size.height, px(48.));

    let bench = open(pcpanel::style(), row, cx);
    let [row_box, a, b] = rows(&bench, cx);
    assert_eq!(b.right(), row_box.right());
    assert_eq!(b.left() - a.right(), px(8.));
    assert!((a.center().y - row_box.center().y).abs() <= px(0.5));
}

#[gpui_kit::test]
fn a_narrow_row_has_its_controls_under_the_text(cx: &mut TestAppContext) {
    let plain = Style::plain(&Theme::default());
    for (at, style) in [tavo::style(), pcpanel::style(), plain]
        .into_iter()
        .enumerate()
    {
        let build = || {
            let part = |id: &'static str| div().id(id).test_support().h(px(20.));
            let row = SettingRow::new("Theme").control(part("a").w(px(150.)));
            // Without controls, nothing is under the text.
            let bare = SettingRow::new("Theme");
            div()
                .child(part("row").h_auto().w(px(200.)).child(row))
                .child(part("bare").h_auto().w(px(150.)).child(bare))
        };
        let bench = open(style, build, cx);
        let bounds = |id: &'static str, cx: &mut TestAppContext| {
            bench.update(cx, |window, _| window.find(id).bounds())
        };
        let (row, a, bare) = (bounds("row", cx), bounds("a", cx), bounds("bare", cx));
        assert!(a.top() - row.top() >= px(20.), "{at}: {a:?} in {row:?}");
        assert!(a.left() - row.left() < px(1.), "{at}: {a:?} in {row:?}");
        assert!(a.right() <= row.right() && a.bottom() <= row.bottom());
        assert!(
            row.size.height - bare.size.height >= px(8.),
            "{at}: {bare:?}"
        );
    }
}

#[gpui_kit::test]
fn what_is_beside_a_label_adds_no_height(cx: &mut TestAppContext) {
    for style in [Style::plain(&Theme::default()), pcpanel::style()] {
        let build = || {
            let part = |id: &'static str| div().id(id).test_support();
            let reset = part("reset").size(px(24.));
            div()
                .child(part("with").child(SettingRow::new("Theme").hint("Hint").beside(reset)))
                .child(part("without").child(SettingRow::new("Theme").hint("Hint")))
                .child(part("label").child(SettingRow::new("Theme")))
        };
        let bench = open(style.clone(), build, cx);
        assert_eq!(bench.size("with", cx).1, bench.size("without", cx).1);
        assert_eq!(bench.size("reset", cx), (24., 24.));
        // In the middle of the label's line.
        let padding = style.row.padding;
        let line = px(bench.size("label", cx).1) - padding.top - padding.bottom;
        bench.update(cx, |window, _| {
            let middle = window.find("reset").bounds().center().y;
            let row = window.find("with").bounds();
            assert!((middle - row.top() - padding.top - line / 2.).abs() <= px(0.5));
        });
    }
}

#[test]
fn a_search_reads_the_texts_of_a_row() {
    let row = SettingRow::new("Theme")
        .hint("Pick a look")
        .keywords("dark");
    assert_eq!(row.texts(), ["Theme", "Pick a look", "dark"]);
}
