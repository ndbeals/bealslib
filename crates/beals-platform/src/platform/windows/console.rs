//! Attaching a program without a console of its own to its parent's.
#![allow(unsafe_code)]

use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CONSOLE_MODE, GetConsoleMode, GetStdHandle,
    STD_ERROR_HANDLE,
};

pub(crate) fn attach_parent_console() {
    // SAFETY: GetStdHandle takes a constant handle id and has no memory-safety preconditions.
    // It errors when the handle is null or invalid, i.e. when nothing was passed to us.
    let wants_console = match unsafe { GetStdHandle(STD_ERROR_HANDLE) } {
        Err(_) => true,
        Ok(handle) => {
            let mut mode = CONSOLE_MODE::default();
            // SAFETY: `handle` is our own standard handle, valid for the duration of the call,
            // and `mode` is a live local the call writes one value to. It fails for anything
            // that isn't a console.
            unsafe { GetConsoleMode(handle, &raw mut mode) }.is_ok()
        }
    };
    if !wants_console {
        return;
    }
    // SAFETY: AttachConsole takes a process id (here the ATTACH_PARENT_PROCESS constant) and has
    // no memory-safety preconditions; it fails harmlessly when there is no console to attach to.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}
