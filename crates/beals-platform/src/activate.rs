//! Bringing a window to the front, and asking one to close.

use std::time::Duration;
use std::{fmt, io};

use crate::{Unsupported, WindowId, platform};

/// How [`activate`] goes about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activate {
    /// Restores the window first if it is minimized. Without it a minimized window gets the focus and stays
    /// minimized.
    pub restore: bool,
    /// Taps Alt first. Windows lets a program change the window in front only if the user is using that
    /// program, or has just pressed Alt. So an app in the background needs it. One that gets the user's keys
    /// itself, such as a switcher with a keyboard hook, doesn't: its hook would see the tap too.
    ///
    /// No menu opens from it. It does nothing while the window in front belongs to an elevated program and this
    /// process isn't elevated.
    pub tap_alt: bool,
    /// How long to wait for the window to be in front. 200 ms is plenty for an app that isn't busy.
    pub wait: Duration,
}

/// Why a window didn't come to the front. It says nothing of the window itself.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActivateError {
    /// It has closed.
    Closed,
    /// Its app isn't responding, so nothing was tried.
    Hung,
    /// Another window was still in front when the time was over. Windows may flash its taskbar button instead.
    NotInFront,
    Unsupported(Unsupported),
}

impl fmt::Display for ActivateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ActivateError::Closed => f.write_str("the window has closed"),
            ActivateError::Hung => f.write_str("the window isn't responding"),
            ActivateError::NotInFront => f.write_str("the window didn't come to the front"),
            ActivateError::Unsupported(why) => why.fmt(f),
        }
    }
}

impl std::error::Error for ActivateError {}

/// Brings `window` to the front, or the dialog that its app has open over it, and waits until it is there.
/// It never waits for the window's app, only for at most `how.wait`.
///
/// # Errors
/// Why it isn't in front. `Unsupported` off Windows.
pub fn activate(window: WindowId, how: Activate) -> Result<(), ActivateError> {
    platform::activate(window, how)
}

/// Asks `window` to close, as its X would, and doesn't wait for it: the app may ask the user something first,
/// or stay open.
///
/// # Errors
/// - `ResourceBusy`: the window is disabled, which is how an open dialog turns off the X of the window below it.
///   Apps don't expect the request then.
/// - `PermissionDenied`: it belongs to an elevated program, and this process isn't elevated.
/// - `Unsupported`: any OS but Windows.
/// - Anything else: the OS's error, such as for a window that has closed.
pub fn close_window(window: WindowId) -> io::Result<()> {
    platform::close_window(window)
}
