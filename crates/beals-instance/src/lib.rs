//! Per-app instances, config and data folders, and who owns them.
#![doc = include_str!("../README.md")]

mod app;
mod config_dir;
mod dirs;
mod home;
mod instance;
mod lock;
mod platform;

pub use app::{ActFor, App, MacLayout};
#[cfg(windows)]
pub use beals_platform::user_id as user_sid;
pub use config_dir::{ConfigDir, ConfigDirError};
pub use home::{Home, Owner, Paths};
pub use instance::{Instance, InvalidInstance};
pub use lock::{
    InstanceLock, LockError, LockState, acquire, acquire_as, lock_file, pid_file, probe, read_pid,
};

/// Whether this process is elevated (administrator on Windows, root on Unix). A failed check
/// counts as not elevated.
#[must_use]
pub fn is_elevated() -> bool {
    beals_platform::is_elevated().unwrap_or(false)
}
