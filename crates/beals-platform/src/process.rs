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
    /// The file name ("game2.exe"), which the list gives even for a protected process.
    pub name: String,
}

/// Every running process.
///
/// # Errors
/// `Unsupported` off Windows.
#[cfg(feature = "processes")]
pub fn processes() -> Result<Vec<ProcessEntry>, Unsupported> {
    platform::entries()
}

/// The full path of the program running as `pid`, read through a handle opened for querying only.
/// Unlike [`Process::open`] it never asks for the right to end the process, which anti-cheat
/// software watches for, so use it when all that is needed is a name.
///
/// # Errors
/// The OS error when the process can't be opened or its path read (it is gone, or access is
/// denied even for querying); `Unsupported` off Windows.
pub fn exe_of_pid(pid: u32) -> io::Result<PathBuf> {
    platform::Process::query(pid)?.exe()
}

/// A process opened by pid. Holding it keeps the pid from being reused for another process. Off
/// Windows every method returns `io::ErrorKind::Unsupported`.
pub struct Process(platform::Process);

impl Process {
    /// Opens `pid` to query and end it; if the OS denies ending it, to query only.
    ///
    /// # Errors
    /// The OS error when the process can't be opened at all (it is gone, or access is denied
    /// even for querying); `Unsupported` off Windows.
    pub fn open(pid: u32) -> io::Result<Process> {
        platform::Process::open(pid).map(Process)
    }

    /// Whether the OS gave [`Process::open`] the right to end the process; false if only to query it.
    #[must_use]
    pub fn can_end(&self) -> bool {
        self.0.can_end()
    }

    /// The full path of the process's program.
    ///
    /// # Errors
    /// The OS error when the path can't be read (the process has ended, or access is denied).
    pub fn exe(&self) -> io::Result<PathBuf> {
        self.0.exe()
    }

    /// When the process started.
    ///
    /// # Errors
    /// The OS error when the start time can't be read (the process has ended, or access is
    /// denied).
    pub fn started(&self) -> io::Result<SystemTime> {
        self.0.started()
    }

    /// Ends the process (exit code 1) only if its program is `exe`. The path is read through this
    /// handle, so a pid reused since the listing ends nothing else. Windows compares ignoring case.
    /// True if it ended the process.
    ///
    /// # Errors
    /// The OS error when the path can't be read, or when ending the process fails (such as access
    /// denied).
    pub fn end_if_same(&self, exe: &Path) -> io::Result<bool> {
        self.0.end_if_same(exe)
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn exe_of_pid_names_this_process() {
        assert_eq!(
            exe_of_pid(std::process::id()).unwrap(),
            std::env::current_exe().unwrap()
        );
    }

    #[test]
    fn exe_of_pid_fails_for_a_pid_that_does_not_exist() {
        assert!(exe_of_pid(u32::MAX - 3).is_err());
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
    fn exe_of_pid_is_unsupported() {
        assert_eq!(
            exe_of_pid(1).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }

    #[test]
    fn process_open_is_unsupported() {
        assert_eq!(
            Process::open(1).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
    }
}
