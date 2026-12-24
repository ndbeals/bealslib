//! Running a program elevated, which shows the UAC prompt.
#![allow(unsafe_code)]

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{Owned, PCWSTR, w};

use super::{io_error, size_u32};
use crate::command_line::windows_arguments;

/// The neutral call has checked what this gets.
pub(crate) fn run_elevated(program: &Path, args: &[&str]) -> io::Result<i32> {
    let file: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    let params: Vec<u16> = windows_arguments(args).encode_utf16().chain([0]).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_u32::<SHELLEXECUTEINFOW>(),
        // NOASYNC: the calling thread may have no message loop. NO_UI: an error comes back as one, not
        // as a message box; the prompt still shows.
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` is initialised, with its size in `cbSize`; `file` and `params` are NUL-terminated
    // and outlive the call.
    unsafe { ShellExecuteExW(&raw mut info) }.map_err(|e| {
        if e.code() == ERROR_CANCELLED.to_hresult() {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the user refused to run it as administrator",
            )
        } else {
            io_error(e)
        }
    })?;
    if info.hProcess.is_invalid() {
        return Err(io::Error::other("Windows started no process to wait for"));
    }
    // SAFETY: SEE_MASK_NOCLOSEPROCESS made `hProcess` ours to close, and nothing else closes it.
    let process = unsafe { Owned::new(info.hProcess) };
    // SAFETY: `process` is an open handle.
    if unsafe { WaitForSingleObject(*process, INFINITE) } != WAIT_OBJECT_0 {
        return Err(io::Error::last_os_error());
    }
    let mut code = 0u32;
    // SAFETY: `process` is an open handle; `code` is a live local the call writes to.
    unsafe { GetExitCodeProcess(*process, &raw mut code) }.map_err(io_error)?;
    Ok(code.cast_signed())
}
