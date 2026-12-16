//! Inspecting and killing a process by PID on Windows, for `force_stop`.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
};
use windows::core::PWSTR;

/// A process opened by PID. The open handle pins the process object, so its PID can't be reused
/// for another process until the handle is closed.
pub(crate) struct Proof(HANDLE);

impl Drop for Proof {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a handle this struct owns exclusively (returned by OpenProcess and
        // never closed elsewhere); closing it once here is the contract.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Proof {
    /// Opens `pid` for querying and terminating.
    pub(crate) fn open(pid: u32) -> io::Result<Proof> {
        // SAFETY: OpenProcess takes plain values and returns an owned handle on success, which
        // `Proof` takes over.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                false,
                pid,
            )
        }?;
        Ok(Proof(handle))
    }

    /// Full path of the process's executable.
    pub(crate) fn image(&self) -> io::Result<PathBuf> {
        let mut len = 32 * 1024u32;
        let mut buf = vec![0u16; len as usize];
        // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION; `buf` is a live
        // writable buffer of `len` u16s, and the call writes the used length back to `len`.
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &raw mut len,
            )
        }?;
        buf.truncate(len as usize);
        Ok(PathBuf::from(OsString::from_wide(&buf)))
    }

    /// When the process was created.
    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        // FILETIME counts 100 ns intervals since 1601-01-01 (UTC).
        const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION; the four pointers
        // are distinct live locals the call writes one FILETIME each to.
        unsafe { GetProcessTimes(self.0, created, exited, kernel, user) }?;
        let ft = times[0];
        let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
        Ok(SystemTime::UNIX_EPOCH
            + Duration::from_nanos(ticks.saturating_sub(UNIX_EPOCH_AS_FILETIME) * 100))
    }

    /// Ends the process with exit code 1.
    pub(crate) fn kill(self) -> io::Result<()> {
        // SAFETY: the handle is open with PROCESS_TERMINATE and owned by `self`.
        unsafe { TerminateProcess(self.0, 1) }?;
        Ok(())
    }
}
