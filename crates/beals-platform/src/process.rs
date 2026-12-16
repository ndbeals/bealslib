//! Processes: opened by pid, and listed.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[cfg(feature = "processes")]
use crate::Unsupported;
use crate::platform;

/// A running process, from the process list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    /// The file name ("cs2.exe"), which the list gives even for a protected process.
    pub name: String,
}

/// Every running process.
#[cfg(feature = "processes")]
pub fn processes() -> Result<Vec<ProcessEntry>, Unsupported> {
    platform::entries()
}

/// A process opened by pid. Holding it keeps the pid from being reused for another process. Off
/// Windows every method returns `io::ErrorKind::Unsupported`.
pub struct Process(platform::Process);

impl Process {
    /// Opens `pid` to query and end it; if the OS denies ending it, to query only.
    pub fn open(pid: u32) -> io::Result<Process> {
        platform::Process::open(pid).map(Process)
    }

    /// The full path of the process's program.
    pub fn exe(&self) -> io::Result<PathBuf> {
        self.0.exe()
    }

    /// When the process started.
    pub fn started(&self) -> io::Result<SystemTime> {
        self.0.started()
    }

    /// Ends the process (exit code 1) only if its program is `exe`. The path is read through this
    /// handle, so a pid reused since the listing ends nothing else. Windows compares ignoring case.
    /// True if it ended the process.
    pub fn end_if_same(&self, exe: &Path) -> io::Result<bool> {
        self.0.end_if_same(exe)
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[cfg(feature = "processes")]
    #[test]
    fn processes_is_unsupported() {
        assert!(processes().is_err());
    }

    #[test]
    fn process_open_is_unsupported() {
        assert_eq!(
            Process::open(1).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
    }
}
