//! Console output for a GUI-subsystem daemon. The daemon is built with
//! `windows_subsystem = "windows"` so starting it never flashes a console window; run from a
//! terminal, it attaches to that terminal's console so logs, help and errors show and Ctrl+C
//! reaches it.
#![allow(unsafe_code)]

use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CONSOLE_MODE, GetConsoleMode, GetStdHandle,
    STD_ERROR_HANDLE,
};

/// Attaches to the parent process's console when stderr is missing (a plain launch from an
/// interactive shell) or is itself a console (inherited, e.g. under `cargo run` or a batch
/// file). Failure (no parent console) is ignored: output then goes nowhere, as for any GUI
/// program.
///
/// Stderr redirected to a pipe, file or `NUL` (e.g. the client starting the daemon detached)
/// means nobody is watching a console: attaching would only tie the daemon's life to it, since
/// closing a console ends every process attached to it.
pub fn attach_parent_console() {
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
