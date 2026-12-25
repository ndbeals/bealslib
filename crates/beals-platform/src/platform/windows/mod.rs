//! The Windows implementation, and `beals_platform::windows` for apps that need the raw handle.

#[cfg(feature = "focus")]
mod activate;
#[cfg(any(feature = "icons", feature = "windows-list"))]
mod com;
mod console;
mod elevate;
#[cfg(feature = "session")]
mod flash;
#[cfg(feature = "focus")]
mod focus;
#[cfg(feature = "session")]
mod hidden;
#[cfg(feature = "windows-list")]
mod hook;
#[cfg(feature = "icons")]
mod icons;
#[cfg(feature = "session")]
mod idle;
#[cfg(feature = "input")]
mod input;
#[cfg(feature = "windows-list")]
mod list;
mod main_loop;
#[cfg(feature = "monitors")]
mod monitors;
#[cfg(any(feature = "focus", feature = "session", feature = "windows-list"))]
mod msgloop;
#[cfg(feature = "priority")]
pub(crate) mod priority;
mod process;
#[cfg(feature = "session")]
mod session;
#[cfg(feature = "processes")]
mod stats;
mod unelevated;
mod user;

use std::io;

#[cfg(feature = "monitors")]
use crate::MonitorId;
use crate::WindowId;

#[cfg(feature = "focus")]
pub(crate) use activate::{activate, close_window};
pub(crate) use console::{attach_parent_console, turn_on_colour};
pub(crate) use elevate::run_elevated;
#[cfg(feature = "session")]
pub(crate) use flash::watch_attention;
#[cfg(feature = "focus")]
pub(crate) use focus::{focused, watch_focus};
#[cfg(feature = "windows-list")]
pub use hook::WindowEventHook;
#[cfg(feature = "windows-list")]
pub(crate) use hook::watch_windows;
#[cfg(feature = "icons")]
pub(crate) use icons::{app_icon, default_icon, exe_icon, window_icon};
#[cfg(feature = "session")]
pub(crate) use idle::idle_time;
#[cfg(feature = "input")]
pub(crate) use input::send_input;
#[cfg(feature = "windows-list")]
pub(crate) use list::app_windows;
#[cfg(feature = "windows-list")]
pub use list::{Facts, FactsReader, facts, listed};
pub use main_loop::{LoopHandle, MessageLoop};
#[cfg(feature = "monitors")]
pub(crate) use monitors::{monitor_of_window, monitor_under_mouse, monitors};
#[cfg(feature = "priority")]
pub use priority::raise_gpu_priority;
pub(crate) use process::Process;
#[cfg(feature = "processes")]
pub(crate) use process::entries;
#[cfg(feature = "session")]
pub(crate) use session::watch_session;
#[cfg(feature = "processes")]
pub(crate) use stats::process_stats;
pub(crate) use unelevated::start_unelevated;
#[doc(hidden)]
pub use user::owner_id;
pub(crate) use user::{is_elevated, user_id};

/// The raw window handle of `id`, for the app's own `windows` crate version's `HWND`.
#[must_use]
pub fn hwnd(id: WindowId) -> isize {
    // Sign-extended by `window_id`, so it narrows back exactly; anything else isn't a handle here
    // and reads as the null window.
    isize::try_from(id.0.cast_signed()).unwrap_or(0)
}

/// The raw monitor handle of `id`, for the app's own `windows` crate version's `HMONITOR`. On Windows it is also
/// GPUI's `DisplayId`.
#[cfg(feature = "monitors")]
#[must_use]
pub fn hmonitor(id: MonitorId) -> isize {
    hwnd(WindowId(id.0))
}

#[cfg(any(feature = "icons", feature = "monitors", feature = "windows-list"))]
fn raw(window: WindowId) -> ::windows::Win32::Foundation::HWND {
    ::windows::Win32::Foundation::HWND(hwnd(window) as *mut std::ffi::c_void)
}

/// The `WindowId` of the raw window handle `raw`.
#[must_use]
pub fn window_id(raw: isize) -> WindowId {
    // `isize` is at most 64 bits wide, so the conversion always succeeds.
    WindowId(i64::try_from(raw).unwrap_or_default().cast_unsigned())
}

/// The size of `T` for the `u32` size fields of Win32 structs and calls.
pub(crate) fn size_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).expect("a Win32 struct is under 4 GiB")
}

/// Turns what the `windows` crate reports into an `io::Error` with the Win32 code, so callers
/// can tell a sharing violation or an existing name from other failures. (The crate's own
/// conversion keeps the whole HRESULT, whose Win32 errors look like `0x8007xxxx`.)
///
/// Only for this workspace's other crates, which use the same `windows` version.
#[doc(hidden)]
#[must_use]
pub fn io_error(e: ::windows::core::Error) -> io::Error {
    let code = e.code().0.cast_unsigned();
    if code >> 16 == 0x8007 {
        io::Error::from_raw_os_error((code & 0xFFFF).cast_signed())
    } else {
        io::Error::other(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hwnd_round_trips() {
        assert_eq!(hwnd(window_id(-2)), -2);
        assert_eq!(hwnd(window_id(0x7fff_1234)), 0x7fff_1234);
    }
}
