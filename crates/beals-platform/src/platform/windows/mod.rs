//! The Windows implementation, and `beals_platform::windows` for apps that need the raw handle.

mod console;
#[cfg(feature = "session")]
mod flash;
#[cfg(feature = "focus")]
mod focus;
#[cfg(feature = "windows-list")]
mod hook;
#[cfg(feature = "windows-list")]
mod list;
#[cfg(any(feature = "focus", feature = "session", feature = "windows-list"))]
mod msgloop;
#[cfg(feature = "priority")]
pub(crate) mod priority;
mod process;
#[cfg(feature = "session")]
mod session;
mod user;

use std::io;

use crate::WindowId;

pub use console::attach_parent_console;
#[cfg(feature = "session")]
pub use flash::watch_flash;
#[cfg(feature = "focus")]
pub(crate) use focus::{focused, watch_focus};
#[cfg(feature = "windows-list")]
pub use hook::WindowEventHook;
#[cfg(feature = "windows-list")]
pub(crate) use hook::watch_windows;
#[cfg(feature = "windows-list")]
pub(crate) use list::app_windows;
#[cfg(feature = "windows-list")]
pub use list::{Facts, facts, listed};
#[cfg(feature = "priority")]
pub use priority::raise_gpu_priority;
pub(crate) use process::Process;
#[cfg(feature = "processes")]
pub(crate) use process::entries;
#[cfg(feature = "session")]
pub(crate) use session::watch_session;
pub(crate) use user::{is_elevated, user_id};

/// The raw window handle of `id`, for the app's own `windows` crate version's `HWND`.
pub fn hwnd(id: WindowId) -> isize {
    id.0 as isize
}

/// The `WindowId` of the raw window handle `raw`.
pub fn window_id(raw: isize) -> WindowId {
    WindowId(raw as u64)
}

/// Turns what the `windows` crate reports into an `io::Error` with the Win32 code, so callers
/// can tell a sharing violation or an existing name from other failures. (The crate's own
/// conversion keeps the whole HRESULT, whose Win32 errors look like `0x8007xxxx`.)
pub(crate) fn io_error(e: ::windows::core::Error) -> io::Error {
    let code = e.code().0 as u32;
    if code >> 16 == 0x8007 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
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
