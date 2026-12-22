//! Unix process setup, and inspecting and killing a process by PID for `force_stop`.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(target_os = "macos")]
use std::time::{Duration, SystemTime};

use rustix::process::Pid;

use crate::Started;

/// Makes the child a session leader, so a terminal hangup or the client's exit doesn't reach it.
pub(crate) fn detach(cmd: &mut Command) {
    // SAFETY: between fork and exec only async-signal-safe work is allowed. `setsid` is, and the
    // closure captures nothing, takes no lock and doesn't allocate, not even for an error (an
    // `io::Error` from an OS code is a plain number).
    unsafe {
        cmd.pre_exec(|| rustix::process::setsid().map(drop).map_err(io::Error::from));
    }
}

fn rustix_pid(pid: u32) -> io::Result<Pid> {
    i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("invalid pid {pid}")))
}

/// A process opened by PID through a pidfd: the kill goes to exactly this process, even if its
/// PID is reused after the checks.
#[cfg(target_os = "linux")]
pub(crate) struct Proof {
    pid: u32,
    fd: std::os::fd::OwnedFd,
}

#[cfg(target_os = "linux")]
impl Proof {
    pub(crate) fn open(pid: u32) -> io::Result<Proof> {
        let fd =
            rustix::process::pidfd_open(rustix_pid(pid)?, rustix::process::PidfdFlags::empty())?;
        Ok(Proof { pid, fd })
    }

    /// The process's executable; ends in ` (deleted)` when the file was replaced since.
    pub(crate) fn image(&self) -> io::Result<PathBuf> {
        std::fs::read_link(format!("/proc/{}/exe", self.pid))
    }

    /// Whether the process holds an exclusive lock on the open file `lock`.
    pub(crate) fn holds(&self, lock: &std::fs::File) -> io::Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let lock = lock.metadata()?;
        let process = PathBuf::from(format!("/proc/{}", self.pid));
        for entry in std::fs::read_dir(process.join("fdinfo"))? {
            let entry = entry?;
            // One closed since it was listed isn't the lock.
            if std::fs::read_to_string(entry.path())
                .is_ok_and(|text| crate::force::has_exclusive_flock(&text))
                && std::fs::metadata(process.join("fd").join(entry.file_name()))
                    .is_ok_and(|open| (open.dev(), open.ino()) == (lock.dev(), lock.ino()))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn kill(self) -> io::Result<()> {
        rustix::process::pidfd_send_signal(&self.fd, rustix::process::Signal::KILL)?;
        Ok(())
    }
}

/// A process found by PID. macOS has no pidfd, so a small PID-reuse race remains between the
/// checks and the kill.
#[cfg(target_os = "macos")]
pub(crate) struct Proof(Pid);

#[cfg(target_os = "macos")]
impl Proof {
    pub(crate) fn open(pid: u32) -> io::Result<Proof> {
        rustix_pid(pid).map(Proof)
    }

    /// The process's executable, or only its name when the file was replaced or deleted since: it has
    /// no path then. The name is cut to 31 bytes, so a longer one isn't recognised.
    pub(crate) fn image(&self) -> io::Result<PathBuf> {
        use std::os::unix::ffi::OsStringExt;
        if let Ok(path) = libproc::proc_pid::pidpath(self.0.as_raw_pid()) {
            return Ok(path.into());
        }
        let info = self.info()?;
        let name = info.pbi_name.iter().map(|c| c.to_ne_bytes()[0]);
        let name = name.take_while(|&b| b != 0).collect();
        Ok(std::ffi::OsString::from_vec(name).into())
    }

    fn info(&self) -> io::Result<libproc::bsd_info::BSDInfo> {
        libproc::proc_pid::pidinfo(self.0.as_raw_pid(), 0).map_err(io::Error::other)
    }

    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        let info = self.info()?;
        let micros = Duration::from_micros(info.pbi_start_tvusec);
        Ok(SystemTime::UNIX_EPOCH + Duration::from_secs(info.pbi_start_tvsec) + micros)
    }

    /// The real uid, not the effective one: a setuid program's effective uid isn't its starter's.
    pub(crate) fn real_uid(&self) -> io::Result<u32> {
        Ok(self.info()?.pbi_ruid)
    }

    pub(crate) fn kill(self) -> io::Result<()> {
        rustix::process::kill_process(self.0, rustix::process::Signal::KILL)?;
        Ok(())
    }
}

/// Nothing here can prove which process holds the lock on other Unix systems, so `open` always
/// refuses, and with it `force_stop`.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) struct Proof(std::convert::Infallible);

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl Proof {
    pub(crate) fn open(pid: u32) -> io::Result<Proof> {
        rustix_pid(pid)?;
        Err(io::ErrorKind::Unsupported.into())
    }

    pub(crate) fn image(&self) -> io::Result<PathBuf> {
        match self.0 {}
    }

    pub(crate) fn started(&self) -> io::Result<std::time::SystemTime> {
        match self.0 {}
    }

    pub(crate) fn kill(self) -> io::Result<()> {
        match self.0 {}
    }
}

/// Whether SIGHUP is ignored, as `nohup` leaves it: listening for it would undo that.
pub(crate) fn hangup_ignored() -> bool {
    // SAFETY: `sigaction` is plain data (integers and a handler address); all-zero is a valid value.
    let mut old: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: with a null new action the call changes nothing and only fills `old`, a live local.
    let rc = unsafe { libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut old) };
    rc == 0 && old.sa_sigaction == libc::SIG_IGN
}

// The autostart entry `name`: no backend yet. A systemd user unit (`systemctl --user`) and a launchd
// agent (`launchctl`) belong here, one function for each method of `Autostart`, which has checked the
// name, the program and the arguments.

pub(crate) fn register_entry(
    _name: &str,
    _program: &Path,
    _args: &[&str],
    _elevated: bool,
) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn unregister_entry(_name: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn entry_registered(_name: &str) -> io::Result<bool> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(crate) fn start_entry(_name: &str) -> io::Result<Started> {
    Err(io::ErrorKind::Unsupported.into())
}
