//! The OS's side of the neutral calls.

#[cfg(unix)]
mod unix;
#[cfg(not(windows))]
mod unsupported;
#[cfg(windows)]
pub mod windows;

#[cfg(unix)]
pub(crate) use unix::{is_elevated, user_id};
#[cfg(not(windows))]
pub(crate) use unsupported::Process;
#[cfg(all(not(windows), feature = "processes"))]
pub(crate) use unsupported::entries;
#[cfg(all(not(windows), feature = "windows-list"))]
pub(crate) use unsupported::{app_windows, watch_windows};
#[cfg(all(not(windows), feature = "focus"))]
pub(crate) use unsupported::{focused, watch_focus};
#[cfg(all(not(windows), feature = "session"))]
pub(crate) use unsupported::{idle_time, watch_session};
#[cfg(all(windows, feature = "processes"))]
pub(crate) use windows::entries;
#[cfg(windows)]
pub(crate) use windows::{Process, is_elevated, user_id};
#[cfg(all(windows, feature = "windows-list"))]
pub(crate) use windows::{app_windows, watch_windows};
#[cfg(all(windows, feature = "focus"))]
pub(crate) use windows::{focused, watch_focus};
#[cfg(all(windows, feature = "session"))]
pub(crate) use windows::{idle_time, watch_session};
