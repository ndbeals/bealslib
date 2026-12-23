//! Cards and banners.

use beals_widgets::{Banner, Button, Card, Style};
use gpui_kit::component::{Icon, Theme, ThemeColor};
use gpui_kit::{
    InteractiveElement, ParentElement, Styled, TestAppContext, TestSupportExt, div, px,
};

use crate::{hex, open, pcpanel, tavo};

#[gpui_kit::test]
fn a_plain_card_is_a_box(cx: &mut TestAppContext) {
    let theme = Theme::from(&*ThemeColor::light());
    let build = || {
        let card = div().id("card").test_support().w(px(300.));
        card.child(Card::new().child(div().w_full().h(px(10.))))
    };
    let bench = open(Style::plain(&theme), build, cx);
    // The border and 16 at each side, and the part.
    assert_eq!(bench.size("card", cx), (300., 44.));
    assert_eq!(bench.boxed("card", cx), (0, hex(theme.colors.border)));
}

#[gpui_kit::test]
fn cards_and_banners_have_the_apps_boxes(cx: &mut TestAppContext) {
    let part = || div().w_full().h(px(10.));
    let build = move || {
        let banner = Banner::new("Read-only").icon(Icon::empty().path("icons/x.svg"));
        let banner = banner.action(Button::new("open").label("Open"));
        let around = |id: &'static str| div().id(id).test_support().w(px(300.));
        div()
            .child(around("card").child(Card::new().title("Buttons").child(part())))
            .child(around("banner").child(banner))
    };
    let bench = open(tavo::style(), build, cx);
    // The border and 16 at each side, a title of 20, 16 between, and the part.
    assert_eq!(bench.size("card", cx), (300., 80.));
    assert_eq!(bench.boxed("card", cx), (0, 0x292e42ff));
    // The button of 28 in 8 and the border.
    assert_eq!(bench.size("banner", cx), (300., 46.));
    assert_eq!(bench.boxed("banner", cx), (0xf7768e14, 0xf7768e55));

    let build = move || {
        let around = |id: &'static str| div().id(id).test_support().w(px(300.));
        div()
            .child(around("card").child(Card::new().child(part())))
            .child(around("hint").child(Banner::new("One line").child(part())))
    };
    let bench = open(pcpanel::style(), build, cx);
    assert_eq!(bench.size("card", cx), (300., 48.));
    assert_eq!(bench.boxed("card", cx), (0x14161bff, 0x23262eff));
    // A line of 18 and the part, in 12 and the border.
    assert_eq!(bench.size("hint", cx), (300., 54.));
    assert_eq!(bench.boxed("hint", cx), (0xffb0200f, 0xffb0202e));
}
