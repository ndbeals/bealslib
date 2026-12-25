//! The OS's side of the neutral calls.

#[cfg(unix)]
pub mod acting_for_user;
#[cfg(all(target_os = "linux", feature = "icons"))]
mod linux_icons;
#[cfg(all(target_os = "linux", feature = "processes"))]
mod linux_stats;
#[cfg(all(target_os = "linux", feature = "session"))]
mod logind;
#[cfg(unix)]
mod unix;
#[cfg(not(windows))]
mod unsupported;
#[cfg(all(target_os = "linux", feature = "windows-list"))]
mod wayland;
#[cfg(windows)]
pub mod windows;

#[cfg(all(target_os = "linux", feature = "icons"))]
pub(crate) use linux_icons::{app_icon, default_icon, exe_icon, window_icon};
#[cfg(all(target_os = "linux", feature = "processes"))]
pub(crate) use linux_stats::process_stats;
#[cfg(all(target_os = "linux", feature = "session"))]
pub(crate) use logind::watch_session;
#[cfg(unix)]
pub(crate) use unix::{is_elevated, user_id};
#[cfg(all(not(windows), feature = "processes"))]
pub(crate) use unsupported::entries;
#[cfg(all(not(any(windows, target_os = "linux")), feature = "processes"))]
pub(crate) use unsupported::process_stats;
#[cfg(all(not(windows), feature = "input"))]
pub(crate) use unsupported::send_input;
#[cfg(not(windows))]
pub(crate) use unsupported::{
    Process, attach_parent_console, run_elevated, start_unelevated, turn_on_colour,
};
#[cfg(all(not(windows), feature = "focus"))]
pub(crate) use unsupported::{activate, close_window};
#[cfg(all(not(any(windows, target_os = "linux")), feature = "icons"))]
pub(crate) use unsupported::{app_icon, default_icon, exe_icon, window_icon};
#[cfg(all(not(any(windows, target_os = "linux")), feature = "windows-list"))]
pub(crate) use unsupported::{app_windows, watch_windows};
#[cfg(all(not(any(windows, target_os = "linux")), feature = "focus"))]
pub(crate) use unsupported::{focused, watch_focus};
#[cfg(all(not(any(windows, target_os = "linux")), feature = "session"))]
pub(crate) use unsupported::{idle_time, watch_attention, watch_session};
#[cfg(all(not(windows), feature = "monitors"))]
pub(crate) use unsupported::{monitor_of_window, monitor_under_mouse, monitors};
#[cfg(all(target_os = "linux", feature = "windows-list"))]
pub(crate) use wayland::{app_windows, watch_windows};
#[cfg(all(target_os = "linux", feature = "focus"))]
pub(crate) use wayland::{focused, watch_focus};
#[cfg(all(target_os = "linux", feature = "session"))]
pub(crate) use wayland::{idle_time, watch_attention};
#[cfg(all(windows, feature = "input"))]
pub(crate) use windows::send_input;
#[cfg(windows)]
pub(crate) use windows::{
    Process, attach_parent_console, is_elevated, run_elevated, start_unelevated, turn_on_colour,
    user_id,
};
#[cfg(all(windows, feature = "focus"))]
pub(crate) use windows::{activate, close_window, focused, watch_focus};
#[cfg(all(windows, feature = "icons"))]
pub(crate) use windows::{app_icon, default_icon, exe_icon, window_icon};
#[cfg(all(windows, feature = "windows-list"))]
pub(crate) use windows::{app_windows, watch_windows};
#[cfg(all(windows, feature = "processes"))]
pub(crate) use windows::{entries, process_stats};
#[cfg(all(windows, feature = "session"))]
pub(crate) use windows::{idle_time, watch_attention, watch_session};
#[cfg(all(windows, feature = "monitors"))]
pub(crate) use windows::{monitor_of_window, monitor_under_mouse, monitors};
