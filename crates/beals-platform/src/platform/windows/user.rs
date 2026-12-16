//! The current user's SID and elevation (moved from beals-instance).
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

use super::{io_error, size_u32};

/// An owned kernel handle, closed on drop.
pub(super) struct OwnedHandle(pub(super) HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a handle this struct owns exclusively (returned by OpenProcessToken
        // and never closed elsewhere); closing it once here is the contract.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The current process user's SID as a string, e.g. `S-1-5-21-…-1001`. It is the same whether
/// or not the process is elevated. Looked up once per process.
pub(crate) fn user_id() -> io::Result<String> {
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
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }
        .map_err(io_error)?;
    let token = OwnedHandle(token);

    // TOKEN_USER is followed by the SID it points into, so ask for the size first. u64 storage
    // keeps the buffer aligned for TOKEN_USER's pointer field.
    let mut len = 0u32;
    // SAFETY: a null buffer of length 0 is the documented way to query the required size; `len`
    // is a live local. The call "fails" with ERROR_INSUFFICIENT_BUFFER, which is expected.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &raw mut len) };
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
            &raw mut len,
        )
    }
    .map_err(io_error)?;
    // SAFETY: the call above filled `buf` with a TOKEN_USER (aligned, see above); `buf` outlives
    // every use of `user`, including the SID pointer inside it.
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };

    let mut text = PWSTR::null();
    // SAFETY: `user.User.Sid` points to a valid SID inside `buf`; `text` is a live local the
    // call writes a LocalAlloc'd string pointer to, freed below.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &raw mut text) }.map_err(io_error)?;
    // SAFETY: on success `text` is a valid NUL-terminated wide string.
    let sid = unsafe { text.to_string() };
    // SAFETY: `text` was allocated by ConvertSidToStringSidW with LocalAlloc and is not used
    // after this.
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    sid.map_err(io::Error::other)
}

/// Whether this process runs with an elevated (administrator) token.
pub(crate) fn is_elevated() -> io::Result<bool> {
    let mut token = HANDLE::default();
    // SAFETY: as in current_user_sid: the pseudo-handle needs no closing, `token` is a live local.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }
        .map_err(io_error)?;
    let token = OwnedHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: `elevation` is a live writable TOKEN_ELEVATION and the size passed is its size.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_u32::<TOKEN_ELEVATION>(),
            &raw mut len,
        )
    }
    .map_err(io_error)?;
    Ok(elevation.TokenIsElevated != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_id_matches_whoami() {
        let sid = user_id().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        assert!(!sid.contains('\\'), "{sid}");
        // `whoami /user /fo csv /nh` prints "domain\user","S-1-…".
        let out = std::process::Command::new("whoami")
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains(&format!("\"{sid}\"")),
            "whoami: {text}, ours: {sid}"
        );
    }
}
