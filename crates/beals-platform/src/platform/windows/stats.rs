//! This process's memory, handles, threads and CPU time.

// Win32 queries about our own process have no safe wrapper.
#![allow(unsafe_code)]

use std::io;
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, HANDLE, SetLastError};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GET_GUI_RESOURCES_FLAGS, GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
    GetProcessHandleCount, GetProcessTimes,
};

use super::process::each_process;
use super::size_u32;
use crate::{ProcessStats, Unsupported};

pub(crate) fn process_stats() -> Result<ProcessStats, Unsupported> {
    // SAFETY: returns a pseudo handle that is always valid and needs no closing. Needed to ask
    // about our own process.
    let process = unsafe { GetCurrentProcess() };
    Ok(ProcessStats {
        threads: thread_count(),
        ..stats_of(process)
    })
}

/// All but the threads. Windows checks the handle: for a bad one every read fails.
fn stats_of(process: HANDLE) -> ProcessStats {
    let mut s = ProcessStats::default();

    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_u32::<PROCESS_MEMORY_COUNTERS_EX>();
    memory.cb = size;
    // SAFETY: `memory` is a live, writable struct of `size` bytes, and the EX struct starts with
    // the plain one the signature names. Needed for the working set and private bytes.
    let read = unsafe {
        GetProcessMemoryInfo(
            process,
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
    };
    if read.is_ok() {
        s.memory = Some(memory.WorkingSetSize as u64);
        s.peak_memory = Some(memory.PeakWorkingSetSize as u64);
        s.private_memory = Some(memory.PrivateUsage as u64);
    }

    let mut handles = 0;
    // SAFETY: the pointer is to a live u32 on this stack. Needed for the handle count.
    if unsafe { GetProcessHandleCount(process, &raw mut handles) }.is_ok() {
        s.handles = Some(handles.into());
    }

    s.gdi_objects = gui_objects(process, GR_GDIOBJECTS);
    s.user_objects = gui_objects(process, GR_USEROBJECTS);

    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: all four pointers are to live FILETIMEs on this stack. Needed for CPU time.
    let read = unsafe {
        GetProcessTimes(
            process,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if read.is_ok() {
        s.cpu_user = Some(cpu_time(user));
        s.cpu_kernel = Some(cpu_time(kernel));
    }
    s
}

/// The call gives 0 both for none and for a failure, which only the last error tells apart.
fn gui_objects(process: HANDLE, kind: GET_GUI_RESOURCES_FLAGS) -> Option<u64> {
    // SAFETY: sets a number of this thread's. Needed because a success leaves the last error alone.
    unsafe { SetLastError(ERROR_SUCCESS) };
    // SAFETY: takes the process handle and a flag, and writes no memory of ours. Needed for the
    // GDI and USER object counts.
    let count = unsafe { GetGuiResources(process, kind) };
    let failed = count == 0 && io::Error::last_os_error().raw_os_error() != Some(0);
    (!failed).then(|| count.into())
}

/// A CPU time, counted in units of 100 ns.
fn cpu_time(t: FILETIME) -> Duration {
    Duration::from_nanos((u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) * 100)
}

/// From the process list: Windows has no call for one process's thread count.
fn thread_count() -> Option<u64> {
    let mut threads = None;
    each_process(|entry| {
        if entry.th32ProcessID == std::process::id() {
            threads = Some(entry.cntThreads.into());
        }
    })
    .ok()?;
    threads
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_process() {
        let s = process_stats().unwrap();
        assert!(s.memory > Some(0) && s.private_memory > Some(0) && s.handles > Some(0));
        assert!(s.peak_memory >= s.memory);
        assert!(s.cpu_user.is_some() && s.cpu_kernel.is_some());
        assert!(s.gdi_objects.is_some() && s.user_objects.is_some(), "{s:?}");
        // Ours, with the ones started here, and not every thread on the system.
        let wait = std::sync::Barrier::new(21);
        let threads = std::thread::scope(|scope| {
            for _ in 0..20 {
                scope.spawn(|| wait.wait());
            }
            let threads = process_stats().unwrap().threads;
            wait.wait();
            threads
        });
        assert!((Some(21)..Some(500)).contains(&threads), "{threads:?}");
        let filetime = FILETIME {
            dwHighDateTime: 1,
            dwLowDateTime: 20_000,
        };
        assert_eq!(
            cpu_time(filetime).as_micros(),
            (4_294_967_296 + 20_000) / 10
        );
    }

    #[test]
    fn a_failed_read_gives_no_value() {
        assert_eq!(stats_of(HANDLE::default()), ProcessStats::default());
    }
}
