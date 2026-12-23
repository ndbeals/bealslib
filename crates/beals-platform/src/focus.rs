//! The window in front, and changes to it.

use crate::{App, Unsupported, Watch, WindowId, platform};

/// The window in front, and the app it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Focused {
    pub window: Option<WindowId>,
    /// `None` when the process can't be named at all (or the window closed since). On Windows the
    /// app's id needs COM: a focus watch's thread has it, and `focused` reads the id only if the
    /// calling thread initialised COM itself.
    pub app: Option<App>,
}

/// Which foreground changes a focus watch reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusFilter {
    /// Every change, including the taskbar, the Start menu and the desktop, and no window at all
    /// (`None`).
    All,
    /// Only windows a task switcher would show (`windows-list`'s rule), an owned dialog counting
    /// as its owner; other changes are dropped.
    AppWindows,
}

/// What is in front now: `None` when no window is.
///
/// # Errors
/// `Unsupported` off Windows and Wayland, or without a backend for this compositor.
pub fn focused() -> Result<Option<Focused>, Unsupported> {
    #[cfg(windows)]
    {
        Ok(platform::focused())
    }
    #[cfg(not(windows))]
    {
        platform::focused()
    }
}

/// Calls `on` with what comes to the front (`None`: no window is), on the watch's own thread,
/// until the `Watch` is dropped. Windows listens for the change, or asks once a second when it
/// can't (the next watch tries to listen again), and then only reports changes. This process's own
/// windows count.
///
/// On Windows that thread has COM (multithreaded apartment), so `on` can't make it single-threaded.
/// While the watch runs, a thread that never initialised COM can use COM too, but only until the
/// `Watch` is dropped: a thread that keeps an interface pointer must initialise COM itself.
///
/// On Wayland, except on KDE, the taskbar, panels and launchers aren't windows: they show as no window
/// (`None`).
///
/// # Errors
/// `Unsupported` off Windows and Wayland, or without a backend for this compositor.
pub fn watch_focus(
    filter: FocusFilter,
    on: impl FnMut(Option<Focused>) + Send + 'static,
) -> Result<Watch, Unsupported> {
    platform::watch_focus(filter, on)
}

/// The window `filter` reports for a change to `window`, or `None` to drop the change.
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the Windows focus watch filters")
)]
pub(crate) fn apply_filter(
    filter: FocusFilter,
    window: WindowId,
    listed_now: impl Fn(WindowId) -> bool,
    root: impl Fn(WindowId) -> WindowId,
) -> Option<WindowId> {
    match filter {
        FocusFilter::All => Some(window),
        FocusFilter::AppWindows => [window, root(window)].into_iter().find(|&w| listed_now(w)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASKBAR: WindowId = WindowId(1);
    const DIALOG: WindowId = WindowId(2);
    const APP: WindowId = WindowId(3);

    fn listed(w: WindowId) -> bool {
        w == APP
    }

    fn root(w: WindowId) -> WindowId {
        if w == DIALOG { APP } else { w }
    }

    #[test]
    fn all_passes_every_window() {
        for w in [TASKBAR, DIALOG, APP] {
            assert_eq!(apply_filter(FocusFilter::All, w, listed, root), Some(w));
        }
    }

    #[test]
    fn app_windows_keeps_a_listed_window() {
        assert_eq!(
            apply_filter(FocusFilter::AppWindows, APP, listed, root),
            Some(APP)
        );
    }

    #[test]
    fn app_windows_moves_a_dialog_to_its_owner() {
        assert_eq!(
            apply_filter(FocusFilter::AppWindows, DIALOG, listed, root),
            Some(APP)
        );
    }

    #[test]
    fn app_windows_drops_the_taskbar() {
        assert_eq!(
            apply_filter(FocusFilter::AppWindows, TASKBAR, listed, root),
            None
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn focus_is_unsupported_here() {
        assert!(focused().is_err());
        assert!(watch_focus(FocusFilter::All, |_| {}).is_err());
    }

    /// Only reads which window is in front.
    #[cfg(windows)]
    #[test]
    fn focused_answers() {
        assert!(focused().is_ok());
    }

    /// Hooks foreground changes, reads none of them, and unhooks.
    #[cfg(windows)]
    #[test]
    #[ignore = "live: hooks the real desktop's foreground changes"]
    fn live_focus_hook_starts_and_stops() {
        use std::sync::mpsc;
        use std::time::Duration;

        let watch = watch_focus(FocusFilter::All, |_| {}).unwrap();
        assert_eq!(watch.backend(), "winevent");
        assert_eq!(crate::backends().focus, Some(Ok("winevent")));
        let (done, dropped) = mpsc::channel();
        std::thread::spawn(move || {
            drop(watch);
            let _ = done.send(());
        });
        dropped
            .recv_timeout(Duration::from_secs(2))
            .expect("dropping the watch took over 2 s");
    }
}
