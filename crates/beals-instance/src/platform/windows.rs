//! The current user's SID, for building permissions and endpoint names that admit only this user.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::io;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PWSTR;

/// An owned kernel handle, closed on drop.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a handle this struct owns exclusively (returned by OpenProcessToken
        // and never closed elsewhere); closing it once here is the contract.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The current process user's SID as a string, e.g. `S-1-5-21-…-1001`. It is the same whether
/// or not the process is elevated. Looked up once per process.
pub fn user_sid() -> io::Result<String> {
    static SID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(sid) = SID.get() {
        return Ok(sid.clone());
    }
    let sid = current_user_sid()?;
    Ok(SID.get_or_init(|| sid).clone())
}

fn current_user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing; `token` is a live
    // local the call writes one handle to, which `OwnedHandle` then owns.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.map_err(io_error)?;
    let token = OwnedHandle(token);

    // TOKEN_USER is followed by the SID it points into, so ask for the size first. u64 storage
    // keeps the buffer aligned for TOKEN_USER's pointer field.
    let mut len = 0u32;
    // SAFETY: a null buffer of length 0 is the documented way to query the required size; `len`
    // is a live local. The call "fails" with ERROR_INSUFFICIENT_BUFFER, which is expected.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut len) };
    if (len as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buf` is a live, writable, suitably aligned allocation of at least `len` bytes,
    // and `len` tells the call its size.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut len,
        )
    }
    .map_err(io_error)?;
    // SAFETY: the call above filled `buf` with a TOKEN_USER (aligned, see above); `buf` outlives
    // every use of `user`, including the SID pointer inside it.
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };

    let mut text = PWSTR::null();
    // SAFETY: `user.User.Sid` points to a valid SID inside `buf`; `text` is a live local the
    // call writes a LocalAlloc'd string pointer to, freed below.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) }.map_err(io_error)?;
    // SAFETY: on success `text` is a valid NUL-terminated wide string.
    let sid = unsafe { text.to_string() };
    // SAFETY: `text` was allocated by ConvertSidToStringSidW with LocalAlloc and is not used
    // after this.
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    sid.map_err(io::Error::other)
}

/// Whether this process runs with an elevated (administrator) token.
pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: as in current_user_sid: the pseudo-handle needs no closing, `token` is a live local.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let token = OwnedHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: `elevation` is a live writable TOKEN_ELEVATION and the size passed is its size.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

/// The permissions a file or folder actually has, as SDDL text.
#[cfg(test)]
pub(crate) fn dacl_of(path: &std::path::Path) -> io::Result<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW,
        SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    use windows::core::PCWSTR;

    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut descriptor = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
    // SAFETY: `path` is a live NUL-terminated string; `descriptor` is a live local the call
    // writes a LocalAlloc'd descriptor to, freed below.
    let status = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            None,
            None,
            &mut descriptor,
        )
    };
    if status.0 != 0 {
        return Err(io::Error::from_raw_os_error(status.0 as i32));
    }
    let mut text = PWSTR::null();
    // SAFETY: `descriptor` is the valid descriptor returned above; `text` is a live local the
    // call writes a LocalAlloc'd string pointer to, freed below.
    let converted = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            None,
        )
    }
    .map_err(io_error);
    // SAFETY: on success `text` is a valid NUL-terminated wide string.
    let sddl = converted.map(|()| unsafe { text.to_string() });
    // SAFETY: both pointers were allocated with LocalAlloc by the calls above (LocalFree accepts
    // null) and are not used after this.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
    }
    sddl?.map_err(io::Error::other)
}

/// Turns what the `windows` crate reports into an `io::Error` with the Win32 code, so callers
/// can tell a sharing violation or an existing name from other failures. (The crate's own
/// conversion keeps the whole HRESULT, whose Win32 errors look like `0x8007xxxx`.)
fn io_error(e: windows::core::Error) -> io::Error {
    let code = e.code().0 as u32;
    if code >> 16 == 0x8007 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(e)
    }
}
