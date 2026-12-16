//! Per-app instances, config and data folders, and who owns them.

mod app;
mod config_dir;
mod dirs;
mod home;
mod instance;
mod lock;
mod platform;

pub use app::{ActFor, App, MacLayout};
pub use config_dir::{ConfigDir, ConfigDirError};
pub use home::{Home, Owner, Paths};
pub use instance::{Instance, InvalidInstance};
pub use lock::{InstanceLock, LockError, LockState, acquire, lock_file, pid_file, probe, read_pid};
#[cfg(unix)]
pub use platform::unix::is_elevated;
#[cfg(windows)]
pub use platform::windows::{is_elevated, user_sid};
