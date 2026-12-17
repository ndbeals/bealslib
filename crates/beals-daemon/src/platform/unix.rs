//! Unix process setup, and inspecting and killing a process by PID for `force_stop`.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::io;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime};

use rustix::process::{Pid, Signal};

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

    /// When the process started: boot time plus its start in clock ticks after boot.
    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", self.pid))?;
        let system = std::fs::read_to_string("/proc/stat")?;
        start_time(&stat, &system, rustix::param::clock_ticks_per_second()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "unreadable process start time")
        })
    }

    pub(crate) fn kill(self) -> io::Result<()> {
        rustix::process::pidfd_send_signal(&self.fd, Signal::KILL)?;
        Ok(())
    }
}

/// The start time from `/proc/<pid>/stat` (field 22, ticks after boot) and `/proc/stat`'s
/// `btime` (boot time, whole seconds since the epoch).
// shortcut: btime is whole seconds, so the result may be up to 1 s early; a reused PID started
// within that second of the PID file write still needs the exe name to match to pass.
#[cfg(target_os = "linux")]
fn start_time(stat: &str, system: &str, hz: u64) -> Option<SystemTime> {
    // The command name (field 2) is in parentheses and may itself hold spaces or parentheses.
    let after_comm = &stat[stat.rfind(')')? + 1..];
    let ticks: u64 = after_comm.split_whitespace().nth(22 - 3)?.parse().ok()?;
    let btime: u64 = system
        .lines()
        .find_map(|l| l.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    let after_boot =
        Duration::from_secs(ticks / hz) + Duration::from_nanos((ticks % hz) * 1_000_000_000 / hz);
    Some(SystemTime::UNIX_EPOCH + Duration::from_secs(btime) + after_boot)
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

    pub(crate) fn image(&self) -> io::Result<PathBuf> {
        libproc::proc_pid::pidpath(self.0.as_raw_pid())
            .map(PathBuf::from)
            .map_err(io::Error::other)
    }

    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        let info: libproc::bsd_info::BSDInfo =
            libproc::proc_pid::pidinfo(self.0.as_raw_pid(), 0).map_err(io::Error::other)?;
        let micros = Duration::from_micros(info.pbi_start_tvusec);
        Ok(SystemTime::UNIX_EPOCH + Duration::from_secs(info.pbi_start_tvsec) + micros)
    }

    pub(crate) fn kill(self) -> io::Result<()> {
        rustix::process::kill_process(self.0, Signal::KILL)?;
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn force_start_time_parses_a_command_name_with_spaces_and_parentheses() {
        let mut fields = vec!["0"; 52 - 2];
        fields[22 - 3] = "250";
        let stat = format!("42 (a) b (c) {}", fields.join(" "));
        let system = "cpu  1 2 3\nbtime 1000\nprocesses 5\n";
        let want = SystemTime::UNIX_EPOCH + Duration::from_millis(1_002_500);
        assert_eq!(start_time(&stat, system, 100), Some(want));
    }
}
