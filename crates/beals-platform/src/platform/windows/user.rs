//! The current user's SID and elevation (moved from beals-instance).
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::io;

use windows::Win32::Foundation::{HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{Owned, PWSTR};

use super::{io_error, size_u32};

/// This process's access token, open for queries.
fn own_token() -> io::Result<Owned<HANDLE>> {
    // SAFETY: takes nothing and returns a pseudo-handle that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    let mut token = HANDLE::default();
    // SAFETY: `process` is our own process; `token` is a live local the call writes one handle to.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) }.map_err(io_error)?;
    // SAFETY: the call succeeded, so `token` is an open handle, and nothing else closes it.
    Ok(unsafe { Owned::new(token) })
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
    let token = own_token()?;

    // TOKEN_USER is followed by the SID it points into, so ask for the size first. u64 storage
    // keeps the buffer aligned for TOKEN_USER's pointer field.
    let mut len = 0u32;
    // SAFETY: a null buffer of length 0 is the documented way to query the required size; `len`
    // is a live local. The call "fails" with ERROR_INSUFFICIENT_BUFFER, which is expected.
    let _ = unsafe { GetTokenInformation(*token, TokenUser, None, 0, &raw mut len) };
    if (len as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buf` is a live, writable, suitably aligned allocation of at least `len` bytes,
    // and `len` tells the call its size.
    unsafe {
        GetTokenInformation(
            *token,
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
    // call writes a LocalAlloc'd string pointer to.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &raw mut text) }.map_err(io_error)?;
    // SAFETY: the call above allocated it with LocalAlloc, and nothing else frees it.
    let _free_text = unsafe { Owned::new(HLOCAL(text.0.cast())) };
    // SAFETY: on success `text` is a valid NUL-terminated wide string, freed only on return.
    unsafe { text.to_string() }.map_err(io::Error::other)
}

/// Whether this process runs with an elevated (administrator) token.
pub(crate) fn is_elevated() -> io::Result<bool> {
    let token = own_token()?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: `elevation` is a live writable TOKEN_ELEVATION and the size passed is its size.
    unsafe {
        GetTokenInformation(
            *token,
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
