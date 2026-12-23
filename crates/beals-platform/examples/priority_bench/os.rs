//! The Win32 calls, each in a safe function.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::Duration;

use windows::Wdk::System::SystemInformation::NtQueryTimerResolution;
use windows::Wdk::System::Threading::{NtQueryInformationThread, ThreadBasicInformation};
use windows::Win32::Foundation::{FILETIME, HANDLE, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemInformation::{
    GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
};
use windows::Win32::System::Threading::{
    AVRT_PRIORITY_CRITICAL, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, GetCurrentProcess,
    GetCurrentThread, GetCurrentThreadId, GetPriorityClass, GetSystemTimes, GetThreadPriority,
    GetThreadTimes, HIGH_PRIORITY_CLASS, INFINITE, NORMAL_PRIORITY_CLASS, OpenProcess,
    PROCESS_SYNCHRONIZE, REALTIME_PRIORITY_CLASS, SetEvent, SetPriorityClass,
    SetThreadAffinityMask, SetThreadPriority, SetThreadPriorityBoost, SetWaitableTimer,
    THREAD_PRIORITY, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL,
    THREAD_PRIORITY_TIME_CRITICAL, TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP,
};
use windows::core::{PCWSTR, w};

use crate::spec::{Class, Level};

fn raw(handle: &impl AsRawHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: the callers pass a handle they just got from Windows and keep no copy of.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// An event that one wait takes back.
pub fn event() -> io::Result<OwnedHandle> {
    // SAFETY: no attributes and no name.
    Ok(owned(unsafe { CreateEventW(None, false, false, None) }?))
}

pub fn set(event: &OwnedHandle) {
    // SAFETY: an open event handle.
    unsafe { SetEvent(raw(event)) }.expect("the event is open");
}

pub fn wait(object: &OwnedHandle) {
    // SAFETY: an open handle.
    let result = unsafe { WaitForSingleObject(raw(object), INFINITE) };
    assert_eq!(result, WAIT_OBJECT_0);
}

/// The same for at most `time`: whether it was signalled.
pub fn wait_at_most(object: &OwnedHandle, time: Duration) -> bool {
    let millis = u32::try_from(time.as_millis()).expect("a short time");
    // SAFETY: an open handle.
    unsafe { WaitForSingleObject(raw(object), millis) == WAIT_OBJECT_0 }
}

/// Whether `object` is signalled now: for a process, whether it has ended.
pub fn is_signalled(object: &OwnedHandle) -> bool {
    // SAFETY: an open handle. It doesn't wait.
    unsafe { WaitForSingleObject(raw(object), 0) == WAIT_OBJECT_0 }
}

pub fn open_process(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: a plain call; the handle can only be waited for.
    Ok(owned(unsafe {
        OpenProcess(PROCESS_SYNCHRONIZE, false, pid)
    }?))
}

pub fn high_resolution_timer() -> io::Result<OwnedHandle> {
    // SAFETY: no attributes and no name.
    let timer = unsafe {
        CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
    }?;
    Ok(owned(timer))
}

pub fn arm(timer: &OwnedHandle, after: Duration) {
    // Negative: relative, in units of 100 ns.
    let due = -i64::try_from(after.as_nanos() / 100).expect("a short time");
    // SAFETY: an open timer and a valid due time; no callback.
    unsafe { SetWaitableTimer(raw(timer), &raw const due, 0, None, None, false) }
        .expect("the timer is open");
}

/// Sets the class and gives the one Windows then reports.
pub fn set_class(class: Class) -> String {
    let wanted = match class {
        Class::Normal => NORMAL_PRIORITY_CLASS,
        Class::High => HIGH_PRIORITY_CLASS,
        Class::Realtime => REALTIME_PRIORITY_CLASS,
    };
    // SAFETY: a pseudo-handle for our own process.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: changes only our own process.
    let set = unsafe { SetPriorityClass(process, wanted) };
    // SAFETY: a plain query.
    let got = unsafe { GetPriorityClass(process) };
    let name = [
        ("normal", NORMAL_PRIORITY_CLASS),
        ("high", HIGH_PRIORITY_CLASS),
        ("realtime", REALTIME_PRIORITY_CLASS),
    ]
    .into_iter()
    .find_map(|(name, c)| (c.0 == got).then_some(name))
    .unwrap_or("other");
    match set {
        Ok(()) => name.to_owned(),
        Err(e) => format!("{name} (refused: {})", e.code()),
    }
}

/// Gives the calling thread `level`, or says what Windows refused.
pub fn apply(level: Level) -> Result<(), String> {
    // SAFETY: a pseudo-handle for the calling thread.
    let thread = unsafe { GetCurrentThread() };
    let set = |priority: THREAD_PRIORITY| {
        // SAFETY: changes only the calling thread.
        unsafe { SetThreadPriority(thread, priority) }
            .map_err(|e| format!("SetThreadPriority: {e}"))
    };
    let mmcss = |task: PCWSTR, critical: bool| {
        let mut index = 0;
        // SAFETY: a valid name and out pointer. The registration lasts until the thread ends.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(task, &raw mut index) }
            .map_err(|e| format!("MMCSS: {e}"))?;
        if critical {
            // SAFETY: the handle was just returned for this thread.
            unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_CRITICAL) }
                .map_err(|e| format!("MMCSS priority: {e}"))?;
        }
        Ok(())
    };
    match level {
        Level::Normal => set(THREAD_PRIORITY_NORMAL),
        Level::NormalNoBoost => {
            // SAFETY: changes only the calling thread.
            unsafe { SetThreadPriorityBoost(thread, true) }.map_err(|e| format!("boost: {e}"))?;
            set(THREAD_PRIORITY_NORMAL)
        }
        Level::Highest => set(THREAD_PRIORITY_HIGHEST),
        Level::TimeCritical => set(THREAD_PRIORITY_TIME_CRITICAL),
        Level::ProAudio => mmcss(w!("Pro Audio"), false),
        Level::ProAudioCritical => mmcss(w!("Pro Audio"), true),
        Level::Games => mmcss(w!("Games"), false),
        Level::ProAudioThenTimeCritical => {
            mmcss(w!("Pro Audio"), false)?;
            set(THREAD_PRIORITY_TIME_CRITICAL)
        }
    }
}

/// What `GetThreadPriority` says of the calling thread, and the priority it runs at now.
pub fn own_priorities() -> (i32, i32) {
    // SAFETY: a pseudo-handle for the calling thread.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: a plain query.
    let relative = unsafe { GetThreadPriority(thread) };
    (relative, priority_of(thread).unwrap_or(-1))
}

/// `THREAD_BASIC_INFORMATION`, which the `windows` crate doesn't have.
#[repr(C)]
struct ThreadBasicInfo {
    exit_status: i32,
    teb: *mut c_void,
    process: *mut c_void,
    thread: *mut c_void,
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

/// The priority the scheduler uses for the thread now.
pub fn current_priority(thread: &impl AsRawHandle) -> io::Result<i32> {
    priority_of(raw(thread))
}

fn priority_of(thread: HANDLE) -> io::Result<i32> {
    let mut info = std::mem::MaybeUninit::<ThreadBasicInfo>::zeroed();
    let size = u32::try_from(size_of::<ThreadBasicInfo>()).expect("a small struct");
    // SAFETY: the buffer has the size and layout this information class writes.
    unsafe {
        NtQueryInformationThread(
            thread,
            ThreadBasicInformation,
            info.as_mut_ptr().cast(),
            size,
            std::ptr::null_mut(),
        )
    }
    .ok()?;
    // SAFETY: all zeros is a valid value, and the call succeeded.
    Ok(unsafe { info.assume_init() }.priority)
}

fn duration(time: FILETIME) -> Duration {
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos(ticks * 100)
}

/// The CPU time the calling thread has used.
pub fn own_cpu_time() -> Duration {
    let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: a pseudo-handle for the calling thread.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: four valid out pointers.
    unsafe {
        GetThreadTimes(
            thread,
            &raw mut created,
            &raw mut ended,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .expect("our own thread's times");
    duration(kernel) + duration(user)
}

/// The time all logical CPUs together have been idle, and their total time.
pub fn system_times() -> (Duration, Duration) {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: three valid out pointers.
    unsafe {
        GetSystemTimes(
            Some(&raw mut idle),
            Some(&raw mut kernel),
            Some(&raw mut user),
        )
    }
    .expect("the system's times");
    // The kernel time includes the idle time.
    (duration(idle), duration(kernel) + duration(user))
}

/// Keeps the calling thread on logical CPU `cpu`.
pub fn pin(cpu: usize) {
    allow(1 << cpu);
}

/// The logical CPU that the signaller has, where no load at 15 or above runs.
pub fn last_cpu() -> usize {
    std::thread::available_parallelism().map_or(0, |n| n.get() - 1)
}

/// Keeps the calling thread off that one.
pub fn avoid_last_cpu() {
    // On a PC with one there is nowhere else to go.
    if last_cpu() > 0 {
        allow((1 << last_cpu()) - 1);
    }
}

fn allow(cpus: usize) {
    // SAFETY: a pseudo-handle for the calling thread.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: changes only the calling thread.
    let old = unsafe { SetThreadAffinityMask(thread, cpus) };
    assert_ne!(old, 0, "couldn't set a thread's CPUs to {cpus:#x}");
}

pub fn thread_id() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetCurrentThreadId() }
}

/// Gives the calling thread a message queue, so nothing posted to it is lost.
pub fn make_queue() {
    let mut msg = MSG::default();
    // SAFETY: `msg` is valid.
    let _ = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE) };
}

pub fn post(thread_id: u32) {
    // SAFETY: a private message without pointers.
    unsafe { PostThreadMessageW(thread_id, WM_APP, WPARAM(0), LPARAM(0)) }
        .expect("the thread has a queue");
}

/// Waits for the message of `post`. Windows calls this thread's hook meanwhile.
pub fn next_post() {
    let mut msg = MSG::default();
    while msg.message != WM_APP {
        // SAFETY: `msg` is valid.
        let got = unsafe { GetMessageW(&raw mut msg, None, 0, 0) };
        assert!(got.0 > 0, "GetMessage failed");
    }
}

/// Marks our own input. The hook acts on nothing else.
const TAG: usize = 0x6265_616C;

/// Sends the release of a key that no keyboard has (0xE8 is unassigned) and that isn't down.
pub fn send_harmless_input() {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0xE8),
                dwFlags: KEYEVENTF_KEYUP,
                dwExtraInfo: TAG,
                ..Default::default()
            },
        },
    };
    let size = i32::try_from(size_of::<INPUT>()).expect("a small struct");
    // SAFETY: one valid INPUT and its size.
    let sent = unsafe { SendInput(&[input], size) };
    assert_eq!(
        sent,
        1,
        "SendInput was refused: {}",
        io::Error::last_os_error()
    );
}

thread_local! {
    static ON_TAGGED: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
}

pub struct Hook(HHOOK);

impl Hook {
    /// Calls `on` on this thread for each input of ours. The thread must wait in `next_post`.
    pub fn install(on: impl FnMut() + 'static) -> io::Result<Hook> {
        ON_TAGGED.set(Some(Box::new(on)));
        // SAFETY: our own module, which stays loaded.
        let module = unsafe { GetModuleHandleW(None) }?;
        // SAFETY: the callback lasts as long as the process.
        let hook =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(callback), Some(module.into()), 0) }?;
        Ok(Hook(hook))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: installed by `install` and removed once.
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn callback(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if u32::try_from(code) == Ok(HC_ACTION) {
        // SAFETY: for HC_ACTION, Windows passes a valid KBDLLHOOKSTRUCT.
        let tag = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).dwExtraInfo };
        if tag == TAG {
            ON_TAGGED.with_borrow_mut(|on| on.as_mut().map(|on| on()));
        }
    }
    // SAFETY: the arguments Windows gave us.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// A number under `HKEY_LOCAL_MACHINE`.
pub fn registry_number(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut number = 0u32;
    let mut size = 4;
    // SAFETY: two valid strings, and a buffer of the size given.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut number).cast()),
            Some(&raw mut size),
        )
    }
    .is_ok()
    .then_some(number)
}

/// The clock interrupt's interval now, in units of 100 ns.
pub fn timer_resolution() -> u32 {
    let [mut coarsest, mut finest, mut current] = [0; 3];
    // SAFETY: three valid out pointers.
    let _ = unsafe { NtQueryTimerResolution(&raw mut coarsest, &raw mut finest, &raw mut current) };
    current
}

/// How many kinds of cores the CPU has.
pub fn core_kinds() -> usize {
    let mut size = 0;
    // SAFETY: no buffer, so it only gives the size needed.
    let _ = unsafe { GetSystemCpuSetInformation(None, 0, &raw mut size, None, None) };
    let one = size_of::<SYSTEM_CPU_SET_INFORMATION>();
    let mut sets = vec![SYSTEM_CPU_SET_INFORMATION::default(); size as usize / one];
    // SAFETY: the buffer has the size given.
    let ok = unsafe {
        GetSystemCpuSetInformation(Some(sets.as_mut_ptr()), size, &raw mut size, None, None)
    };
    if !ok.as_bool() {
        return 0;
    }
    let kinds: std::collections::BTreeSet<u8> = sets
        .iter()
        // SAFETY: Windows fills this variant, the only one there is.
        .map(|set| unsafe { set.Anonymous.CpuSet.EfficiencyClass })
        .collect();
    kinds.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_priority_follows_what_is_set() {
        std::thread::spawn(|| {
            // The test process's class is normal, or lower if it was started so.
            apply(Level::TimeCritical).unwrap();
            assert_eq!(own_priorities(), (15, 15));
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_process_is_signalled_once_it_ends() {
        let us = open_process(std::process::id()).unwrap();
        assert!(!is_signalled(&us));
    }
}
