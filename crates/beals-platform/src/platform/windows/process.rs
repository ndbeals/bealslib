//! Processes on Windows (lghub-ipc `win32.rs` `Process`, lghub-daemon `procs_win.rs` `entries`).
#![allow(unsafe_code)]

#[cfg(feature = "processes")]
use std::cell::OnceCell;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::{FILETIME, HANDLE};
#[cfg(feature = "processes")]
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess,
};
use windows::core::{Owned, PWSTR};

use super::io_error;

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

/// A process opened by pid. Holding it pins the process object, so the pid cannot be reused for
/// another process while this lives.
pub(crate) struct Process {
    handle: Owned<HANDLE>,
    can_end: bool,
}

impl Process {
    /// Opens `pid` to query it and, when allowed, to end it.
    pub(crate) fn open(pid: u32) -> io::Result<Process> {
        match Process::open_with(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE) {
            Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) => Process::query(pid),
            other => other,
        }
    }

    /// Opens `pid` only to query it (path, start time), as the apps do to name a process.
    pub(crate) fn query(pid: u32) -> io::Result<Process> {
        Process::open_with(pid, PROCESS_QUERY_LIMITED_INFORMATION)
    }

    fn open_with(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> io::Result<Process> {
        // SAFETY: OpenProcess takes plain values and has no memory-safety preconditions.
        let handle = unsafe { OpenProcess(access, false, pid) }.map_err(io_error)?;
        // SAFETY: OpenProcess just returned this open handle, and nothing else closes it.
        let handle = unsafe { Owned::new(handle) };
        Ok(Process {
            handle,
            can_end: access.contains(PROCESS_TERMINATE),
        })
    }

    pub(crate) fn can_end(&self) -> bool {
        self.can_end
    }

    pub(crate) fn exe(&self) -> io::Result<PathBuf> {
        // Most paths fit in the first size; the second is the longest Windows allows.
        let mut result = Err(io::Error::other("no buffer tried"));
        for size in [1024u16, 32_768] {
            let mut buf = vec![0u16; usize::from(size)];
            let mut len = u32::from(size);
            // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION; `buf` is a live
            // writable buffer of `len` u16s, and the call writes the used length back to `len`.
            let queried = unsafe {
                QueryFullProcessImageNameW(
                    *self.handle,
                    PROCESS_NAME_WIN32,
                    PWSTR(buf.as_mut_ptr()),
                    &raw mut len,
                )
            };
            result = queried
                .map_err(io_error)
                .map(|()| PathBuf::from(OsString::from_wide(&buf[..len as usize])));
            let too_small =
                matches!(&result, Err(e) if e.raw_os_error() == Some(ERROR_INSUFFICIENT_BUFFER));
            if !too_small {
                break;
            }
        }
        result
    }

    pub(crate) fn started(&self) -> io::Result<SystemTime> {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION; the four pointers are
        // distinct live locals the call writes one FILETIME each to.
        unsafe { GetProcessTimes(*self.handle, created, exited, kernel, user) }
            .map_err(io_error)?;
        Ok(filetime_to_system_time(times[0]))
    }

    pub(crate) fn end_if_same(&self, exe: &Path) -> io::Result<bool> {
        let now = self.exe()?;
        if now.to_string_lossy().to_lowercase() != exe.to_string_lossy().to_lowercase() {
            return Ok(false);
        }
        // SAFETY: the handle is open with PROCESS_TERMINATE (else this fails with access denied)
        // and owned by `self`.
        unsafe { TerminateProcess(*self.handle, 1) }.map_err(io_error)?;
        Ok(true)
    }
}

/// FILETIME counts 100 ns intervals since 1601-01-01 (UTC).
fn filetime_to_system_time(ft: FILETIME) -> SystemTime {
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    let since_unix = Duration::from_nanos(ticks.saturating_sub(UNIX_EPOCH_AS_FILETIME) * 100);
    SystemTime::UNIX_EPOCH + since_unix
}

/// Each running process's id and file name.
#[cfg(feature = "processes")]
pub(crate) fn entries() -> Result<Vec<crate::ProcessEntry>, crate::Unsupported> {
    let mut entries = Vec::new();
    each_process(|entry| {
        let exe = &entry.szExeFile;
        let len = exe.iter().position(|&c| c == 0).unwrap_or(exe.len());
        entries.push(crate::ProcessEntry {
            pid: entry.th32ProcessID,
            name: String::from_utf16_lossy(&exe[..len]),
        });
    })
    .map_err(|e| crate::Unsupported {
        tried: vec![("toolhelp", e.to_string())],
    })?;
    Ok(entries)
}

/// Calls `on` for each running process, from a `ToolHelp` snapshot, which needs no access to the
/// processes.
#[cfg(feature = "processes")]
pub(super) fn each_process(mut on: impl FnMut(&PROCESSENTRY32W)) -> windows::core::Result<()> {
    // SAFETY: plain call that takes flags only.
    let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    // SAFETY: the call just returned this open handle, and nothing else closes it.
    let snapshot = unsafe { Owned::new(handle) };
    let mut entry = PROCESSENTRY32W {
        dwSize: super::size_u32::<PROCESSENTRY32W>(),
        ..Default::default()
    };
    // SAFETY: the snapshot is open, and `entry` is a live PROCESSENTRY32W with `dwSize` set,
    // which the call fills in.
    let mut more = unsafe { Process32FirstW(*snapshot, &raw mut entry) }.is_ok();
    while more {
        on(&entry);
        // SAFETY: as for Process32FirstW.
        more = unsafe { Process32NextW(*snapshot, &raw mut entry) }.is_ok();
    }
    Ok(())
}

/// The app running as `pid`. `exe` is None for a protected process or one that is gone; `name`
/// then comes from the process list, else is the pid.
#[cfg(feature = "processes")]
#[cfg_attr(
    not(any(test, feature = "session")),
    expect(dead_code, reason = "the flash watch uses it")
)]
pub(crate) fn app_of_pid(pid: u32) -> crate::App {
    app_of(pid, Process::query(pid).ok().as_ref(), &OnceCell::new())
}

/// `app_of_pid`, for `process` already opened (None: it can't be). `list` is read when a name first
/// needs it, so that naming several processes reads it once; each must have been running since
/// before then.
#[cfg(feature = "processes")]
pub(crate) fn app_of(
    pid: u32,
    process: Option<&Process>,
    list: &OnceCell<Vec<crate::ProcessEntry>>,
) -> crate::App {
    let exe = process.and_then(|p| p.exe().ok());
    let name = exe
        .as_deref()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .or_else(|| {
            let list = list.get_or_init(|| entries().unwrap_or_default());
            list.iter().find(|e| e.pid == pid).map(|e| e.name.clone())
        })
        .unwrap_or_else(|| pid.to_string());
    crate::App {
        pid: Some(pid),
        exe,
        name,
        id: None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, SystemTime};

    use super::*;

    /// A `ping` that lasts 30 s; killed when dropped so no test leaves it running.
    struct Ping(Child);

    impl Ping {
        fn start() -> Ping {
            let child = Command::new("ping")
                .args(["-n", "30", "127.0.0.1"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            Ping(child)
        }
    }

    impl Drop for Ping {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn opens_its_own_process() {
        let p = Process::open(std::process::id()).unwrap();
        assert_eq!(p.exe().unwrap(), std::env::current_exe().unwrap());
        let s = p.started().unwrap();
        assert!(s <= SystemTime::now() && s > SystemTime::now() - Duration::from_hours(24));
    }

    #[test]
    fn end_if_same_refuses_another_exe() {
        let mut ping = Ping::start();
        let p = Process::open(ping.0.id()).unwrap();
        assert!(!p.end_if_same(Path::new("not-ping.exe")).unwrap());
        assert!(ping.0.try_wait().unwrap().is_none(), "the child was ended");
        let exe = p.exe().unwrap();
        assert!(p.end_if_same(&exe).unwrap());
        let status = ping.0.wait().unwrap();
        assert_eq!(status.code(), Some(1));
    }

    /// `app_of_pid` and the window list open with `query`: such a handle can't end the process.
    #[test]
    fn a_query_handle_cannot_end_the_process() {
        let mut ping = Ping::start();
        let p = Process::query(ping.0.id()).unwrap();
        let exe = p.exe().unwrap();
        let denied = p.end_if_same(&exe).unwrap_err();
        assert_eq!(denied.raw_os_error(), Some(ERROR_ACCESS_DENIED));
        assert!(ping.0.try_wait().unwrap().is_none(), "the child was ended");
    }

    /// A process whose permissions let everyone query it and nobody end it.
    #[test]
    fn a_process_it_may_not_end_is_opened_to_query() {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HLOCAL;
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::{
            DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SetKernelObjectSecurity,
        };

        let mut ping = Ping::start();
        assert!(Process::open(ping.0.id()).unwrap().can_end());
        let mut query_only = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text is a static literal, and `query_only` a live local the call writes a new
        // descriptor to. 0x1000 is PROCESS_QUERY_LIMITED_INFORMATION.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                windows::core::w!("D:(A;;0x1000;;;WD)"),
                SDDL_REVISION_1,
                &raw mut query_only,
                None,
            )
        }
        .unwrap();
        // SAFETY: the call above allocated it with LocalAlloc, and nothing else frees it.
        let _free = unsafe { Owned::new(HLOCAL(query_only.0)) };
        let child = HANDLE(ping.0.as_raw_handle());
        // SAFETY: the child's own handle, open while `ping` lives, and a valid descriptor.
        unsafe { SetKernelObjectSecurity(child, DACL_SECURITY_INFORMATION, query_only) }.unwrap();

        let p = Process::open(ping.0.id()).unwrap();
        // GitHub's Windows runner is elevated, and an elevated token opened the child to end it past
        // the DACL (likely through SeDebugPrivilege: present in an elevated token, normally
        // disabled; not confirmed). Then the denial can't be checked: only that the child lives.
        if p.can_end() && crate::is_elevated().unwrap_or(false) {
            eprintln!("elevated: opened to end past a query-only DACL; not checking the denial");
            assert!(ping.0.try_wait().unwrap().is_none(), "the child was ended");
            return;
        }
        assert!(!p.can_end());
        let denied = p.end_if_same(&p.exe().unwrap()).unwrap_err();
        assert_eq!(denied.raw_os_error(), Some(ERROR_ACCESS_DENIED));
        assert!(ping.0.try_wait().unwrap().is_none(), "the child was ended");
    }

    #[cfg(feature = "processes")]
    #[test]
    #[ignore = "reads the process list"]
    fn live_processes_finds_this_process() {
        let name = std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let list = entries().unwrap();
        assert!(
            list.iter()
                .any(|e| e.pid == std::process::id() && e.name.eq_ignore_ascii_case(&name)),
            "{name}"
        );
    }

    #[cfg(feature = "processes")]
    #[test]
    fn the_process_list_is_read_once_and_only_when_needed() {
        let list = OnceCell::new();
        let pid = std::process::id();
        app_of(pid, Process::query(pid).ok().as_ref(), &list);
        assert!(list.get().is_none(), "this process's path names it");
        assert_eq!(app_of(4, None, &list).name, "System");
        // Only the list read above can give this name.
        let mut read = list.into_inner().unwrap();
        read.push(crate::ProcessEntry {
            pid: u32::MAX - 3,
            name: "kept.exe".into(),
        });
        let list = OnceCell::from(read);
        assert_eq!(app_of(u32::MAX - 3, None, &list).name, "kept.exe");
    }

    #[cfg(feature = "processes")]
    #[test]
    fn a_protected_process_is_named_from_the_list() {
        let a = app_of_pid(4);
        assert_eq!(a.exe, None);
        assert_eq!(a.name, "System");
        assert_eq!(a.pid, Some(4));
    }

    #[cfg(feature = "processes")]
    #[test]
    fn this_process_gives_its_full_path_and_file_name() {
        let me = std::env::current_exe().unwrap();
        let a = app_of_pid(std::process::id());
        assert_eq!(a.exe.as_deref(), Some(me.as_path()));
        assert_eq!(a.name, me.file_name().unwrap().to_string_lossy());
    }

    #[cfg(feature = "processes")]
    #[test]
    fn a_pid_that_does_not_exist_gives_no_path() {
        let a = app_of_pid(u32::MAX - 3);
        assert_eq!(a.exe, None);
        assert_eq!(a.name, (u32::MAX - 3).to_string());
    }
}
