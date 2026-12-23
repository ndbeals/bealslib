//! The windows a task switcher would show, and events about them.

use std::fmt;
use std::time::SystemTime;

use crate::{App, Unsupported, Watch, WindowId, platform};

/// What happened to a window. Only top-level windows, and on Windows never this process's own; read the
/// window again for its details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowEvent {
    /// Came to the front.
    Focused(WindowId),
    /// Created, shown, or moved to or from another virtual desktop: check it again.
    Appeared(WindowId),
    /// Destroyed or hidden. A destroy isn't checked for being top-level, so the id may never
    /// have been a top-level window.
    Gone(WindowId),
    TitleChanged(WindowId),
    /// Minimized, restored, moved or resized. On Wayland only minimized, maximized or fullscreen, or the
    /// other way: it doesn't tell where a window is.
    DetailsChanged(WindowId),
}

/// A window a task switcher would show.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Window {
    pub id: WindowId,
    pub app: App,
    /// Private: never log it.
    pub title: String,
    pub minimized: bool,
    /// `None` when the desktop can't be read (on Windows, when the calling thread didn't initialise
    /// COM itself; on Wayland, except on KDE).
    pub on_current_desktop: Option<bool>,
    /// The process's start time, so a reused id is told apart.
    pub started: Option<SystemTime>,
}

// By hand, so a log of a `Window` never holds the title.
impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window")
            .field("id", &self.id)
            .field("app", &self.app)
            .field("title", &"<private>")
            .field("minimized", &self.minimized)
            .field("on_current_desktop", &self.on_current_desktop)
            .field("started", &self.started)
            .finish()
    }
}

/// The windows a task switcher would show, front first: in z-order on Windows and KDE; on other Wayland
/// compositors, which have no z-order to read, the most recently focused first, since the process's
/// first call here. A window that closes while it is read is left out.
///
/// On Wayland `started` is `None`, and except on KDE `on_current_desktop`, `App::pid` and `App::exe` too. The
/// first call connects to the compositor and waits for it, at most 1 s; the connection then stays open.
///
/// On Windows, `App::id` and `on_current_desktop` are read only if the calling thread initialised
/// COM itself (any apartment): sharing another thread's multithreaded apartment isn't enough.
///
/// # Errors
/// `Unsupported` off Windows and Wayland, or without a backend for this compositor.
pub fn app_windows() -> Result<Vec<Window>, Unsupported> {
    platform::app_windows()
}

/// Calls `on` with each window event, on the watch's own thread, until the `Watch` is dropped.
/// Events that come while `on` runs wait for it to return; one that comes again while it waits is
/// delivered once. On Windows that thread has COM (single-threaded apartment).
///
/// # Errors
/// `Unsupported` off Windows and Wayland, without a backend for this compositor, or when the event hook
/// can't be installed.
pub fn watch_windows(on: impl FnMut(WindowEvent) + Send + 'static) -> Result<Watch, Unsupported> {
    platform::watch_windows(on)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_debug_hides_the_title() {
        let window = Window {
            id: WindowId(1),
            app: App {
                pid: Some(2),
                exe: None,
                name: "x.exe".into(),
                id: None,
            },
            title: "secret title".into(),
            minimized: false,
            on_current_desktop: None,
            started: None,
        };
        let shown = format!("{window:?}");
        assert!(
            shown.contains("<private>") && !shown.contains("secret"),
            "{shown}"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn windows_are_unsupported_here() {
        assert!(app_windows().is_err());
        assert!(watch_windows(|_| {}).is_err());
    }

    /// Only reads, and prints counts only: titles are private.
    #[cfg(windows)]
    #[test]
    #[ignore = "live: reads the real desktop's windows"]
    fn live_app_windows_lists_something() {
        let windows = app_windows().unwrap();
        let count = |f: &dyn Fn(&Window) -> bool| windows.iter().filter(|w| f(w)).count();
        println!(
            "{} windows; minimized: {}, desktop known: {}, with a path: {}, an app id: {}, a start time: {}",
            windows.len(),
            count(&|w| w.minimized),
            count(&|w| w.on_current_desktop.is_some()),
            count(&|w| w.app.exe.is_some()),
            count(&|w| w.app.id.is_some()),
            count(&|w| w.started.is_some()),
        );
        // `assert!` without values, because they'd include titles.
        assert!(windows.iter().all(|w| w.app.pid.is_some()));
    }

    /// Hooks window events, reads none of them, and unhooks.
    #[cfg(windows)]
    #[test]
    #[ignore = "live: hooks the real desktop's window events"]
    fn live_window_hook_installs_and_unhooks() {
        use std::sync::mpsc;
        use std::time::Duration;

        let watch = watch_windows(|_| {}).unwrap();
        assert_eq!(watch.backend(), "winevent");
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
