//! User and elevation on Unix (moved from beals-instance).

use std::io;

/// The effective uid in decimal.
pub(crate) fn user_id() -> io::Result<String> {
    Ok(rustix::process::geteuid().as_raw().to_string())
}

/// Whether the effective uid is 0. Never fails.
pub(crate) fn is_elevated() -> io::Result<bool> {
    Ok(rustix::process::geteuid().is_root())
}
