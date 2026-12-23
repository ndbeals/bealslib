//! Settings rows.

use beals_widgets::SettingRow;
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

#[test]
fn a_search_reads_the_texts_of_a_row() {
    let row = SettingRow::new("Theme")
        .hint("Pick a look")
        .keywords("dark");
    assert_eq!(row.texts(), ["Theme", "Pick a look", "dark"]);
}
