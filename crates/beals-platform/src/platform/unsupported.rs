//! Off Windows the neutral calls return `Unsupported`, unless there is nothing to do.

use std::io;
use std::path::{Path, PathBuf};
#[cfg(all(any(feature = "icons", feature = "session"), not(target_os = "linux")))]
use std::time::Duration;
use std::time::SystemTime;

#[cfg(all(feature = "icons", not(target_os = "linux")))]
use crate::Icon;
#[cfg(feature = "input")]
use crate::Input;
#[cfg(feature = "monitors")]
use crate::Monitor;
#[cfg(feature = "processes")]
use crate::ProcessEntry;
#[cfg(all(feature = "processes", not(target_os = "linux")))]
use crate::ProcessStats;
#[cfg(any(
    feature = "focus",
    feature = "monitors",
    feature = "processes",
    all(feature = "icons", not(target_os = "linux"))
))]
use crate::Unsupported;
#[cfg(all(feature = "windows-list", not(target_os = "linux")))]
use crate::Watch;
#[cfg(any(
    feature = "focus",
    feature = "monitors",
    all(feature = "icons", not(target_os = "linux"))
))]
use crate::WindowId;
#[cfg(feature = "focus")]
use crate::{Activate, ActivateError};
#[cfg(all(feature = "session", not(target_os = "linux")))]
use crate::{App, SessionEvent};
#[cfg(all(feature = "focus", not(target_os = "linux")))]
use crate::{FocusFilter, Focused};
#[cfg(all(feature = "windows-list", not(target_os = "linux")))]
use crate::{Window, WindowEvent};

/// No process can be opened here, so there is no value to call the methods on.
pub(crate) enum Process {}

impl Process {
    pub(crate) fn open(_pid: u32) -> io::Result<Process> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn query(_pid: u32) -> io::Result<Process> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn can_end(&self) -> bool {
        match *self {}
    }

    pub(crate) fn exe(&self) -> io::Result<PathBuf> {
        match *self {}
    }

    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        match *self {}
    }

    pub(crate) fn end_if_same(&self, _exe: &Path) -> io::Result<bool> {
        match *self {}
    }
}

/// Output reaches the terminal here without it.
pub(crate) fn attach_parent_console() {}

/// `sudo` and `pkexec` need a terminal or an agent, and which one is there is the app's to know.
pub(crate) fn run_elevated(_program: &Path, _args: &[&str]) -> io::Result<i32> {
    Err(io::ErrorKind::Unsupported.into())
}

/// There is no elevated process of the user's own to start it from: `sudo` makes it root's.
pub(crate) fn start_unelevated(_: &Path, _: &[&str], _: &Path) -> io::Result<u32> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(feature = "input")]
pub(crate) fn send_input(_: &[Input<'_>]) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(feature = "focus")]
pub(crate) fn activate(_: WindowId, _: Activate) -> Result<(), ActivateError> {
    Err(ActivateError::Unsupported(Unsupported { tried: vec![] }))
}

#[cfg(feature = "focus")]
pub(crate) fn close_window(_: WindowId) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(feature = "monitors")]
pub(crate) fn monitors() -> Result<Vec<Monitor>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(feature = "monitors")]
pub(crate) fn monitor_under_mouse() -> Result<Option<Monitor>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(feature = "monitors")]
pub(crate) fn monitor_of_window(_: WindowId) -> Result<Option<Monitor>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

/// Terminals take colour codes here as they are.
pub(crate) fn turn_on_colour() -> bool {
    true
}

#[cfg(all(feature = "processes", not(target_os = "linux")))]
pub(crate) fn process_stats() -> Result<ProcessStats, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(feature = "processes")]
pub(crate) fn entries() -> Result<Vec<ProcessEntry>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "session", not(target_os = "linux")))]
pub(crate) fn watch_session(
    _on: impl FnMut(SessionEvent) + Send + 'static,
) -> Result<Watch, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "session", not(target_os = "linux")))]
pub(crate) fn watch_attention(_on: impl FnMut(App) + Send + 'static) -> Result<Watch, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "session", not(target_os = "linux")))]
pub(crate) fn idle_time() -> Result<Duration, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "windows-list", not(target_os = "linux")))]
pub(crate) fn app_windows() -> Result<Vec<Window>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "windows-list", not(target_os = "linux")))]
pub(crate) fn watch_windows(
    _on: impl FnMut(WindowEvent) + Send + 'static,
) -> Result<Watch, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "focus", not(target_os = "linux")))]
pub(crate) fn focused() -> Result<Option<Focused>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "focus", not(target_os = "linux")))]
pub(crate) fn watch_focus(
    _filter: FocusFilter,
    _on: impl FnMut(Option<Focused>) + Send + 'static,
) -> Result<Watch, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "icons", not(target_os = "linux")))]
pub(crate) fn window_icon(_: WindowId, _: &mut Duration) -> Result<Option<Icon>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "icons", not(target_os = "linux")))]
pub(crate) fn app_icon(_id: &str, _side: u16) -> Result<Option<Icon>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "icons", not(target_os = "linux")))]
pub(crate) fn exe_icon(_exe: &Path, _side: u16) -> Result<Option<Icon>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(feature = "icons", not(target_os = "linux")))]
pub(crate) fn default_icon(_side: u16) -> Result<Option<Icon>, Unsupported> {
    Err(Unsupported { tried: vec![] })
}

#[cfg(all(test, feature = "focus", feature = "session"))]
mod tests {
    #[test]
    fn calls_without_a_backend_are_unsupported_here() {
        const HERE: &str = "not supported on this OS";
        #[cfg(not(target_os = "linux"))]
        {
            assert_eq!(crate::focused().unwrap_err().to_string(), HERE);
            let watch = crate::watch_focus(crate::FocusFilter::All, |_| {});
            assert_eq!(watch.err().unwrap().to_string(), HERE);
            let watch = crate::watch_windows(|_| {});
            assert_eq!(watch.err().unwrap().to_string(), HERE);
            assert_eq!(crate::app_windows().unwrap_err().to_string(), HERE);
            let watch = crate::watch_session(|_| {});
            assert_eq!(watch.err().unwrap().to_string(), HERE);
            let watch = crate::watch_attention(|_| {});
            assert_eq!(watch.err().unwrap().to_string(), HERE);
        }
        let window = crate::WindowId(1);
        let how = crate::Activate {
            restore: true,
            tap_alt: false,
            wait: std::time::Duration::ZERO,
        };
        let refused = crate::activate(window, how).unwrap_err();
        assert_eq!(refused.to_string(), HERE);
        let refused = crate::close_window(window).unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::Unsupported);
        assert_eq!(crate::processes().unwrap_err().to_string(), HERE);
        assert!(crate::user_id().is_ok());
        assert!(crate::is_elevated().is_ok());
    }
}
