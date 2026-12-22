//! Per-app instances, config and data folders, and who owns them.
#![doc = include_str!("../README.md")]

mod app;
mod config_dir;
mod dirs;
mod home;
mod instance;
mod lock;
mod platform;

pub use app::{ActFor, App, MacLayout, WindowsLayout};
pub use config_dir::{ConfigDir, ConfigDirError};
pub use home::{Home, Owner, Paths};
pub use instance::{Instance, InvalidInstance};
pub use lock::{
    InstanceLock, LockError, LockState, acquire, acquire_as, lock_file, open_lock_file, pid_file,
    probe, read_pid,
};

/// The current user's SID (`S-1-5-...`), the per-user part of the endpoint names from
/// `Home::endpoint_name`. Looked up once. Windows only; `Home::user_id` is there on every OS.
///
/// # Errors
/// The OS error when the process token or its SID can't be read.
#[cfg(windows)]
pub fn user_sid() -> std::io::Result<String> {
    beals_platform::user_id()
}

/// Whether this process is elevated (administrator on Windows, root on Unix). A failed check
/// counts as not elevated.
#[must_use]
pub fn is_elevated() -> bool {
    beals_platform::is_elevated().unwrap_or(false)
}
