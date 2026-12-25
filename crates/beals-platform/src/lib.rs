//! OS-neutral focus, window lists, monitors, input, session events, icons, processes, user and priority.
//!
//! Windows has the implementations. Linux has focus, window lists and the idle time on Wayland (wlroots
//! compositors such as Sway, and KDE Plasma), icons from `.desktop` files and session events from logind. On other OSes the neutral calls
//! return [`Unsupported`], except [`user_id`], [`is_elevated`], [`attach_parent_console`],
//! [`stderr_takes_colour`], [`sync_file`] and, on Linux, `process_stats`. No `windows`-crate type appears in a
//! documented signature.
//!
//! The README below is checked as doc tests when every feature is on (`mise run test`).
#![cfg_attr(
    all(
        feature = "focus",
        feature = "icons",
        feature = "input",
        feature = "monitors",
        feature = "session",
        feature = "windows-list",
        feature = "processes",
        feature = "priority"
    ),
    doc = include_str!("../README.md")
)]

#[cfg(feature = "focus")]
mod activate;
#[cfg(feature = "session")]
mod attention;
mod backend;
mod command_line;
mod console;
mod disk;
#[cfg(feature = "focus")]
mod focus;
#[cfg(feature = "icons")]
mod icons;
#[cfg(feature = "session")]
mod idle;
#[cfg(feature = "input")]
mod input;
#[cfg(all(feature = "windows-list", any(windows, test)))]
mod kept;
#[cfg(feature = "monitors")]
mod monitors;
mod platform;
#[cfg(feature = "priority")]
mod priority;
mod process;
#[cfg(feature = "session")]
mod session;
#[cfg(feature = "processes")]
mod stats;
mod types;
mod user;
mod watch;
#[cfg(feature = "windows-list")]
mod windows_list;

#[cfg(feature = "focus")]
pub use activate::{Activate, ActivateError, activate, close_window};
#[cfg(feature = "session")]
pub use attention::watch_attention;
pub use backend::{Backends, backends};
#[doc(hidden)]
pub use command_line::windows_arguments;
pub use console::{attach_parent_console, stderr_takes_colour};
pub use disk::sync_file;
#[cfg(feature = "focus")]
pub use focus::{FocusFilter, Focused, focused, watch_focus};
#[cfg(feature = "icons")]
pub use icons::{Icon, app_icon, default_icon, exe_icon, window_icon};
#[cfg(feature = "session")]
pub use idle::idle_time;
#[cfg(feature = "input")]
pub use input::{Input, MouseButton, send_input};
#[cfg(feature = "monitors")]
pub use monitors::{Area, Monitor, MonitorId, monitor_of_window, monitor_under_mouse, monitors};
#[cfg(unix)]
#[doc(hidden)]
pub use platform::acting_for_user;
#[cfg(windows)]
pub use platform::windows;
#[cfg(feature = "priority")]
pub use priority::{Urgency, make_thread_urgent, raise_process};
#[cfg(feature = "processes")]
pub use process::processes;
pub use process::{Process, ProcessEntry, exe_of_pid};
#[cfg(feature = "session")]
pub use session::{SessionEvent, watch_session};
#[cfg(feature = "processes")]
pub use stats::{ProcessStats, process_stats};
pub use types::{App, EventKind, Report, Unsupported, WindowId};
pub use user::{is_elevated, run_elevated, start_unelevated, user_id};
pub use watch::{ENDING_HOLD_LIMIT, Hold, SLEEP_HOLD_LIMIT, Watch};
#[cfg(feature = "windows-list")]
pub use windows_list::{Window, WindowEvent, app_windows, watch_windows};
