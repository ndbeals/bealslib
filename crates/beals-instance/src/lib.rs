//! Per-app instances, config and data folders, and who owns them.

mod app;
mod config_dir;
mod dirs;
mod home;
mod instance;
mod platform;

pub use app::{ActFor, App, MacLayout};
pub use config_dir::{ConfigDir, ConfigDirError};
pub use home::{Home, Owner, Paths};
pub use instance::{Instance, InvalidInstance};
#[cfg(windows)]
pub use platform::windows::user_sid;
