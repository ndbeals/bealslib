//! The colour picker.

use beals_widgets::{ColourPicker, Rgba8};
use gpui_kit::{App, IntoElement, ParentElement, Styled, Window, div, px};

use super::{Paper, group, row, set, state};

const PRESETS: [Rgba8; 3] = [
    Rgba8::rgb(0xff, 0xb0, 0x20),
    Rgba8::rgb(0x7a, 0xa2, 0xf7),
    Rgba8::rgb(0xf7, 0x76, 0x8e),
];

pub fn section(paper: Paper, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let colour = state("colour", PRESETS[0], window, cx);
    let value = *colour.read(cx);
    let picker = |id: &'static str| ColourPicker::new(id, value).on_change(set(&colour));
    // With a label it is a row as wide as its container.
    let full = picker("full picker")
        .label("Label")
        .alpha(true)
        .presets(PRESETS);
    group("Colour picker").child(
        row(paper, "plain, full, disabled")
            .child(picker("colour picker"))
            .child(div().w(px(240.)).child(full))
            .child(picker("dead picker").disabled(true)),
    )
}
