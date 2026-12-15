//! Finding, spawning and supervising a per-instance background daemon.

mod exe;
mod platform;
mod spawn;

pub use exe::{ExeError, ExeSpec, daemon_exe, find_exe};
#[cfg(windows)]
pub use spawn::start_via_task;
pub use spawn::{Started, daemon_command, spawn_detached};
