//! What this process uses of the machine.

use std::time::Duration;

use crate::{Unsupported, platform};

/// What this process uses. `None` is a number the OS doesn't have or that couldn't be read: a 0
/// would look like a reading.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive] // another OS may have other numbers
pub struct ProcessStats {
    /// Bytes of it in RAM now (the working set on Windows).
    pub memory: Option<u64>,
    /// The most bytes it has had in RAM.
    pub peak_memory: Option<u64>,
    /// Bytes that no other process can share, in RAM or not.
    pub private_memory: Option<u64>,
    /// CPU time of all its threads in its own code, since it started.
    pub cpu_user: Option<Duration>,
    /// CPU time of all its threads in the OS's code, since it started.
    pub cpu_kernel: Option<Duration>,
    pub threads: Option<u64>,
    /// Open handles; on Linux open file descriptors.
    pub handles: Option<u64>,
    /// Windows GDI objects (bitmaps, brushes, fonts).
    pub gdi_objects: Option<u64>,
    /// Windows USER objects (windows, menus, hooks).
    pub user_objects: Option<u64>,
}

/// This process's memory, CPU time, threads and handles. On Windows the thread count comes from a
/// snapshot of every process, so don't call it in a tight loop.
///
/// # Errors
/// `Unsupported` on an OS other than Windows and Linux. A single number that can't be read is `None` instead.
pub fn process_stats() -> Result<ProcessStats, Unsupported> {
    platform::process_stats()
}

#[cfg(all(test, not(any(windows, target_os = "linux"))))]
mod tests {
    #[test]
    fn stats_are_unsupported_here() {
        assert!(super::process_stats().is_err());
    }
}
