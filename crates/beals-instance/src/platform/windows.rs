//! Windows helpers for the lock-file permission test.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::io;

use beals_platform::windows::io_error;
use windows::Win32::Foundation::HLOCAL;
use windows::core::{Owned, PWSTR};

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
    // writes a LocalAlloc'd descriptor to.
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
    // SAFETY: the call above allocated it with LocalAlloc, and nothing else frees it.
    let _free_descriptor = unsafe { Owned::new(HLOCAL(descriptor.0)) };
    let mut text = PWSTR::null();
    // SAFETY: `descriptor` is the valid descriptor returned above; `text` is a live local the
    // call writes a LocalAlloc'd string pointer to.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &raw mut text,
            None,
        )
    }
    .map_err(io_error)?;
    // SAFETY: the call above allocated it with LocalAlloc, and nothing else frees it.
    let _free_text = unsafe { Owned::new(HLOCAL(text.0.cast())) };
    // SAFETY: on success `text` is a valid NUL-terminated wide string, freed only on return.
    unsafe { text.to_string() }.map_err(io::Error::other)
}
