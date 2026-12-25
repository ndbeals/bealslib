//! Starting a program without admin rights from an elevated process, as a child of the desktop's Explorer.
//!
//! `CreateProcessW` with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` gives the program the token of the process it
//! names, and the token is looked at first. The other two ways are worse here:
//! - `CreateProcessWithTokenW` needs the Secondary Logon service, and its command line ends at 1024 characters.
//! - Explorer's `IShellDispatch2::ShellExecute` tells neither the process nor why it failed, and waits for Explorer.
#![allow(unsafe_code)]

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, EXTENDED_STARTUPINFO_PRESENT,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, PROCESS_CREATE_PROCESS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOEXW, UpdateProcThreadAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use windows::core::{Owned, PCWSTR, PWSTR};

use super::user::{is_elevated, is_elevated_token, token_of, user_id, user_of};
use super::{io_error, size_u32};
use crate::command_line::windows_arguments;

/// The neutral call has checked what this gets.
pub(crate) fn start_unelevated(program: &Path, args: &[&str], folder: &Path) -> io::Result<u32> {
    // Windows would run cmd.exe for a .bat or .cmd, which reads the arguments by other rules.
    if !program
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        let why = format!("{} is not an .exe", program.display());
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    if is_elevated()? {
        return start_from_desktop(program, args, folder);
    }
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(folder)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command.spawn()?.id())
}

/// The process that shows the desktop, and its token, once both are known to be this user's and without admin
/// rights: what is started from it gets the same.
fn desktop() -> io::Result<(Owned<HANDLE>, Owned<HANDLE>)> {
    // SAFETY: takes no arguments; a null handle means that no desktop is there.
    let window = unsafe { GetShellWindow() };
    let mut pid = 0;
    // SAFETY: `pid` is a live local; a null or closed window leaves it 0.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
    if pid == 0 {
        let why = "no desktop is up yet, so there is nothing to start it from";
        return Err(io::Error::new(io::ErrorKind::NotConnected, why));
    }
    let access = PROCESS_CREATE_PROCESS | PROCESS_QUERY_LIMITED_INFORMATION;
    let another = "the desktop is another user's than this process";
    let refused = |why| io::Error::new(io::ErrorKind::PermissionDenied, why);
    // Even an administrator's program can't open another user's Explorer.
    let denied = |e: io::Error| match e.kind() {
        io::ErrorKind::PermissionDenied => refused(another),
        _ => e,
    };
    // SAFETY: plain values.
    let process = unsafe { OpenProcess(access, false, pid) }.map_err(|e| denied(io_error(e)))?;
    // SAFETY: OpenProcess just returned this open handle, and nothing else closes it.
    let process = unsafe { Owned::new(process) };
    let token = token_of(*process, TOKEN_QUERY | TOKEN_DUPLICATE).map_err(denied)?;
    if is_elevated_token(&token)? {
        let why = "the desktop itself runs as administrator, as it does when UAC is off";
        return Err(refused(why));
    }
    if user_of(&token)? != user_id()? {
        return Err(refused(another));
    }
    Ok((process, token))
}

/// The environment that a user gets at sign-in: this process's own may have been changed for its admin rights.
struct Environment(*mut std::ffi::c_void);

impl Environment {
    fn of(token: &Owned<HANDLE>) -> io::Result<Environment> {
        let mut block = std::ptr::null_mut();
        // SAFETY: `token` is open for query and duplicate; `block` is a live local the call writes one pointer to.
        unsafe { CreateEnvironmentBlock(&raw mut block, Some(**token), false) }
            .map_err(io_error)?;
        Ok(Environment(block))
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        // SAFETY: `CreateEnvironmentBlock` made it, and nothing else frees it.
        let _ = unsafe { DestroyEnvironmentBlock(self.0) };
    }
}

fn start_from_desktop(program: &Path, args: &[&str], folder: &Path) -> io::Result<u32> {
    let (desktop, token) = desktop()?;
    let environment = Environment::of(&token)?;

    let mut size = 0;
    // SAFETY: no list, as documented for asking its size, which goes to the live local. It "fails" then.
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &raw mut size) };
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    // SAFETY: `buffer` is writable, aligned for pointers and has the `size` bytes that Windows asked for.
    unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &raw mut size) }
        .map_err(io_error)?;
    // Dropped before `buffer` and `desktop`, which it points to: locals drop in reverse order.
    // SAFETY: the call above made the list, and nothing else deletes it.
    let list = unsafe { Owned::new(list) };
    let parent: *const HANDLE = &raw const *desktop;
    // SAFETY: the list has room for this one attribute, whose value is a handle open for PROCESS_CREATE_PROCESS. It
    // lives in `desktop`, which outlives the list and isn't moved.
    unsafe {
        UpdateProcThreadAttribute(
            *list,
            0,
            PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize,
            Some(parent.cast()),
            size_of::<HANDLE>(),
            None,
            None,
        )
    }
    .map_err(io_error)?;

    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
    let (file, folder) = (wide(program), wide(folder));
    // A path has no quote in it.
    let mut line: Vec<u16> = [u16::from(b'"')]
        .into_iter()
        .chain(program.as_os_str().encode_wide())
        .collect();
    line.extend(format!("\" {}\0", windows_arguments(args)).encode_utf16());
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_u32::<STARTUPINFOEXW>();
    startup.lpAttributeList = *list;
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: `file`, `line` and `folder` are NUL-terminated and, `line` being writable, live for the call; so does
    // `environment`, a Unicode block, as the flag says. `startup` is a STARTUPINFOEXW with its size in `cb`, as the other
    // flag says, and its list is complete. `started` is a live local.
    unsafe {
        CreateProcessW(
            PCWSTR(file.as_ptr()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            Some(environment.0),
            PCWSTR(folder.as_ptr()),
            (&raw const startup).cast(),
            &raw mut started,
        )
    }
    .map_err(io_error)?;
    // SAFETY: the call succeeded, so this handle is open, and nothing else closes it.
    drop(unsafe { Owned::new(started.hThread) });
    // SAFETY: as above.
    drop(unsafe { Owned::new(started.hProcess) });
    Ok(started.dwProcessId)
}
