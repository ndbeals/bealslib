//! Unix process setup.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;

/// Makes the child a session leader, so a terminal hangup or the client's exit doesn't reach it.
pub(crate) fn detach(cmd: &mut Command) {
    // SAFETY: `setsid` is async-signal-safe and touches no memory, so it is fine between fork and exec.
    unsafe {
        cmd.pre_exec(|| rustix::process::setsid().map(drop).map_err(io::Error::from));
    }
}
