//! Windows: inspecting and killing a process by PID, for `force_stop`, and running a scheduled task.

use std::io;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::SystemTime;

use beals_platform::Process;

/// A process opened by PID. Its open handle pins the process object, so its PID can't be reused
/// for another process until this is dropped.
pub(crate) struct Proof(Process);

impl Proof {
    /// Opens `pid` for querying and terminating. One we may only query is refused here already, so
    /// it counts as unverified and the kill isn't tried.
    pub(crate) fn open(pid: u32) -> io::Result<Proof> {
        let process = Process::open(pid)?;
        if !process.can_end() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Proof(process))
    }

    /// Full path of the process's executable.
    pub(crate) fn image(&self) -> io::Result<PathBuf> {
        self.0.exe()
    }

    /// When the process was created.
    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        self.0.started()
    }

    /// Ends the process with exit code 1, through the handle that was checked.
    pub(crate) fn kill(self) -> io::Result<()> {
        if self.0.end_if_same(&self.0.exe()?)? {
            Ok(())
        } else {
            Err(io::Error::other("the process's program was renamed"))
        }
    }
}

/// Runs the scheduled task `name` (`schtasks /run`), without a console.
pub(crate) fn start_entry(name: &str) -> io::Result<()> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let status = Command::new("schtasks")
        .args(["/run", "/tn", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "schtasks /run exited with {status}"
        )));
    }
    Ok(())
}
