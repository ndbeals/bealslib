//! Gauges of this process's memory, handles, threads and CPU time, read when metrics are collected.

// Win32 queries about our own process have no safe wrapper.
#![allow(unsafe_code)]

use std::io;

use opentelemetry::KeyValue;
use opentelemetry::metrics::Meter;
use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, HANDLE, SetLastError};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GET_GUI_RESOURCES_FLAGS, GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
    GetProcessHandleCount, GetProcessTimes,
};
use windows::core::Owned;

/// What can't be read stays `None`, and isn't reported: a 0 would look like a reading.
#[derive(Debug, Default, PartialEq)]
struct Sample {
    working_set: Option<u64>,
    peak_working_set: Option<u64>,
    private_bytes: Option<u64>,
    handles: Option<u64>,
    gdi_objects: Option<u64>,
    user_objects: Option<u64>,
    cpu_user_ms: Option<u64>,
    cpu_kernel_ms: Option<u64>,
}

/// Adds the instruments to `meter`.
pub(crate) fn register(meter: &Meter) {
    let gauge = |name: &'static str, unit: &'static str, read: fn() -> Option<u64>| {
        meter
            .u64_observable_gauge(name)
            .with_unit(unit)
            .with_callback(move |o| {
                if let Some(value) = read() {
                    o.observe(value, &[]);
                }
            })
            .build();
    };
    gauge("process.memory.working_set", "By", || sample().working_set);
    gauge("process.memory.peak_working_set", "By", || {
        sample().peak_working_set
    });
    gauge("process.memory.private", "By", || sample().private_bytes);
    gauge("process.handles", "{handle}", || sample().handles);
    gauge("process.gdi_objects", "{object}", || sample().gdi_objects);
    gauge("process.user_objects", "{object}", || sample().user_objects);
    gauge("process.threads", "{thread}", thread_count);
    meter
        .u64_observable_counter("process.cpu.time")
        .with_unit("ms")
        .with_callback(|o| {
            let s = sample();
            for (value, mode) in [(s.cpu_user_ms, "user"), (s.cpu_kernel_ms, "kernel")] {
                if let Some(value) = value {
                    o.observe(value, &[KeyValue::new("mode", mode)]);
                }
            }
        })
        .build();
}

fn sample() -> Sample {
    // SAFETY: returns a pseudo handle that is always valid and needs no closing. Needed to ask
    // about our own process.
    sample_of(unsafe { GetCurrentProcess() })
}

/// Windows checks the handle: for a bad one every read fails.
fn sample_of(process: HANDLE) -> Sample {
    let mut s = Sample::default();

    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>()).expect("a small struct");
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
        s.working_set = Some(memory.WorkingSetSize as u64);
        s.peak_working_set = Some(memory.PeakWorkingSetSize as u64);
        s.private_bytes = Some(memory.PrivateUsage as u64);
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
        s.cpu_user_ms = Some(millis(user));
        s.cpu_kernel_ms = Some(millis(kernel));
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

/// A CPU time, counted in units of 100 ns, in ms.
fn millis(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) / 10_000
}

fn thread_count() -> Option<u64> {
    let pid = std::process::id();
    // SAFETY: takes flags only. Needed because Windows has no per-process thread count call.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    // SAFETY: the call just returned this open handle, and nothing else closes it.
    let snapshot = unsafe { Owned::new(snapshot) };
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).expect("a small struct"),
        ..Default::default()
    };
    // SAFETY: `snapshot` is open, and `entry` is a live struct with its size set.
    let mut more = unsafe { Process32FirstW(*snapshot, &raw mut entry) }.is_ok();
    while more {
        if entry.th32ProcessID == pid {
            return Some(entry.cntThreads.into());
        }
        // SAFETY: as for `Process32FirstW`.
        more = unsafe { Process32NextW(*snapshot, &raw mut entry) }.is_ok();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_process() {
        let s = sample();
        assert!(s.working_set > Some(0) && s.private_bytes > Some(0) && s.handles > Some(0));
        assert!(s.peak_working_set >= s.working_set);
        assert!(s.cpu_user_ms.is_some() && s.cpu_kernel_ms.is_some());
        assert!(s.gdi_objects.is_some() && s.user_objects.is_some(), "{s:?}");
        // Ours, with the ones started here, and not every thread on the system.
        let wait = std::sync::Barrier::new(21);
        let threads = std::thread::scope(|scope| {
            for _ in 0..20 {
                scope.spawn(|| wait.wait());
            }
            let threads = thread_count();
            wait.wait();
            threads
        });
        assert!((Some(21)..Some(500)).contains(&threads), "{threads:?}");
        let filetime = FILETIME {
            dwHighDateTime: 1,
            dwLowDateTime: 20_000,
        };
        assert_eq!(millis(filetime), (4_294_967_296 + 20_000) / 10_000);
    }

    #[test]
    fn a_failed_read_gives_no_value() {
        assert_eq!(sample_of(HANDLE::default()), Sample::default());
    }
}
