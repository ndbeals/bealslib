//! The looks of the two apps, against the numbers of their own widgets, and how the widgets behave with them.
#![cfg(not(target_os = "macos"))]

use std::cell::RefCell;
use std::rc::Rc;

use beals_widgets::{Style, set_style};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Background, Bounds, Context, ElementId,
    FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Quad, Render, Rgba,
    Styled, TestAppContext, TestSupportExt, Window, WindowOptions, div, px, rgba,
};

mod button;
mod colour_picker;
mod menu;
mod popover;
mod select;
mod switch_segmented;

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
