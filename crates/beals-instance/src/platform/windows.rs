//! Windows helpers for the lock-file permission test.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::io;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::core::PWSTR;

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
            &raw mut descriptor,
        )
    };
    if status.0 != 0 {
        return Err(io::Error::from_raw_os_error(status.0.cast_signed()));
    }
    let mut text = PWSTR::null();
    // SAFETY: `descriptor` is the valid descriptor returned above; `text` is a live local the
    // call writes a LocalAlloc'd string pointer to, freed below.
    let converted = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut text,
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
    let code = e.code().0.cast_unsigned();
    if code >> 16 == 0x8007 {
        io::Error::from_raw_os_error((code & 0xFFFF).cast_signed())
    } else {
        io::Error::other(e)
    }
}
