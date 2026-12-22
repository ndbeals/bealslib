//! OS-neutral focus, window lists, session events, processes, user and priority.
//!
//! Windows has the implementations; on other OSes the neutral calls return [`Unsupported`], except
//! [`user_id`] and [`is_elevated`]. No `windows`-crate type appears in a documented signature.
//!
//! The README below is checked as doc tests when every feature is on (`mise run test`).
#![cfg_attr(
    all(
        feature = "focus",
        feature = "session",
        feature = "windows-list",
        feature = "processes",
        feature = "priority"
    ),
    doc = include_str!("../README.md")
)]

mod backend;
#[cfg(feature = "focus")]
mod focus;
#[cfg(feature = "session")]
mod idle;
#[cfg(all(feature = "windows-list", any(windows, test)))]
mod kept;
mod platform;
#[cfg(feature = "priority")]
mod priority;
mod process;
#[cfg(feature = "session")]
mod session;
mod types;
mod user;
mod watch;
#[cfg(feature = "windows-list")]
mod windows_list;

pub use backend::{Backends, backends};
#[cfg(feature = "focus")]
pub use focus::{FocusFilter, Focused, focused, watch_focus};
#[cfg(feature = "session")]
pub use idle::idle_time;
#[cfg(windows)]
pub use platform::windows;
#[cfg(feature = "priority")]
pub use priority::{make_thread_urgent, raise_process};
#[cfg(feature = "processes")]
pub use process::processes;
pub use process::{Process, ProcessEntry, exe_of_pid};
#[cfg(feature = "session")]
pub use session::{SessionEvent, watch_session};
pub use types::{App, EventKind, Report, Unsupported, WindowId};
pub use user::{is_elevated, user_id};
pub use watch::{ENDING_HOLD_LIMIT, Hold, SLEEP_HOLD_LIMIT, Watch};
#[cfg(feature = "windows-list")]
pub use windows_list::{Window, WindowEvent, app_windows, watch_windows};
