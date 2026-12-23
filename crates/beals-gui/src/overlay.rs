//! A window that floats over the others, such as a switcher or a volume display.

use gpui_kit::{
    Bounds, DisplayId, Pixels, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
};

#[cfg(windows)]
mod windows;

/// Options for a transparent popup at `bounds` that doesn't take the focus when it opens and that the user can't
/// move or resize. It draws at full rate, though it is rarely the active window. Change what differs on the result,
/// such as `show`.
///
/// On Windows a click on it still activates it and takes the focus, unless it is [`click_through`].
///
/// On Wayland the compositor places windows. An overlay there is a layer-shell surface, which is another
/// [`WindowKind`].
#[must_use]
pub fn overlay_options(bounds: Bounds<Pixels>, display: Option<DisplayId>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: display,
        kind: WindowKind::PopUp,
        titlebar: None,
        focus: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        // It is rarely the active window, so GPUI's limit for inactive ones (about 30 fps) would apply.
        inactive_frame_interval: None,
        ..WindowOptions::default()
    }
}

/// Takes away the border and shadow that Windows draws around a popup. Does nothing on other systems.
///
/// Call it where the window's view is built, in `open_window`.
///
/// # Errors
///
/// If Windows refuses. The window still works, with its frame.
pub fn remove_frame(window: &Window) -> Result<(), String> {
    #[cfg(windows)]
    return windows::remove_frame(window);
    #[cfg(not(windows))]
    {
        let _ = window;
        Ok(())
    }
}

/// Lets clicks through to what is under the window. **Only on Windows:** on other systems this does nothing, and the
/// window takes the clicks.
///
/// Call it where the window's view is built, in `open_window`.
///
/// # Errors
///
/// If Windows refuses. The window may then take the clicks, or not be visible.
pub fn click_through(window: &Window) -> Result<(), String> {
    #[cfg(windows)]
    return windows::click_through(window);
    #[cfg(not(windows))]
    {
        let _ = window;
        Ok(())
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use gpui_kit::{AppContext as _, Bounds, Empty, TestAppContext, point, px, size};

    use super::{click_through, overlay_options, remove_frame};

    #[gpui_kit::test]
    async fn an_overlay_opens_where_asked(cx: &mut TestAppContext) {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(300.), px(100.)));
        let options = overlay_options(bounds, None);
        // GPUI's test windows ignore these two.
        assert!(!options.focus);
        assert_eq!(options.inactive_frame_interval, None);
        let task = cx.update(|cx| {
            cx.open_window(options, |window, cx| {
                assert_eq!(remove_frame(window), Ok(()));
                assert_eq!(click_through(window), Ok(()));
                cx.new(|_| Empty)
            })
        });
        let window = task.await.unwrap();
        let opened = window.update(cx, |_, window, _| window.bounds()).unwrap();
        assert_eq!(opened, bounds);
    }
}
