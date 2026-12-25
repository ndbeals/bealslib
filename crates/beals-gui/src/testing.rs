//! A window in a test ([`TestWindow`]), and pictures of a view without a desktop ([`Picture`]).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, AssetSource, Bounds, ElementId, Entity, HeadlessAppContext,
    MouseButton, Pixels, Point, Render, Result, Size, TestAppContext, VisualTestContext, Window,
    WindowBounds, WindowOptions, base, platform, point, px,
};

/// How often what is drawn waits for the frame after it, such as a part that is as wide as another one was.
const FRAMES: usize = 4;

/// A window in a `#[gpui_kit::test]`. Each call draws a frame first, and then lets everything that follows from it
/// happen, so the next one sees its outcome. Tasks that wait for a time don't get it: `cx.executor().advance_clock`.
///
/// For what isn't here, such as a drag, [`TestWindow::update`] gives the window, with `gpui_kit::test::TestWindowExt`.
#[derive(Clone, Copy, Debug)]
pub struct TestWindow {
    handle: AnyWindowHandle,
}

impl From<AnyWindowHandle> for TestWindow {
    /// For a window that the app opened itself.
    fn from(handle: AnyWindowHandle) -> TestWindow {
        TestWindow { handle }
    }
}

impl TestWindow {
    /// Opens a window with this view, and makes it the active one: the others don't tell their inputs that they lost the
    /// focus. What the app sets up, `gpui_kit::init` first, comes before.
    ///
    /// # Panics
    ///
    /// If the window doesn't open.
    pub fn open<V: Render>(
        size: Size<Pixels>,
        cx: &mut TestAppContext,
        view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    ) -> (TestWindow, Entity<V>) {
        let bounds = Bounds::new(point(px(0.), px(0.)), size);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        let opened = Rc::new(RefCell::new(None));
        cx.update(|cx| {
            let task = gpui_kit::open_window(options, cx, view);
            let opened = opened.clone();
            cx.spawn(async move |_| *opened.borrow_mut() = Some(task.await))
                .detach();
        });
        cx.run_until_parked();
        let opened = opened.take().expect("the window has opened");
        let (handle, view) = opened.expect("the window opens");
        let window = TestWindow { handle };
        window.update(cx, |window, _| window.activate_window());
        (window, view)
    }

    #[must_use]
    pub fn handle(&self) -> AnyWindowHandle {
        self.handle
    }

    /// Something in the window.
    ///
    /// # Panics
    ///
    /// As all of these, if the window has closed.
    pub fn update<R>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        let result = cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        });
        cx.run_until_parked();
        result.expect("the window is open")
    }

    /// Draws a frame. What only the one before had is dropped now, and focus listeners run.
    pub fn draw(&self, cx: &mut TestAppContext) {
        self.update(cx, |_, _| ());
    }

    /// Draws until what waits for a frame has had its turn.
    pub fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..FRAMES {
            self.update(cx, |window, cx| window.simulate_next_frame(cx));
        }
        self.draw(cx);
    }

    /// Whether an element with this id is drawn.
    pub fn has(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) -> bool {
        self.update(cx, |window, _| window.try_find(id).is_some())
    }

    /// Whether one of the texts that the view marks with `gpui_kit::base::TestTextExt::test_text` is exactly this. Other
    /// texts can't be seen: ask for the element with [`TestWindow::has`].
    pub fn shows(&self, text: &str, cx: &mut TestAppContext) -> bool {
        !self.texts(text, cx).is_empty()
    }

    /// Where each marked text is that says exactly this. See [`TestWindow::shows`].
    pub fn texts(&self, text: &str, cx: &mut TestAppContext) -> Vec<Bounds<Pixels>> {
        self.update(cx, |window, _| {
            let texts = base::test_support::texts(window);
            let found = texts.iter().filter(|shown| shown.text() == text);
            found.map(|shown| shown.bounds()).collect()
        })
    }

    /// What the input or the dropdown with this label has, as a screen reader says it.
    ///
    /// # Panics
    ///
    /// As all that take an id or a label, if it isn't there or is there twice.
    pub fn text(&self, label: &str, cx: &mut TestAppContext) -> String {
        self.update(cx, |window, _| {
            let found = window.find_by_label(label);
            found.value().unwrap_or_default().to_owned()
        })
    }

    pub fn click(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.click(id, cx));
    }

    /// Clicks what has this accessible label.
    pub fn click_label(&self, label: &str, cx: &mut TestAppContext) {
        let at = self.update(cx, |window, _| window.find_by_label(label).bounds());
        self.click_at(at.center(), cx);
    }

    /// Clicks a place in the window, such as beside a dialog.
    pub fn click_at(&self, at: Point<Pixels>, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| {
            // As a pointer that got there does.
            window.pointer_move(at, None, cx);
            window.pointer_down(at, MouseButton::Left, cx);
            window.pointer_up(at, MouseButton::Left, cx);
        });
    }

    /// Presses a key, such as `"enter"` or `"ctrl-z"`.
    pub fn press(&self, key: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.press(key, cx));
    }

    /// Clicks the input with this label and types over what it has.
    pub fn type_into(&self, label: &str, text: &str, cx: &mut TestAppContext) {
        self.click_label(label, cx);
        self.type_over(text, cx);
    }

    /// Types over what the input with the focus has.
    pub fn type_over(&self, text: &str, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| {
            window.press("secondary-a", cx);
            if text.is_empty() {
                window.press("backspace", cx);
            } else {
                window.input(text, cx);
            }
        });
    }

    /// Takes the focus from whatever has it.
    pub fn blur(&self, cx: &mut TestAppContext) {
        self.update(cx, |window, cx| window.blur(cx));
        self.draw(cx);
    }

    /// Brings another window to the front, and then this one again.
    pub fn switch_away(&self, cx: &mut TestAppContext) {
        VisualTestContext::from_window(self.handle, cx).deactivate_window();
        self.settle(cx);
        self.update(cx, |window, _| window.activate_window());
        self.settle(cx);
    }
}

/// A view that is drawn without a window on a desktop, with the system's fonts and GPU, to save as a PNG.
///
/// Its clock stands still but for [`Picture::wait`], and animations are off, so the same view gives the same picture.
pub struct Picture {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
}

impl Picture {
    /// `init` sets the app up, after `gpui_kit::init`: its theme, fonts and globals. What it gives, `view` gets.
    pub fn open<T, V: Render>(
        size: Size<Pixels>,
        assets: impl AssetSource,
        init: impl FnOnce(&mut App) -> T,
        view: impl FnOnce(T, &mut Window, &mut App) -> Entity<V>,
    ) -> Result<Picture> {
        let mut cx = HeadlessAppContext::with_platform(
            platform::current_text_system(),
            Arc::new(assets),
            platform::current_headless_renderer,
        );
        let ready = cx.update(|cx| {
            gpui_kit::init(cx);
            // Else a picture can catch a control halfway through its animation.
            cx.set_reduce_motion(true);
            init(cx)
        });
        let window = cx.open_window(size, |window, cx| {
            let view = view(ready, window, cx);
            cx.new(|cx| base::Root::new(view, window, cx))
        })?;
        let window = window.into();
        let mut picture = Picture { cx, window };
        // Only an active window shows the focus.
        picture.update(|window, _| window.activate_window())?;
        Ok(picture)
    }

    /// Something in the window, then [`Picture::settle`].
    pub fn update<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> Result<R> {
        let result = (self.cx).update_window(self.window, |_, window, cx| act(window, cx))?;
        self.settle()?;
        Ok(result)
    }

    /// Draws until what waits for a frame has had its turn: some parts are only as wide as they should be in the frame
    /// after the one that measured them.
    pub fn settle(&mut self) -> Result<()> {
        self.cx.run_until_parked();
        for _ in 0..FRAMES {
            self.cx.update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.simulate_next_frame(cx);
            })?;
            self.cx.run_until_parked();
        }
        Ok(())
    }

    /// Lets this much time pass, such as for a tooltip.
    pub fn wait(&mut self, time: Duration) -> Result<()> {
        self.cx.advance_clock(time);
        self.settle()
    }

    /// The picture's pixels, to see whether something changed it.
    pub fn pixels(&mut self) -> Result<Vec<u8>> {
        Ok(self.cx.capture_screenshot(self.window)?.into_raw())
    }

    /// Writes the picture to this file, as a PNG if its name ends so.
    pub fn save(&mut self, to: &Path) -> Result<()> {
        Ok(self.cx.capture_screenshot(self.window)?.save(to)?)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::base::{TestSupportExt, TestTextExt};
    use gpui_kit::component::button::Button;
    use gpui_kit::component::input::{Input, InputEvent, InputState};
    use gpui_kit::component::v_flex;
    use gpui_kit::{
        AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
        SharedString, Styled, Subscription, TestAppContext, Window, div, point, px, size,
    };

    use super::TestWindow;

    struct Page {
        input: Entity<InputState>,
        clicks: usize,
        left: usize,
        _left: Subscription,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let count = cx.listener(|page, _, _, cx| {
                page.clicks += 1;
                cx.notify();
            });
            v_flex()
                .p_4()
                .items_start()
                .child(Input::new(&self.input).aria_label("Name").w(px(200.)))
                .child(Button::new("count").label("Count").on_click(count))
                .children((self.clicks > 0).then(|| {
                    let clicks = SharedString::from(format!("{} clicks", self.clicks));
                    let text = div().id("clicked").test_support();
                    text.child(clicks.clone()).test_text(clicks)
                }))
        }
    }

    fn open(cx: &mut TestAppContext) -> (TestWindow, Entity<Page>) {
        cx.update(gpui_kit::init);
        TestWindow::open(size(px(400.), px(300.)), cx, |window, cx| {
            cx.new(|cx| {
                let input = cx.new(|cx| InputState::new(window, cx).default_value("old"));
                let left = cx.subscribe(&input, |page: &mut Page, _, event, _| {
                    page.left += usize::from(matches!(event, InputEvent::Blur));
                });
                Page {
                    input,
                    clicks: 0,
                    left: 0,
                    _left: left,
                }
            })
        })
    }

    #[gpui_kit::test]
    fn a_click_shows_what_follows_from_it(cx: &mut TestAppContext) {
        let (window, page) = open(cx);
        assert!(!window.has("clicked", cx));
        window.click("count", cx);
        window.click_label("Count", cx);
        assert!(window.has("clicked", cx));
        assert!(window.shows("2 clicks", cx) && !window.shows("2", cx));
        window.click_at(point(px(390.), px(290.)), cx);
        assert_eq!(page.read_with(cx, |page, _| page.clicks), 2);
    }

    #[gpui_kit::test]
    fn an_input_takes_text_and_tells_that_it_was_left(cx: &mut TestAppContext) {
        let (window, page) = open(cx);
        assert_eq!(window.text("Name", cx), "old");
        window.type_into("Name", "new", cx);
        assert_eq!(window.text("Name", cx), "new");
        window.type_over("", cx);
        assert_eq!(window.text("Name", cx), "");
        let left = |cx: &mut TestAppContext| page.read_with(cx, |page, _| page.left);
        assert_eq!(left(cx), 0);
        window.blur(cx);
        assert_eq!(left(cx), 1);
        // Also with a handle that the app got elsewhere.
        let same = TestWindow::from(window.handle());
        same.type_into("Name", "x", cx);
        same.switch_away(cx);
        assert_eq!(left(cx), 2);
    }
}
