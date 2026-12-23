//! Process and thread priority (lghub-rs `priority_win.rs`), and the GPU part (alt-tab).
#![allow(unsafe_code)]

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_SCHEDULINGPRIORITYCLASS, D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH,
    D3DKMTGetProcessSchedulingPriorityClass, D3DKMTSetProcessSchedulingPriorityClass,
};
use windows::Win32::System::Memory::{
    QUOTA_LIMITS_HARDWS_MAX_DISABLE, QUOTA_LIMITS_HARDWS_MIN_ENABLE, SetProcessWorkingSetSizeEx,
};
use windows::Win32::System::Threading::{
    AVRT_PRIORITY_CRITICAL, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority,
    GetCurrentProcess, GetCurrentThread, HIGH_PRIORITY_CLASS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
    PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling, SetPriorityClass,
    SetProcessInformation, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::core::w;

use super::size_u32;
use crate::{Report, Urgency};

pub(crate) fn raise_process(min_memory: usize) -> Report {
    let mut report = Report::default();
    // SAFETY: a pseudo-handle for our own process, which needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // Not REALTIME: it needs a right that Windows gives administrators, and Microsoft warns that it
    // interrupts the threads that handle the mouse, the keyboard and disk flushing.
    // SAFETY: changes only our own process's priority.
    if let Err(e) = unsafe { SetPriorityClass(process, HIGH_PRIORITY_CLASS) } {
        report
            .warnings
            .push(format!("couldn't raise the process priority: {e}"));
    }
    // Windows slows background apps (EcoQoS) on battery or power-saving plans. The mask clears
    // the bit, which opts out.
    let throttling = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: the struct and its size are valid, and it changes only our own process.
    if let Err(e) = unsafe {
        SetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw const throttling).cast(),
            size_u32::<PROCESS_POWER_THROTTLING_STATE>(),
        )
    } {
        report
            .warnings
            .push(format!("couldn't opt out of power throttling: {e}"));
    }
    // SAFETY: a pseudo-handle for the calling thread, which needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // Within HIGH that is 15, the same as TIME_CRITICAL.
    // SAFETY: changes only the current thread's priority.
    if let Err(e) = unsafe { SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST) } {
        report
            .warnings
            .push(format!("couldn't raise the main thread's priority: {e}"));
    }
    // A floor, not a cap: the max is soft, so the process can grow past it.
    // SAFETY: changes only our own process. Users have the right it needs by default.
    if let Err(e) = unsafe {
        SetProcessWorkingSetSizeEx(
            process,
            min_memory,
            min_memory * 4,
            QUOTA_LIMITS_HARDWS_MIN_ENABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE,
        )
    } {
        report
            .warnings
            .push(format!("couldn't lock the minimum memory: {e}"));
    }
    report
}

pub(crate) fn make_thread_urgent(urgency: Urgency) -> Report {
    let mut report = Report::default();
    if urgency == Urgency::Unthrottled {
        make_time_critical(&mut report);
        return report;
    }
    let mut task = 0;
    // SAFETY: a valid task name and out pointer. The registration lasts until the thread ends.
    match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &raw mut task) } {
        Ok(handle) => {
            // SAFETY: the handle was just returned for this thread.
            let _ = unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_CRITICAL) };
            report.notes.push("thread priority: MMCSS".into());
        }
        Err(e) => {
            report
                .warnings
                .push(format!("MMCSS refused, using TIME_CRITICAL: {e}"));
            make_time_critical(&mut report);
        }
    }
    report
}

fn make_time_critical(report: &mut Report) {
    // SAFETY: a pseudo-handle for the calling thread, which needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: changes only the current thread's priority.
    match unsafe { SetThreadPriority(thread, THREAD_PRIORITY_TIME_CRITICAL) } {
        Ok(()) => report.notes.push("thread priority: TIME_CRITICAL".into()),
        Err(e) => report
            .warnings
            .push(format!("couldn't raise the thread's priority: {e}")),
    }
}

/// Whether the calling thread is `TIME_CRITICAL`, for the test.
#[cfg(test)]
pub(crate) fn is_time_critical() -> bool {
    use windows::Win32::System::Threading::GetThreadPriority;
    // SAFETY: a pseudo-handle for the calling thread, which needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: a plain query.
    unsafe { GetThreadPriority(thread) == THREAD_PRIORITY_TIME_CRITICAL.0 }
}

/// Whether this process runs at HIGH priority, for the live test.
#[cfg(test)]
pub(crate) fn is_high_priority() -> bool {
    use windows::Win32::System::Threading::GetPriorityClass;
    // SAFETY: a pseudo-handle for our own process, which needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: a plain query.
    unsafe { GetPriorityClass(process) == HIGH_PRIORITY_CLASS.0 }
}

/// Puts the process ahead of normal apps on the GPU too, such as a game or video. The class
/// Windows ended up with is read back into a note, since it may lower what it was asked for.
#[must_use]
pub fn raise_gpu_priority() -> Report {
    let mut report = Report::default();
    // SAFETY: a pseudo-handle for our own process, which needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: changes only our own process.
    if let Err(e) = unsafe {
        D3DKMTSetProcessSchedulingPriorityClass(process, D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH)
    }
    .ok()
    {
        report
            .warnings
            .push(format!("couldn't raise the GPU priority: {e}"));
    }
    let mut class = D3DKMT_SCHEDULINGPRIORITYCLASS::default();
    // SAFETY: `class` is valid.
    let _ = unsafe { D3DKMTGetProcessSchedulingPriorityClass(process, &raw mut class) };
    report
        .notes
        .push(format!("GPU priority class: {}", class.0));
    report
}
