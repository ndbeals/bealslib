//! Sliders.

use std::cell::Cell;
use std::rc::Rc;

use beals_widgets::{Slider, Style};
use gpui_kit::base::slider::SliderState;
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Entity, InteractiveElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, PlatformInput, Styled, TestAppContext, TestSupportExt,
    div, point, px, size,
};

use crate::{Bench, hex, open, pcpanel, tavo};

fn bounds(id: &'static str, bench: &Bench, cx: &mut TestAppContext) -> Bounds<Pixels> {
    bench.update(cx, |window, _| window.find(id).bounds())
}

fn sliders(style: Style, cx: &mut TestAppContext) -> (Bench, [Entity<SliderState>; 2]) {
    let states = [(); 2].map(|()| cx.new(|_| SliderState::new().default_value(50.)));
    let [live, dead] = states.clone();
    let build = move || {
        div()
            .child(
                div()
                    .id("live")
                    .test_support()
                    .w(px(200.))
                    .child(Slider::new(&live).name("Volume")),
            )
            .child(
                div()
                    .id("dead")
                    .test_support()
                    .w(px(200.))
                    .child(Slider::new(&dead).disabled(true)),
            )
    };
    (open(style, build, cx), states)
}

#[gpui_kit::test]
fn sliders_have_the_apps_sizes(cx: &mut TestAppContext) {
    // How high it is, the track, the thumb, and their colours.
    let cases = [
        (tavo::style(), 21., 5.25, 14., 0x7aa2f733, 0x7aa2f780),
        (pcpanel::style(), 15., 6., 15., 0x2a2e37ff, 0xffffffff),
    ];
    for (style, height, track, thumb, track_color, thumb_color) in cases {
        let (bench, _) = sliders(style, cx);
        let live = bounds("live", &bench, cx);
        assert_eq!(live.size.height, px(height));
        let middle = live.origin.y + px(height / 2.);
        let near = |quad: &gpui_kit::Quad, wanted: Bounds<Pixels>, scale: f32| {
            let of = |b: Bounds<Pixels>| {
                [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from)
            };
            let got = quad.bounds.map(|side| px(side.0 / scale));
            of(got)
                .iter()
                .zip(of(wanted))
                .all(|(a, b)| (a - b).abs() < 0.6)
        };
        let is_painted = |wanted, color_of: u32, cx: &mut TestAppContext| {
            bench.update(cx, |window, _| {
                let scale = window.scale_factor();
                let mut quads = window.painted_quads().into_iter();
                quads.any(|q| {
                    near(&q, wanted, scale) && q.background.as_solid().map(hex) == Some(color_of)
                })
            })
        };
        let bar = Bounds::new(
            point(live.origin.x, middle - px(track / 2.)),
            size(px(200.), px(track)),
        );
        assert!(is_painted(bar, track_color, cx), "the track");
        let knob = Bounds::new(
            point(
                live.origin.x + px(100. - thumb / 2.),
                middle - px(thumb / 2.),
            ),
            size(px(thumb), px(thumb)),
        );
        assert!(is_painted(knob, thumb_color, cx), "the thumb");
    }
}

#[gpui_kit::test]
fn sliders_take_presses_and_keys(cx: &mut TestAppContext) {
    let (bench, [live, dead]) = sliders(pcpanel::style(), cx);
    let value = |state: &Entity<SliderState>, cx: &mut TestAppContext| {
        state.read_with(cx, |state, _| state.value().end())
    };
    bench.press("tab", cx);
    bench.press("right", cx);
    assert_eq!(value(&live, cx), 51.);
    // The disabled one is no stop.
    bench.press("tab", cx);
    bench.press("right", cx);
    assert_eq!(value(&dead, cx), 50.);
    bench.update(cx, |window, cx| {
        window.click_at("live", point(px(20.), px(7.)), cx);
        window.click_at("dead", point(px(20.), px(7.)), cx);
    });
    assert_eq!((value(&live, cx), value(&dead, cx)), (10., 50.));
}

#[gpui_kit::test]
fn a_drag_moves_the_thumb_from_anywhere_on_it(cx: &mut TestAppContext) {
    for style in [
        tavo::style(),
        pcpanel::style(),
        Style::plain(&Theme::default()),
    ] {
        let (bench, [live, _]) = sliders(style, cx);
        let start = bounds("live", &bench, cx).origin + point(px(0.), px(7.));
        // On the thumb, then on the track.
        for (from, to) in [(100., 160.), (30., 120.)] {
            bench.drag(
                start + point(px(from), px(0.)),
                start + point(px(to), px(0.)),
                cx,
            );
            let value = live.read_with(cx, |state, _| state.value().end());
            assert_eq!(value, to / 2.);
        }
    }
}

#[gpui_kit::test]
fn a_ring_goes_when_the_pointer_can_do_nothing_more(cx: &mut TestAppContext) {
    let (state, off) = (
        cx.new(|_| SliderState::new().default_value(50.)),
        Rc::new(Cell::new(false)),
    );
    let build = {
        let off = off.clone();
        move || {
            let slider = Slider::new(&state).disabled(off.get());
            div().id("slider").test_support().w(px(200.)).child(slider)
        }
    };
    let bench = open(tavo::style(), build, cx);
    // Something around the thumb of 14.
    let ringed = |cx: &mut TestAppContext| {
        bench.settle(cx);
        let middle = bounds("slider", &bench, cx).center();
        bench.update(cx, |window, _| {
            let middle = middle.scale(window.scale_factor());
            let quads = window.painted_quads().into_iter();
            quads
                .filter(|quad| hex(quad.border_color) & 0xff != 0)
                .any(|quad| {
                    let wide = quad.bounds.size.width.0 / window.scale_factor();
                    quad.bounds.contains(&middle) && (15. ..30.).contains(&wide)
                })
        })
    };
    let at = |x: f32, cx: &mut TestAppContext| {
        bounds("slider", &bench, cx).origin + point(px(x), px(10.))
    };
    let (thumb, away) = (at(100., cx), at(100., cx) + point(px(0.), px(100.)));
    let send = |event: PlatformInput, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
    };
    let to = |position, cx: &mut TestAppContext| {
        let event = MouseMoveEvent {
            position,
            ..MouseMoveEvent::default()
        };
        send(PlatformInput::MouseMove(event), cx);
    };
    to(thumb, cx);
    assert!(ringed(cx));
    // Disabled under the pointer.
    off.set(true);
    bench.update(cx, |window, _| window.refresh());
    assert!(!ringed(cx));
    to(away, cx);
    off.set(false);
    bench.update(cx, |window, _| window.refresh());
    assert!(!ringed(cx));
    // Another button, let go outside.
    to(thumb, cx);
    let (button, click_count) = (MouseButton::Right, 1);
    let down = MouseDownEvent {
        button,
        position: thumb,
        click_count,
        ..MouseDownEvent::default()
    };
    send(PlatformInput::MouseDown(down), cx);
    to(away, cx);
    let up = MouseUpEvent {
        button,
        position: away,
        click_count,
        ..MouseUpEvent::default()
    };
    send(PlatformInput::MouseUp(up), cx);
    // The press gave it the focus, which has the ring as well.
    bench.update(cx, |window, cx| window.blur(cx));
    assert!(!ringed(cx));
}
