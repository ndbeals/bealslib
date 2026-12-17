//! Finding, spawning and supervising a per-instance background daemon.
#![doc = include_str!("../README.md")]

mod client;
mod exe;
mod force;
pub mod plan;
mod platform;
mod shutdown;
mod spawn;

pub use client::{
    CompatError, Connect, DEFAULT_START_TIMEOUT, DEFAULT_STOP_TIMEOUT, DEFAULT_TRAY_WAIT, Daemon,
    EXIT_ALREADY_RUNNING, StartError, StartOptions, StopError, StopOptions, StopOutcome,
    connect_or_start, ensure_compatible, protocol_compatible, stop_daemon, wait_stopped,
};
pub use exe::{ExeError, ExeSpec, daemon_exe, find_exe};
pub use force::force_stop;
pub use shutdown::{Shutdown, on_os_signals};
#[cfg(windows)]
pub use spawn::start_via_task;
pub use spawn::{Started, daemon_command, spawn_detached};
