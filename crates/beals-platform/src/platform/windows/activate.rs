//! Switching to a window and asking one to close (alt-tab `activate.rs`; the Alt tap is PCPanel-rs's).
#![allow(unsafe_code)]

use std::io;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    GetLastActivePopup, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, PostMessageW,
    SW_RESTORE, SetForegroundWindow, ShowWindowAsync, WM_CLOSE,
};

use super::focus::foreground;
use super::input::send_input;
use super::list::root_owner;
use super::{io_error, raw};
use crate::{Activate, ActivateError, Input, WindowId};

/// How often it looks whether the window is in front.
const POLL: Duration = Duration::from_millis(5);

fn exists(window: WindowId) -> bool {
    // SAFETY: a plain query. A handle that isn't a window gives false.
    unsafe { IsWindow(Some(raw(window))) }.as_bool()
}

pub(crate) fn activate(window: WindowId, how: Activate) -> Result<(), ActivateError> {
    if !exists(window) {
        return Err(ActivateError::Closed);
    }
    let target = raw(window);
    // SAFETY: a plain query. Without a popup it gives the window it was given.
    let popup = unsafe { GetLastActivePopup(target) };
    // SAFETY: a plain query. A window that has closed isn't visible.
    let top = if unsafe { IsWindowVisible(popup) }.as_bool() {
        popup
    } else {
        target
    };
    // SAFETY: a plain query, which Windows answers without asking the window.
    let hung = |window| unsafe { IsHungAppWindow(window) }.as_bool();
    if hung(target) || hung(top) {
        return Err(ActivateError::Hung);
    }
    // SAFETY: a plain query. A window that has closed isn't minimized.
    if how.restore && unsafe { IsIconic(target) }.as_bool() {
        // SAFETY: this only posts the request, so a slow window can't hold us up. It fails if the window has
        // closed.
        let _ = unsafe { ShowWindowAsync(target, SW_RESTORE) };
    }
    // Read before the wait: a closed window has no root owner, and neither has "no window in front", so later
    // one could be taken for the other. The popup's is the same.
    let root = root_owner(window);
    if how.tap_alt {
        // If it fails, so does the switch, and the wait tells.
        let _ = tap_alt();
    }
    // Its result isn't reliable, so the wait looks at what is really in front.
    // SAFETY: a request to Windows with a handle. It fails if the window has closed.
    let _ = unsafe { SetForegroundWindow(top) };
    wait_in_front(window, root, how.wait)
}

/// Waits until the window in front has the root owner `root`. Only reads.
fn wait_in_front(window: WindowId, root: WindowId, wait: Duration) -> Result<(), ActivateError> {
    let start = Instant::now();
    loop {
        if !exists(window) {
            return Err(ActivateError::Closed);
        }
        if foreground().map(root_owner) == Some(root) {
            return Ok(());
        }
        if start.elapsed() >= wait {
            return Err(ActivateError::NotInFront);
        }
        sleep(POLL);
    }
}

/// The key between is an unassigned one: Alt alone would open the menu of the window in front.
fn tap_alt() -> io::Result<()> {
    let key = |vk, down| Input::Key { vk, down };
    let (alt, no_key) = (0x12, 0xE8);
    send_input(&[
        key(alt, true),
        key(no_key, true),
        key(no_key, false),
        key(alt, false),
    ])
}

pub(crate) fn close_window(window: WindowId) -> io::Result<()> {
    // SAFETY: a plain query. A window that has closed isn't enabled either.
    if exists(window) && !unsafe { IsWindowEnabled(raw(window)) }.as_bool() {
        return Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            "the window is disabled, probably by a dialog of its own",
        ));
    }
    // SAFETY: a posted message, never sent, so a hung window can't block us. It fails if the window has closed.
    unsafe { PostMessageW(Some(raw(window)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(io_error)
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WINDOW_EX_STYLE,
        WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    use super::*;
    use crate::platform::windows::window_id;

    /// A window of this thread's own, never shown, so it never takes focus.
    fn hidden_window() -> (HWND, WindowId) {
        // SAFETY: a built-in class and plain arguments.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        (window, window_id(window.0 as isize))
    }

    fn destroy(window: HWND) {
        // SAFETY: this thread made the window.
        unsafe { DestroyWindow(window) }.unwrap();
    }

    fn was_asked_to_close(window: HWND) -> bool {
        let mut msg = MSG::default();
        // SAFETY: `msg` is a live local, and this thread made the window.
        unsafe { PeekMessageW(&raw mut msg, Some(window), WM_CLOSE, WM_CLOSE, PM_REMOVE) }.as_bool()
    }

    #[test]
    fn a_window_a_dialog_disabled_is_not_asked_to_close() {
        let (window, id) = hidden_window();
        // Control: the same window, enabled, gets the message.
        assert!(close_window(id).is_ok() && was_asked_to_close(window));
        // SAFETY: this thread made the window.
        let _ = unsafe { EnableWindow(window, false) };
        let refused = close_window(id).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::ResourceBusy);
        assert!(!was_asked_to_close(window));
        destroy(window);
        assert!(close_window(id).is_err());
    }

    #[test]
    fn a_window_that_closes_during_the_wait_never_counts_as_in_front() {
        let (window, id) = hidden_window();
        let wait = |root| wait_in_front(id, root, Duration::ZERO);
        assert_eq!(wait(root_owner(id)), Err(ActivateError::NotInFront));
        destroy(window);
        assert_eq!(wait(root_owner(id)), Err(ActivateError::Closed));
        // The window in front now, whatever it is: the closed one still wins.
        let front = foreground().map_or(id, root_owner);
        assert_eq!(wait(front), Err(ActivateError::Closed));
    }
}
