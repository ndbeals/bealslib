//! OS-neutral focus, window lists, session events, processes, user and priority.
//!
//! Windows has the implementations; on other OSes the neutral calls return [`Unsupported`], except
//! [`user_id`] and [`is_elevated`]. No `windows`-crate type appears in a public signature.

mod platform;
mod types;
mod user;

#[cfg(windows)]
pub use platform::windows;
pub use types::{App, EventKind, Report, Unsupported, WindowId};
pub use user::{is_elevated, user_id};
