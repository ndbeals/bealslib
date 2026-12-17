//! Gauges of this process's memory, handles, threads and CPU time, read when metrics are collected.

// Win32 queries about our own process have no safe wrapper.
#![allow(unsafe_code)]

use opentelemetry::KeyValue;
use opentelemetry::metrics::Meter;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GR_GDIOBJECTS, GR_USEROBJECTS};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GetProcessTimes,
};
use windows::core::Owned;

/// What can't be read stays 0.
#[derive(Default)]
struct Sample {
    working_set: u64,
    peak_working_set: u64,
    private_bytes: u64,
    handles: u64,
    gdi_objects: u64,
    user_objects: u64,
    cpu_user_ms: u64,
    cpu_kernel_ms: u64,
}

/// Adds the instruments to `meter`.
pub(crate) fn register(meter: &Meter) {
    let gauge = |name: &'static str, unit: &'static str, read: fn(&Sample) -> u64| {
        meter
            .u64_observable_gauge(name)
            .with_unit(unit)
            .with_callback(move |o| o.observe(read(&sample()), &[]))
            .build();
    };
    gauge("process.memory.working_set", "By", |s| s.working_set);
    gauge("process.memory.peak_working_set", "By", |s| {
        s.peak_working_set
    });
    gauge("process.memory.private", "By", |s| s.private_bytes);
    gauge("process.handles", "{handle}", |s| s.handles);
    gauge("process.gdi_objects", "{object}", |s| s.gdi_objects);
    gauge("process.user_objects", "{object}", |s| s.user_objects);
    meter
        .u64_observable_gauge("process.threads")
        .with_unit("{thread}")
        .with_callback(|o| o.observe(thread_count(), &[]))
        .build();
    meter
        .u64_observable_counter("process.cpu.time")
        .with_unit("ms")
        .with_callback(|o| {
            let s = sample();
            o.observe(s.cpu_user_ms, &[KeyValue::new("mode", "user")]);
            o.observe(s.cpu_kernel_ms, &[KeyValue::new("mode", "kernel")]);
        })
        .build();
}

fn sample() -> Sample {
    let mut s = Sample::default();
    // SAFETY: returns a pseudo handle that is always valid and needs no closing. Needed to ask
    // about our own process.
    let process = unsafe { GetCurrentProcess() };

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
        s.working_set = memory.WorkingSetSize as u64;
        s.peak_working_set = memory.PeakWorkingSetSize as u64;
        s.private_bytes = memory.PrivateUsage as u64;
    }

    let mut handles = 0;
    // SAFETY: the pointer is to a live u32 on this stack. Needed for the handle count.
    if unsafe { GetProcessHandleCount(process, &raw mut handles) }.is_ok() {
        s.handles = handles.into();
    }

    // SAFETY: takes the process handle and a flag, and writes no memory of ours. Needed for the
    // GDI object count.
    s.gdi_objects = unsafe { GetGuiResources(process, GR_GDIOBJECTS) }.into();
    // SAFETY: as above, for the USER object count.
    s.user_objects = unsafe { GetGuiResources(process, GR_USEROBJECTS) }.into();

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
        s.cpu_user_ms = millis(user);
        s.cpu_kernel_ms = millis(kernel);
    }
    s
}

/// A CPU time, counted in units of 100 ns, in ms.
fn millis(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) / 10_000
}

fn thread_count() -> u64 {
    let pid = std::process::id();
    // SAFETY: takes flags only. Needed because Windows has no per-process thread count call.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return 0;
    };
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
            return entry.cntThreads.into();
        }
        // SAFETY: as for `Process32FirstW`.
        more = unsafe { Process32NextW(*snapshot, &raw mut entry) }.is_ok();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_its_own_process() {
        let s = sample();
        assert!(s.working_set > 0 && s.private_bytes > 0 && s.handles > 0);
        assert!(s.peak_working_set >= s.working_set);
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
        assert!((21..500).contains(&threads), "{threads}");
        let filetime = FILETIME {
            dwHighDateTime: 1,
            dwLowDateTime: 20_000,
        };
        assert_eq!(millis(filetime), (4_294_967_296 + 20_000) / 10_000);
    }
}
