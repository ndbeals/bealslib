//! Switches, segmented controls and tooltips.

use std::sync::Arc;
use std::time::Duration;

use beals_widgets::{Button, Dimmed, Kind, Segment, Segmented, Style, Switch, tooltip};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Quad,
    StatefulInteractiveElement, Styled, TestAppContext, TestSupportExt, div, px,
};

use super::{Bench, Log, color, fill, hex, open, pcpanel, tavo};

/// A segment's id.
fn segment(label: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new("seg".into()), label.into())
}

/// The track and the knob of a switch, as painted.
fn parts(bench: &Bench, id: &'static str, cx: &mut TestAppContext) -> [Quad; 2] {
    // The knob slides there.
    bench.settle(cx);
    let track = bench.quad(id, cx);
    let quads = bench.update(cx, |window, _| window.painted_quads());
    let is_knob = |quad: &&Quad| {
        quad.bounds.size.width < track.bounds.size.width
            && track.bounds.contains(&quad.bounds.center())
    };
    [track, *quads.iter().rfind(is_knob).expect("a knob")]
}

/// Where the knob is from the track's left, its size and the track's size, unscaled.
fn places(bench: &Bench, id: &'static str, cx: &mut TestAppContext) -> [f32; 4] {
    let [track, knob] = parts(bench, id, cx);
    let scale = bench.update(cx, |window, _| window.scale_factor());
    let (track, knob) = (track.bounds, knob.bounds);
    [
        knob.origin.x.0 - track.origin.x.0,
        knob.size.width.0,
        track.size.width.0,
        track.size.height.0,
    ]
    .map(|part| part / scale)
}

fn switches() -> impl IntoElement {
    let both = |id: [&'static str; 2], off| {
        let switch = |id, on| Switch::new(id, on).name("A").disabled(off);
        div().child(switch(id[0], false)).child(switch(id[1], true))
    };
    div()
        .child(both(["off", "on"], false))
        .child(both(["dead-off", "dead-on"], true))
        .child(Dimmed::new(both(["dim-off", "dim-on"], true)))
}

#[gpui_kit::test]
fn tavos_switch(cx: &mut TestAppContext) {
    let bench = open(tavo::style(), switches, cx);
    let mut colors = |id| parts(&bench, id, cx).map(|quad| quad.background);
    let solid = |hexes: [u32; 2]| hexes.map(|hex| color(hex).into());
    assert_eq!(colors("off"), solid([0x292e42ff, 0xc0caf5ff]));
    assert_eq!(colors("on"), solid([0x7aa2f7ff, 0x1a1b26ff]));
    let half = |hex| color(hex).opacity(0.5).into();
    assert_eq!(colors("dead-off"), [half(0x292e42ff), half(0xc0caf5ff)]);
    assert_eq!(
        colors("dead-on"),
        [half(0x7aa2f7ff), color(0x1a1b26ff).into()]
    );
    // What is around it dims it.
    assert_eq!(colors("dim-off"), solid([0x292e42ff, 0xc0caf5ff]));
    assert_eq!(places(&bench, "off", cx), [2., 12., 28., 16.]);
    assert_eq!(places(&bench, "on", cx), [14., 12., 28., 16.]);
}

#[gpui_kit::test]
fn pcpanels_switch(cx: &mut TestAppContext) {
    let build = || {
        let sized = |id, kind| Switch::new(id, true).name("A").kind(kind);
        div()
            .child(switches())
            .child(sized("small", pcpanel::SMALL))
            .child(sized("large", pcpanel::LARGE))
    };
    let bench = open(pcpanel::style(), build, cx);
    let mut colors = |id| parts(&bench, id, cx).map(|quad| quad.background);
    let solid = |hexes: [u32; 2]| hexes.map(|hex| color(hex).into());
    assert_eq!(colors("off"), solid([0x2a2e37ff, 0x5f6671ff]));
    assert_eq!(colors("on"), solid([0xffb020ff, 0x1a1206ff]));
    let half = |hex| color(hex).opacity(0.5).into();
    assert_eq!(colors("dead-on"), [half(0xffb020ff), half(0x1a1206ff)]);
    assert_eq!(places(&bench, "off", cx), [2., 15., 34., 19.]);
    assert_eq!(places(&bench, "on", cx), [17., 15., 34., 19.]);
    assert_eq!(places(&bench, "small", cx), [15., 13., 30., 17.]);
    assert_eq!(places(&bench, "large", cx), [18., 18., 38., 22.]);
    let style = pcpanel::style();
    let glow = &style.switch.get(Kind::DEFAULT).on.shadow[0];
    assert_eq!((hex(glow.color), glow.blur_radius), (0xffb02059, px(12.)));
}

#[gpui_kit::test]
fn a_switch_gives_the_other_value(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let build = move || {
        let switch = |id, on: bool| {
            let to = to.clone();
            let report =
                move |on: &bool, _: &mut _, _: &mut _| to.borrow_mut().push(format!("{id} {on}"));
            Switch::new(id, on).label(id).on_change(report)
        };
        div()
            .child(switch("one", false))
            .child(switch("two", true))
            .child(switch("dead", true).disabled(true))
    };
    let bench = open(pcpanel::style(), build, cx);
    let took = || std::mem::take(&mut *log.borrow_mut());
    bench.update(cx, |window, cx| window.click("one", cx));
    bench.update(cx, |window, cx| window.click("two", cx));
    bench.update(cx, |window, cx| window.click("dead", cx));
    assert_eq!(took(), ["one true", "two false"]);
    // Its label counts too.
    let label = |id: &'static str| ElementId::NamedChild(Arc::new(id.into()), "label".into());
    bench.update(cx, |window, cx| window.click(label("one"), cx));
    bench.update(cx, |window, cx| window.click(label("dead"), cx));
    assert_eq!(took(), ["one true"]);
    // From the start: a press on the label gave the switch the focus.
    bench.update(cx, |window, cx| window.blur(cx));
    bench.press("tab", cx);
    bench.press("space", cx);
    bench.press("tab", cx);
    bench.press("enter", cx);
    bench.press("tab", cx);
    bench.press("enter", cx);
    // Past the disabled one, to the first again.
    assert_eq!(took(), ["one true", "two false", "one true"]);
    bench.update(cx, |window, _| {
        let one = window.find("one");
        assert_eq!((one.label(), one.checked()), (Some("one"), Some(false)));
    });
}

fn segments(refused: bool) -> [Segment<u8>; 3] {
    let mut segments =
        [(1, "One"), (2, "Two"), (3, "Three")].map(|(value, label)| Segment::new(value, label));
    segments[1].refused = refused.then(|| "Not now".into());
    segments
}

#[test]
fn the_segments_are_as_in_the_apps() {
    let style = tavo::style();
    let shape = |kind| style.segmented.get(kind).segment.shape.clone();
    let normal = shape(Kind::DEFAULT);
    assert_eq!((normal.height, normal.radius), (Some(px(24.)), px(4.)));
    assert_eq!(normal.padding.left, px(8.));
    let font = |kind| {
        let font = shape(kind).font;
        (font.size.unwrap(), font.weight)
    };
    assert_eq!(font(Kind::DEFAULT), (px(13.), Some(FontWeight::MEDIUM)));
    assert_eq!(font(tavo::SMALL), (px(11.), Some(FontWeight::SEMIBOLD)));
    assert_eq!(font(tavo::VALUES), (px(12.), None));
    assert_eq!(shape(tavo::VALUES).padding.left, px(12.));

    let style = pcpanel::style();
    let look = style.segmented.get(Kind::DEFAULT);
    assert_eq!(look.segment.shape.font.size, Some(px(11.5)));
    assert_eq!(look.segment.rest.text.map(hex), Some(0x9ca3afff));
    assert_eq!(look.segment.hover.text.map(hex), Some(0xe9ebf0ff));
    assert_eq!(look.segment.selected.text.map(hex), Some(0xe9ebf0ff));
}

fn opened(
    style: Style,
    change: impl Fn(Segmented<u8>) -> Segmented<u8> + 'static,
    refused: bool,
    cx: &mut TestAppContext,
) -> (Bench, Log) {
    let log = Log::default();
    let to = log.clone();
    let build = move || {
        let to = to.clone();
        let control = Segmented::new("seg", segments(refused), Some(1));
        let control = control.on_change(move |value, _, _| to.borrow_mut().push(value.to_string()));
        div()
            .w(px(400.))
            .flex()
            .child(change(control))
            .id("around")
            .test_support()
    };
    (open(style, build, cx), log)
}

#[gpui_kit::test]
fn segments_are_painted_and_clicked(cx: &mut TestAppContext) {
    let (bench, log) = opened(pcpanel::style(), |control| control, false, cx);
    assert_eq!(
        bench.quad(segment("One"), cx).background,
        color(0x23262eff).into()
    );
    // A line of 11.5 * 1.3, and 5 above and below.
    let height = bench.size(segment("One"), cx).1;
    assert!((height - 24.95).abs() < 0.6, "{height}");
    for label in ["Two", "One"] {
        bench.update(cx, |window, cx| window.click(segment(label), cx));
    }
    // The one in force too.
    assert_eq!(*log.borrow(), ["2", "1"]);
    // A click leaves the focus there.
    bench.update(cx, |window, cx| window.blur(cx));
    bench.press("tab", cx);
    bench.press("tab", cx);
    bench.press("enter", cx);
    assert_eq!(*log.borrow(), ["2", "1", "2"]);
}

#[gpui_kit::test]
fn tavos_segments_under_the_pointer(cx: &mut TestAppContext) {
    let (bench, _) = opened(tavo::style(), |control| control, false, cx);
    let background = |label, cx: &mut TestAppContext| {
        bench.hover(segment(label), cx);
        bench.quad(segment(label), cx).background
    };
    assert_eq!(background("One", cx), color(0x2c3045ff).into());
    assert_eq!(background("Two", cx), color(0x2d3349ff).into());
    assert_eq!(bench.size(segment("Two"), cx).1, 24.);
}

#[gpui_kit::test]
fn a_disabled_a_muted_and_a_refused_one_do_not_click(cx: &mut TestAppContext) {
    let click_all = |bench: &Bench, cx: &mut TestAppContext| {
        for label in ["One", "Two", "Three"] {
            bench.update(cx, |window, cx| window.click(segment(label), cx));
        }
    };
    let selected = color(0x2c3045ff);
    let (bench, log) = opened(tavo::style(), |control| control.disabled(true), false, cx);
    click_all(&bench, cx);
    assert!(log.borrow().is_empty());
    // Half as strong, once.
    let one = bench.quad(segment("One"), cx).background;
    assert_eq!(one, selected.opacity(0.5).into());

    let (bench, log) = opened(tavo::style(), |control| control.muted(true), false, cx);
    click_all(&bench, cx);
    assert!(log.borrow().is_empty());
    assert_eq!(bench.quad(segment("One"), cx).background, selected.into());

    let (bench, log) = opened(tavo::style(), |control| control, true, cx);
    click_all(&bench, cx);
    assert_eq!(*log.borrow(), ["1", "3"]);
}

#[gpui_kit::test]
fn a_filled_one_is_as_wide_as_its_row(cx: &mut TestAppContext) {
    let (bench, _) = opened(tavo::style(), Segmented::fill, false, cx);
    // 400, less the border and 2 at each side, in three.
    let widths = ["One", "Three"].map(|label| bench.size(segment(label), cx).0);
    let wanted = 394. / 3.;
    assert!(
        widths.iter().all(|width| (width - wanted).abs() < 0.6),
        "{widths:?}"
    );
}

#[gpui_kit::test]
fn a_tooltip_has_the_styles_surface(cx: &mut TestAppContext) {
    let build = || {
        div()
            .child(
                div()
                    .id("plain")
                    .test_support()
                    .size(px(30.))
                    .tooltip(tooltip("Plain")),
            )
            .child(Button::new("off").label("Off").disabled(true).tooltip(
                "Why it is off, in a line much longer than the button and than what is around it",
            ))
    };
    let bench = open(tavo::style(), build, cx);
    for id in ["plain", "off"] {
        bench.hover(id, cx);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        let quads = bench.update(cx, |window, _| window.painted_quads());
        let surface = quads
            .iter()
            .rfind(|quad| hex(quad.border_color) == 0x3d4462ff);
        let surface = surface.unwrap_or_else(|| panic!("no tooltip for {id}"));
        let is_filled = |quad: &&Quad| {
            quad.bounds == surface.bounds && Some(quad.background) == fill(0x1a1b26ff)
        };
        assert!(quads.iter().any(|quad| is_filled(&quad)), "{id}");
        // A line of 16, 6 above and below, and the border.
        let scale = bench.update(cx, |window, _| window.scale_factor());
        assert_eq!(surface.bounds.size.height.0 / scale, 30.);
    }
}
