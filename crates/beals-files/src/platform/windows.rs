//! The Win32 calls the config files need and `std` can't make: creating a file or folder with its
//! permissions already set (never changed afterwards), and moving a file into place without
//! replacing anything.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, MOVE_FILE_FLAGS, MoveFileExW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, PCWSTR, PWSTR};

/// `D:P` blocks inherited permissions. Full access for the current user's SID and SYSTEM, nothing
/// else. A folder's entries
/// inherit them, so what's created inside it is private too.
fn private_sddl(dir: bool) -> io::Result<String> {
    let sid = user_sid()?;
    let inherit = if dir { "OICI" } else { "" };
    Ok(format!("D:P(A;{inherit};FA;;;{sid})(A;{inherit};FA;;;SY)"))
}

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
pub(crate) fn user_sid() -> io::Result<String> {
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

/// A NUL-terminated UTF-16 copy of `path`, as the `W` functions want it.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains a NUL character",
        ));
    }
    wide.push(0);
    Ok(wide)
}

/// A security descriptor allocated by Windows, freed on drop.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn from_sddl(sddl: &str) -> io::Result<Descriptor> {
        let wide: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
        // SAFETY: `wide` is a live NUL-terminated string. `descriptor` is a live local the call
        // writes a LocalAlloc'd descriptor to, which `Descriptor` then owns and frees.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .map_err(io_error)?;
        Ok(Descriptor(descriptor))
    }

    /// Attributes that apply this descriptor to a new object. They point into `self`, so they
    /// must not outlive it.
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: BOOL::from(false),
        }
    }

    /// The permissions part of the descriptor as SDDL text.
    #[cfg(test)]
    fn dacl_string(&self) -> io::Result<String> {
        use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
        use windows::Win32::Security::DACL_SECURITY_INFORMATION;
        use windows::core::PWSTR;

        let mut text = PWSTR::null();
        // SAFETY: `self.0` is a valid descriptor; `text` is a live local the call writes a
        // LocalAlloc'd string pointer to, freed below.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                self.0,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                None,
            )
        }
        .map_err(io_error)?;
        // SAFETY: on success `text` is a valid NUL-terminated wide string.
        let sddl = unsafe { text.to_string() };
        // SAFETY: `text` was allocated with LocalAlloc by the call above and isn't used after this.
        let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
        sddl.map_err(io::Error::other)
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated with LocalAlloc by the call that made it, is owned
        // only by this struct, and is freed here once.
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Creates a new file, open for writing, that only the current user and SYSTEM can open. The
/// permissions are part of the creation, so the file is never readable by anyone else. Fails if
/// the file exists.
pub(crate) fn create_private_file(path: &Path) -> io::Result<File> {
    let descriptor = Descriptor::from_sddl(&private_sddl(false)?)?;
    let attributes = descriptor.attributes();
    let path = wide(path)?;
    // SAFETY: `path` is a live NUL-terminated string and `attributes` (pointing into
    // `descriptor`, which is still alive) is only read during the call. The sharing mode matches
    // what `std` uses, so another program (an antivirus, an indexer) isn't locked out.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            Some(&raw const attributes),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(io_error)?;
    // SAFETY: CreateFileW returned a valid handle that nothing else owns; the `File` takes it over.
    Ok(unsafe { File::from_raw_handle(handle.0) })
}

/// Creates a folder (the parent must exist) that only the current user and SYSTEM can open, and
/// whose new contents inherit that. Fails if it exists.
pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    let descriptor = Descriptor::from_sddl(&private_sddl(true)?)?;
    let attributes = descriptor.attributes();
    let path = wide(path)?;
    // SAFETY: `path` is a live NUL-terminated string and `attributes` (pointing into
    // `descriptor`, which is still alive) is only read during the call.
    unsafe { CreateDirectoryW(PCWSTR(path.as_ptr()), Some(&raw const attributes)) }
        .map_err(io_error)
}

/// Renames `from` to `to`, failing with `AlreadyExists` if `to` exists. Unlike `std::fs::rename`,
/// never replaces. Both must be on the same volume.
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide(from)?, wide(to)?);
    // SAFETY: both are live NUL-terminated strings. Without MOVEFILE_REPLACE_EXISTING (or
    // MOVEFILE_COPY_ALLOWED) the call renames in place or fails.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(io_error)
}

/// What a private file (`dir: false`) or folder (`dir: true`) should have, as SDDL text.
#[cfg(test)]
pub(crate) fn private_dacl(dir: bool) -> io::Result<String> {
    Descriptor::from_sddl(&private_sddl(dir)?)?.dacl_string()
}

/// The permissions a file or folder actually has, as SDDL text.
#[cfg(test)]
pub(crate) fn dacl_of(path: &Path) -> io::Result<String> {
    use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::DACL_SECURITY_INFORMATION;

    let path = wide(path)?;
    let mut descriptor = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
    // SAFETY: `path` is a live NUL-terminated string; `descriptor` is a live local the call
    // writes a LocalAlloc'd descriptor to, which `Descriptor` then owns and frees.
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
    Descriptor(descriptor).dacl_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_sid_matches_whoami() {
        let sid = user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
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
