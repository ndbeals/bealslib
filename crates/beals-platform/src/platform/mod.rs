//! The OS's side of the neutral calls.

#[cfg(unix)]
mod unix;
#[cfg(not(windows))]
mod unsupported;
#[cfg(windows)]
pub mod windows;

#[cfg(unix)]
pub(crate) use unix::{is_elevated, user_id};
#[cfg(windows)]
pub(crate) use windows::{is_elevated, user_id};
