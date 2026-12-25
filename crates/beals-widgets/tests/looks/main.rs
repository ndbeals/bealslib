//! The looks of the two apps, against the numbers of their own widgets, and how the widgets behave with them.
#![cfg(not(target_os = "macos"))]

use std::cell::RefCell;
use std::rc::Rc;

use beals_widgets::{Style, set_style};
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Background, Bounds, Context, Div, ElementId,
    FocusHandle, Hsla, InteractiveElement, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    PlatformInput, Point, Quad, Render, Rgba, Stateful, Styled, TestAppContext, TestSupportExt,
    VisualTestContext, Window, WindowOptions, div, px, rgba,
};

mod button;
mod card_banner;
mod checkbox;
mod colour_picker;
mod controls;
mod diagram;
mod dialog;
mod input;
mod key_recorder;
mod menu;
mod middle_scroll;
mod notice;
mod picker;
mod plain;
mod popover;
mod press;
mod row;
mod rule_editor;
mod select;
mod slider;
mod switch_segmented;
mod tag;

#[path = "../../examples/looks/pcpanel.rs"]
mod pcpanel;
#[path = "../../examples/looks/tavo.rs"]
mod tavo;

type Build = Rc<dyn Fn() -> AnyElement>;

struct Page {
    build: Build,
    field: FocusHandle,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // What a text field would be.
        let field = div().id("field").test_support();
        let field = field.track_focus(&self.field).size(px(10.));
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(20.))
            .p(px(20.))
            .child(field)
            .child((self.build)())
    }
}

/// PCPanel-rs's line height, for the whole window as in the app: dialogs and notices aren't in the page.
struct Lines;

impl Render for Lines {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl RootPlugin for Lines {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, _: &mut App) {
        surface.style().text.line_height = Some(gpui_kit::relative(1.3));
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
        // Once: again, the kit's bindings would go over those of our widgets.
        if !cx.has_global::<Theme>() {
            gpui_kit::init(cx);
            Root::register_plugin::<Lines>(cx, |_, _| Lines);
        }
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

    /// Brings another window to the front, and then this one again.
    fn switch_away(&self, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.window, cx).deactivate_window();
        self.settle(cx);
        self.update(cx, |window, _| window.activate_window());
        self.settle(cx);
    }

    /// Lets what moves come to rest.
    fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..60 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(20));
            self.update(cx, |window, cx| window.simulate_next_frame(cx));
        }
    }

    /// The box that is painted for the element. `gpui-fast` paints a rounded one in pieces, the corners last.
    fn quad(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) -> Quad {
        self.update(cx, |window, _| {
            let bounds = window.find(id).bounds().scale(window.scale_factor());
            let mut quads = window.painted_quads().into_iter();
            quads
                .rfind(|quad| quad.bounds == bounds)
                .expect("it is painted")
        })
    }

    /// The fill and the border of the box that is painted for the element. `gpui-fast` paints them apart.
    fn boxed(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) -> (u32, u32) {
        let bounds = self.update(cx, |window, _| window.find(id).bounds());
        let quads = self.painted(bounds, cx);
        let fills = quads.iter().filter_map(|quad| quad.background.as_solid());
        let fill = fills.map(hex).rfind(|fill| fill & 0xff != 0);
        let mut borders = quads.iter().map(|quad| hex(quad.border_color));
        let border = borders.rfind(|border| border & 0xff != 0);
        (fill.unwrap_or(0), border.unwrap_or(0))
    }

    /// All that is painted with exactly these bounds.
    fn painted(&self, bounds: Bounds<Pixels>, cx: &mut TestAppContext) -> Vec<Quad> {
        self.update(cx, |window, _| {
            let bounds = bounds.scale(window.scale_factor());
            let quads = window.painted_quads().into_iter();
            quads.filter(|quad| quad.bounds == bounds).collect()
        })
    }

    fn size(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) -> (f32, f32) {
        self.update(cx, |window, _| {
            let size = window.find(id).bounds().size;
            (size.width.into(), size.height.into())
        })
    }

    fn hover(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.hover(id, cx));
    }

    fn press(&self, key: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.press(key, cx));
    }

    /// Presses the left button at `from` and lets go at `to`, with a frame after each move.
    fn drag(&self, from: Point<Pixels>, to: Point<Pixels>, cx: &mut TestAppContext) {
        let (button, click_count) = (MouseButton::Left, 1);
        let moves = [from, from + (to - from) / 2., to].map(|position| {
            let pressed_button = (position != from).then_some(button);
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button,
                ..MouseMoveEvent::default()
            })
        });
        let [over, half, whole] = moves;
        let down = PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: from,
            click_count,
            ..MouseDownEvent::default()
        });
        let up = PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: to,
            click_count,
            ..MouseUpEvent::default()
        });
        for event in [over, down, half, whole, up] {
            self.update(cx, |window, cx| {
                window.dispatch_event(event, cx);
            });
        }
    }

    /// Holds the key down for some repeats, then lets go.
    fn hold(&self, key: &'static str, cx: &mut TestAppContext) {
        let keystroke = Keystroke::parse(key).unwrap();
        for is_held in [false, true, true, true, true, true, true] {
            let down = KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            };
            self.update(cx, |window, cx| {
                window.dispatch_event(PlatformInput::KeyDown(down), cx);
            });
        }
        self.update(cx, |window, cx| {
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        });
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

/// Reports of handlers, in order.
type Log = Rc<RefCell<Vec<String>>>;
