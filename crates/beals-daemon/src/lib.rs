//! Finding, spawning and supervising a per-instance background daemon.
#![doc = include_str!("../README.md")]

mod autostart;
mod client;
mod exe;
mod force;
mod holder;
pub mod plan;
mod platform;
mod shutdown;
mod spawn;
mod supervise;

pub use autostart::Autostart;
pub use client::{
    CompatError, Connect, DEFAULT_START_TIMEOUT, DEFAULT_STOP_TIMEOUT, DEFAULT_TRAY_WAIT, Daemon,
    EXIT_ALREADY_RUNNING, StartError, StartOptions, StopError, StopOptions, StopOutcome,
    compatible_within, connect_or_start, ensure_compatible, protocol_compatible, stop_daemon,
    wait_stopped,
};
pub use exe::{ExeError, ExeSpec, daemon_exe, find_exe};
pub use force::force_stop;
pub use shutdown::{Shutdown, on_os_signals};
pub use spawn::{Started, daemon_command, spawn_detached};
pub use supervise::{
    CRASH_LIMIT, CRASH_WINDOW, CrashLoop, Down, Ended, Supervisor, is_crash, run_restarting,
};
