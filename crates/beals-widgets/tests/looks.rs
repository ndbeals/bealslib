//! The looks of the two apps, against the numbers of their own widgets, and how the widgets behave with them.
#![cfg(not(target_os = "macos"))]

use std::cell::RefCell;
use std::rc::Rc;

use beals_widgets::{Button, Dimmed, Face, Kind, State, Style, set_style, style};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Background, Context, FocusHandle, FontWeight,
    Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Quad, Render, Rgba,
    Styled, TestAppContext, TestSupportExt, Window, WindowOptions, div, linear_color_stop,
    linear_gradient, point, px, rgb, rgba,
};

#[path = "../examples/looks/pcpanel.rs"]
mod pcpanel;
#[path = "../examples/looks/tavo.rs"]
mod tavo;

type Build = Rc<dyn Fn() -> AnyElement>;

struct Page {
    build: Build,
    field: FocusHandle,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // PCPanel-rs's line height, and what a text field would be.
        let field = div().id("field").test_support();
        let field = field.track_focus(&self.field).size(px(10.));
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(20.))
            .p(px(20.))
            .line_height(gpui_kit::relative(1.3))
            .child(field)
            .child((self.build)())
    }
}

struct Bench {
    window: AnyWindowHandle,
    field: FocusHandle,
}

fn open<E: IntoElement>(
    style: Style,
    build: impl Fn() -> E + 'static,
    cx: &mut TestAppContext,
) -> Bench {
    let opened = Rc::new(RefCell::new(None));
    let field = cx.update(|cx| {
        gpui_kit::init(cx);
        set_style(style, cx);
        let field = cx.focus_handle();
        let page = Page {
            build: Rc::new(move || build().into_any_element()),
            field: field.clone(),
        };
        let task = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| page));
        let opened = opened.clone();
        cx.spawn(async move |_| *opened.borrow_mut() = task.await.ok())
            .detach();
        field
    });
    cx.run_until_parked();
    let window = opened.take().expect("the window opened").0;
    let bench = Bench { window, field };
    bench.update(cx, |window, _| window.activate_window());
    bench
}

impl Bench {
    fn update<R>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        let result = cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        });
        cx.run_until_parked();
        result.expect("the window is open")
    }

    /// The box that is painted for the element. `gpui-fast` paints a rounded one in pieces, the corners last.
    fn quad(&self, id: &'static str, cx: &mut TestAppContext) -> Quad {
        self.update(cx, |window, _| {
            let bounds = window.find(id).bounds().scale(window.scale_factor());
            let mut quads = window.painted_quads().into_iter();
            quads
                .rfind(|quad| quad.bounds == bounds)
                .expect("it is painted")
        })
    }

    fn size(&self, id: &'static str, cx: &mut TestAppContext) -> (f32, f32) {
        self.update(cx, |window, _| {
            let size = window.find(id).bounds().size;
            (size.width.into(), size.height.into())
        })
    }

    fn hover(&self, id: &'static str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.hover(id, cx));
    }

    fn press(&self, key: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.press(key, cx));
    }
}

/// As `0xRRGGBBAA`.
fn hex(color: Hsla) -> u32 {
    let Rgba { r, g, b, a } = color.into();
    let bytes = [r, g, b, a].map(|part| (part * 255.).round() as u8);
    u32::from_be_bytes(bytes)
}

fn color(hex: u32) -> Hsla {
    rgba(hex).into()
}

fn fill(hex: u32) -> Option<Background> {
    Some(color(hex).into())
}

fn face(style: &Style, kind: Kind, state: State) -> Face {
    style.button.get(kind).face(state)
}

const REST: State = State {
    hover: false,
    pressed: false,
    selected: false,
    disabled: false,
    loading: false,
};
const HOVER: State = State {
    hover: true,
    ..REST
};
const PRESSED: State = State {
    pressed: true,
    ..HOVER
};
const DISABLED: State = State {
    disabled: true,
    ..REST
};
const ON: State = State {
    selected: true,
    ..REST
};

/// PCPanel-rs's amber, and its hover: each colour's lightness times 1.05.
fn amber(hover: bool) -> Background {
    let [from, to] = [0xffb020, 0xe8870e].map(|hex| {
        let color: Hsla = rgb(hex).into();
        Hsla {
            l: color.l * if hover { 1.05 } else { 1. },
            ..color
        }
    });
    linear_gradient(145., linear_color_stop(from, 0.), linear_color_stop(to, 1.))
}

#[gpui_kit::test]
fn pcpanels_gradient_is_painted_at_rest_and_under_the_pointer(cx: &mut TestAppContext) {
    let build = || {
        let button = Button::new("save").label("Save").kind(Kind::PRIMARY);
        button.on_click(|_, _, _| {})
    };
    let bench = open(pcpanel::style(), build, cx);
    let rest = bench.quad("save", cx);
    assert_eq!(rest.background, amber(false));
    assert_eq!(rest.border_widths.top.0, 0.);
    bench.hover("save", cx);
    let hover = bench.quad("save", cx);
    assert_eq!(hover.background, amber(true));
    assert_ne!(hover.background, rest.background);
    // A held press that moves inside it keeps it.
    bench.update(cx, |window, cx| {
        let at = window.find("save").bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_move(at + point(px(3.), px(1.)), Some(MouseButton::Left), cx);
        window.render_frame(cx);
    });
    assert_eq!(bench.quad("save", cx).background, amber(true));
}

#[test]
fn pcpanels_variants_are_as_in_the_app() {
    let style = pcpanel::style();
    // Fill, text and border at rest; the same under the pointer.
    let none = 0x00000000;
    let lined = [
        (Kind::DEFAULT, [0x14161bff, 0xc7ccd4ff], 0xe9ebf0ff),
        (Kind::GHOST, [none, 0xc7ccd4ff], 0xe9ebf0ff),
        (Kind::DANGER_GHOST, [none, 0xff8a9aff], 0xff8a9aff),
    ];
    for (kind, [rest, text], hover_text) in lined {
        let shape = &style.button.get(kind).shape;
        assert_eq!(shape.border.top, px(1.), "{kind:?}");
        let (at_rest, hover) = (face(&style, kind, REST), face(&style, kind, HOVER));
        assert_eq!((at_rest.fill, hover.fill), (fill(rest), fill(rest)));
        assert_eq!(at_rest.text.map(hex), Some(text), "{kind:?}");
        assert_eq!(at_rest.border.map(hex), Some(0x2a2e37ff), "{kind:?}");
        assert_eq!(hover.text.map(hex), Some(hover_text), "{kind:?}");
        assert_eq!(hover.border.map(hex), Some(0x3a3f4bff), "{kind:?}");
    }
    let primary = face(&style, Kind::PRIMARY, HOVER);
    assert_eq!(primary.text.map(hex), Some(0x1a1206ff));
    let danger = face(&style, Kind::DANGER, REST);
    assert_eq!(danger.fill, fill(0xf25268ff));
    assert_eq!(danger.text.map(hex), Some(0x1a0608ff));
    let hover = face(&style, Kind::DANGER, HOVER).fill;
    let red = color(0xf25268ff);
    let light = Hsla {
        l: red.l * 1.05,
        ..red
    };
    assert_eq!(hover, Some(light.into()));

    for kind in [
        Kind::DEFAULT,
        Kind::PRIMARY,
        Kind::GHOST,
        Kind::DANGER,
        Kind::DANGER_GHOST,
    ] {
        let look = style.button.get(kind);
        let weight = match kind {
            Kind::PRIMARY => FontWeight::SEMIBOLD,
            _ => FontWeight::MEDIUM,
        };
        assert_eq!(look.shape.font.weight, Some(weight));
        assert_eq!(look.shape.radius, px(9.));
        assert_eq!(face(&style, kind, DISABLED).opacity, Some(0.5));
        // No other face when disabled.
        let hovered = State {
            hover: true,
            ..DISABLED
        };
        assert_eq!(face(&style, kind, hovered), face(&style, kind, DISABLED));
    }

    let icon = |state| face(&style, Kind::ICON, state);
    assert_eq!(icon(REST).text.map(hex), Some(0x9ca3afff));
    assert_eq!(icon(REST).border.map(hex), Some(0x23262eff));
    assert_eq!(icon(HOVER).text.map(hex), Some(0xe9ebf0ff));
    assert_eq!(icon(HOVER).fill, fill(0x16181dff));
    assert_eq!(icon(HOVER).border.map(hex), Some(0x23262eff));
    assert_eq!(icon(DISABLED).text.map(hex), Some(0x5f6671ff));
    assert_eq!(icon(DISABLED).opacity, Some(0.35));
}

#[gpui_kit::test]
fn pcpanels_buttons_have_the_apps_sizes(cx: &mut TestAppContext) {
    let build = || {
        let plain = |id, kind| Button::new(id).label("A").kind(kind);
        div()
            .child(plain("default", Kind::DEFAULT))
            .child(plain("primary", Kind::PRIMARY))
            .child(Button::icon_only("icon", IconName::Settings).name("Icon"))
            .child(
                Button::icon_only("small", IconName::Settings)
                    .name("Small")
                    .size(pcpanel::SMALL),
            )
            .child(
                Button::new("square")
                    .icon(IconName::Settings)
                    .name("Square")
                    .size(pcpanel::SQUARE),
            )
    };
    let bench = open(pcpanel::style(), build, cx);
    // A line of 13 * 1.3, 9 above and below, and the border.
    let near = |height: f32, wanted: f32| assert!((height - wanted).abs() < 0.6, "{height}");
    near(bench.size("primary", cx).1, 34.9);
    near(bench.size("default", cx).1, 36.9);
    assert_eq!(bench.size("icon", cx), (34., 34.));
    assert_eq!(bench.size("small", cx), (30., 30.));
    assert_eq!(bench.size("square", cx), (34., 34.));
}

/// A kind; its fill and text at rest; its fill under the pointer and pressed; its height, padding and radius.
type Row = (Kind, [u32; 2], [u32; 2], [f32; 3]);

#[test]
fn tavos_ten_kinds_are_as_in_the_app() {
    let style = tavo::style();
    let none = 0x00000000;
    let [panel, panel_hover, selected] = [0x292e42ff, 0x2d3349ff, 0x2c3045ff];
    let [text, muted, accent, red, ink] =
        [0xc0caf5ff, 0x565f89ff, 0x7aa2f7ff, 0xf7768eff, 0x1a1b26ff];
    let kinds: [Row; 10] = [
        (
            Kind::PRIMARY,
            [accent, ink],
            [0x7aa2f7e6, 0x7aa2f7cc],
            [28., 8., 6.],
        ),
        (
            Kind::DEFAULT,
            [panel, text],
            [panel_hover, panel_hover],
            [28., 8., 6.],
        ),
        (
            Kind::GHOST,
            [none, text],
            [panel, panel_hover],
            [28., 8., 6.],
        ),
        (
            Kind::DANGER_GHOST,
            [none, red],
            [panel, panel_hover],
            [28., 8., 6.],
        ),
        (
            Kind::DANGER,
            [red, ink],
            [0xf7768ee6, 0xf7768ecc],
            [28., 8., 6.],
        ),
        (Kind::LINK, [none, accent], [none, none], [28., 0., 6.]),
        (tavo::QUIET, [none, muted], [none, none], [18., 0., 6.]),
        (
            tavo::ACCENT_GHOST,
            [none, accent],
            [selected, selected],
            [28., 8., 6.],
        ),
        (
            tavo::CHIP,
            [panel, text],
            [panel_hover, selected],
            [20., 6., 2.],
        ),
        (
            tavo::PLAIN_CHIP,
            [none, text],
            [panel, selected],
            [20., 0., 2.],
        ),
    ];
    for (kind, [rest, ink], [hover, pressed], [height, padding, radius]) in kinds {
        let shape = &style.button.get(kind).shape;
        assert_eq!(shape.height, Some(px(height)), "{kind:?}");
        assert_eq!(shape.padding.left, px(padding), "{kind:?}");
        assert_eq!(shape.radius, px(radius), "{kind:?}");
        let is_mono = [tavo::CHIP, tavo::PLAIN_CHIP].contains(&kind);
        let size = if is_mono { 12. } else { 13. };
        assert_eq!(shape.font.size, Some(px(size)), "{kind:?}");
        let is_light = is_mono || kind == tavo::QUIET;
        let weight = if is_light {
            FontWeight::NORMAL
        } else {
            FontWeight::MEDIUM
        };
        assert_eq!(shape.font.weight, Some(weight), "{kind:?}");
        assert_eq!(shape.icon, px(15.));

        let face = |state| face(&style, kind, state);
        assert_eq!(face(REST).fill, fill(rest), "{kind:?}");
        assert_eq!(face(REST).text.map(hex), Some(ink), "{kind:?}");
        assert_eq!(face(HOVER).fill, fill(hover), "{kind:?}");
        assert_eq!(face(PRESSED).fill, fill(pressed), "{kind:?}");
        let lit = if kind == tavo::QUIET { accent } else { ink };
        assert_eq!(face(HOVER).text.map(hex), Some(lit), "{kind:?}");
        let off = if kind == Kind::GHOST { muted } else { ink };
        assert_eq!(face(DISABLED).text.map(hex), Some(off), "{kind:?}");
        assert_eq!(face(DISABLED).opacity, Some(0.5));
        assert_eq!(face(DISABLED).fill, fill(rest), "{kind:?}");
        assert_eq!(face(ON).fill, fill(selected), "{kind:?}");
        assert_eq!(face(ON).text.map(hex), Some(accent), "{kind:?}");
        let underline = (kind == Kind::LINK).then_some(true);
        assert_eq!(face(REST).underline, underline, "{kind:?}");
    }

    let icon = |kind, state| face(&style, kind, state);
    assert_eq!(icon(Kind::ICON, HOVER).text.map(hex), Some(muted));
    assert_eq!(icon(tavo::LIGHTS, HOVER).text.map(hex), Some(text));
    assert_eq!(icon(tavo::COMPACT, HOVER).fill, fill(selected));
    let marked = icon(tavo::MARKED, HOVER);
    assert_eq!(
        (marked.fill, marked.text.map(hex)),
        (fill(selected), Some(text))
    );
    assert_eq!(marked.border.map(hex), Some(accent));
    let border = &style.button.get(tavo::MARKED).shape.border;
    assert_eq!((border.left, border.top), (px(2.), px(0.)));
}

#[gpui_kit::test]
fn tavos_kinds_are_painted_from_their_data(cx: &mut TestAppContext) {
    const KINDS: [(&str, Kind); 10] = [
        ("primary", Kind::PRIMARY),
        ("secondary", Kind::DEFAULT),
        ("ghost", Kind::GHOST),
        ("danger-ghost", Kind::DANGER_GHOST),
        ("destructive", Kind::DANGER),
        ("link", Kind::LINK),
        ("quiet", tavo::QUIET),
        ("accent-ghost", tavo::ACCENT_GHOST),
        ("chip", tavo::CHIP),
        ("plain-chip", tavo::PLAIN_CHIP),
    ];
    let build = || {
        let buttons = KINDS.map(|(id, kind)| Button::new(id).label("Label").kind(kind));
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.))
            .children(buttons)
            .child(
                Button::icon_only("compact", IconName::Undo2)
                    .tooltip("Undo")
                    .kind(tavo::COMPACT),
            )
    };
    let bench = open(tavo::style(), build, cx);
    for (id, kind) in KINDS {
        let look = cx.read(|cx| style(cx).button.get(kind).clone());
        assert_eq!(bench.size(id, cx).1, f32::from(look.shape.height.unwrap()));
        // What has no fill paints no box.
        let is_clear = |face: &Face| face.fill == fill(0x00000000);
        for (state, hover) in [(REST, false), (HOVER, true)] {
            if hover {
                bench.hover(id, cx);
            }
            let face = look.face(state);
            if !is_clear(&face) {
                let quad = bench.quad(id, cx);
                assert_eq!(Some(quad.background), face.fill, "{id} {hover}");
                assert_eq!(quad.border_widths.left.0, 0.);
            }
        }
    }
    assert_eq!(bench.size("compact", cx), (26., 24.));
}

#[gpui_kit::test]
fn a_long_quiet_label_ends_in_its_row(cx: &mut TestAppContext) {
    let build = || {
        let text = "A label that is much longer than the row that it is in";
        let button = |id, kind| Button::new(id).label(text).kind(kind);
        let row = || div().w(px(100.)).flex();
        div()
            .child(row().child(button("quiet", tavo::QUIET)))
            .child(row().child(button("ghost", Kind::GHOST)))
    };
    let bench = open(tavo::style(), build, cx);
    assert_eq!(bench.size("quiet", cx).0, 100.);
    assert!(bench.size("ghost", cx).0 > 100.);
}

/// The buttons that are clicked in `build`, with a log of the clicks.
fn clicked(
    build: impl Fn(&dyn Fn(Button) -> Button) -> AnyElement + 'static,
    style: Style,
    cx: &mut TestAppContext,
) -> (Bench, Rc<RefCell<usize>>) {
    let clicks = Rc::new(RefCell::new(0));
    let log = clicks.clone();
    let build = move || {
        let log = log.clone();
        build(&move |button| {
            let log = log.clone();
            button.on_click(move |_, _, _| *log.borrow_mut() += 1)
        })
    };
    (open(style, build, cx), clicks)
}

#[gpui_kit::test]
fn a_click_enter_and_space_call_the_handler(cx: &mut TestAppContext) {
    let build = |on: &dyn Fn(Button) -> Button| {
        let button = |id| on(Button::new(id).label(id));
        div()
            .child(button("first"))
            .child(button("off").disabled(true))
            .child(button("busy").loading(true))
            .into_any_element()
    };
    let (bench, clicks) = clicked(build, tavo::style(), cx);
    bench.update(cx, |window, cx| window.focus(&bench.field, cx));
    bench.update(cx, |window, cx| window.click("first", cx));
    assert_eq!(*clicks.borrow(), 1);
    // The focus is where it was.
    assert!(bench.update(cx, |window, _| bench.field.is_focused(window)));
    bench.update(cx, |window, cx| window.click("off", cx));
    bench.update(cx, |window, cx| window.click("busy", cx));
    assert_eq!(*clicks.borrow(), 1);

    bench.press("tab", cx);
    let focused = |id: &'static str, cx: &mut TestAppContext| {
        bench.update(cx, |window, _| window.find(id).focused())
    };
    assert_eq!(focused("first", cx), Some(true));
    bench.press("enter", cx);
    bench.press("space", cx);
    assert_eq!(*clicks.borrow(), 3);
    // Past the disabled one.
    bench.press("tab", cx);
    assert_eq!(focused("busy", cx), Some(true));
}

#[gpui_kit::test]
fn pcpanels_loading_button_still_clicks(cx: &mut TestAppContext) {
    let build = |on: &dyn Fn(Button) -> Button| {
        on(Button::new("busy").label("Busy").loading(true)).into_any_element()
    };
    let (bench, clicks) = clicked(build, pcpanel::style(), cx);
    bench.update(cx, |window, cx| window.click("busy", cx));
    assert_eq!(*clicks.borrow(), 1);
}

#[gpui_kit::test]
fn the_ring_shows_for_the_keyboard_only(cx: &mut TestAppContext) {
    let build = |on: &dyn Fn(Button) -> Button| {
        on(Button::new("one").label("One").kind(Kind::PRIMARY)).into_any_element()
    };
    let (bench, _) = clicked(build, pcpanel::style(), cx);
    let has_ring = |cx: &mut TestAppContext| {
        bench.update(cx, |window, _| {
            let mut quads = window.painted_quads().into_iter();
            quads.any(|quad| hex(quad.border_color) == 0xffb02066)
        })
    };
    bench.update(cx, |window, cx| window.click("one", cx));
    assert!(!has_ring(cx));
    bench.press("tab", cx);
    assert!(has_ring(cx));
    // The fill is still there under it.
    bench.update(cx, |window, cx| window.hover("field", cx));
    assert_eq!(bench.quad("one", cx).background, amber(false));
}

#[gpui_kit::test]
fn a_button_has_a_name_and_says_whether_it_is_on(cx: &mut TestAppContext) {
    let build = || {
        let pin = Button::icon_only("pin", IconName::Settings).tooltip("Pin");
        div()
            .child(pin.toggled(true))
            .child(Button::new("named").label("Shown").name("Read out"))
    };
    let bench = open(tavo::style(), build, cx);
    bench.update(cx, |window, _| {
        assert_eq!(window.find("pin").label(), Some("Pin"));
        assert_eq!(window.find("named").label(), Some("Read out"));
    });
    assert_eq!(bench.quad("pin", cx).background, color(0x2c3045ff).into());
}

#[gpui_kit::test]
fn a_disabled_button_is_not_dimmed_twice(cx: &mut TestAppContext) {
    let build = || {
        let off = |id| Button::new(id).label("Off").disabled(true);
        div()
            .child(off("alone"))
            .child(div().opacity(0.5).child(Dimmed::new(off("inside"))))
    };
    let bench = open(tavo::style(), build, cx);
    let fills = ["alone", "inside"].map(|id| bench.quad(id, cx).background);
    assert_eq!(fills[0], fills[1]);
    assert_eq!(fills[0], color(0x292e42ff).opacity(0.5).into());
}

#[gpui_kit::test]
fn one_button_can_differ(cx: &mut TestAppContext) {
    let build = || {
        let button = Button::new("round").label("Round").ml(px(7.));
        button
            .when(true, |button| button.dot(gpui_kit::red()))
            .look(|look| {
                look.shape.radius = px(14.);
                look.rest.fill = Some(gpui_kit::red().into());
            })
    };
    let bench = open(tavo::style(), build, cx);
    let quad = bench.quad("round", cx);
    assert_eq!(quad.background, gpui_kit::red().into());
    let scale = bench.update(cx, |window, _| window.scale_factor());
    assert_eq!(quad.corner_radii.top_left.0, 14. * scale);
    let left: Pixels = bench.update(cx, |window, _| window.find("round").bounds().left());
    assert_eq!(left, px(27.));
}
