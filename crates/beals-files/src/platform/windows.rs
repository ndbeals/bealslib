//! The Win32 calls the config files need and `std` can't make: creating a file or folder with its
//! permissions already set (never changed afterwards), and moving a file into place without
//! replacing anything.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::{Component, Path, Prefix};

use beals_platform::windows::io_error;
use windows::Win32::Foundation::HLOCAL;
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, MOVE_FILE_FLAGS, MoveFileExW,
};
use windows::core::{BOOL, Owned, PCWSTR};

/// `D:P` blocks inherited permissions. Full access for the current user's SID and SYSTEM, nothing
/// else. A folder's entries
/// inherit them, so what's created inside it is private too.
fn private_sddl(dir: bool) -> io::Result<String> {
    let sid = beals_platform::user_id()?;
    let inherit = if dir { "OICI" } else { "" };
    Ok(format!("D:P(A;{inherit};FA;;;{sid})(A;{inherit};FA;;;SY)"))
}

/// The shortest of Windows' old limits on a path's length, the NUL included: a file's is 260, a new
/// folder's 248. `std` uses the same one.
const OLD_LIMIT: usize = 248;

/// `path` made absolute, with the `\\?\` prefix that lifts the old limits: what `std` does for its
/// own calls. `None` if it needs no prefix: it is short, has one already or names a device.
fn verbatim(path: &Path) -> Option<Vec<u16>> {
    // Another spelling of the prefix, which `Path` doesn't know.
    if path.as_os_str().as_encoded_bytes().starts_with(br"\??\") {
        return None;
    }
    let absolute = std::path::absolute(path).ok()?;
    let mut wide: Vec<u16> = absolute.as_os_str().encode_wide().collect();
    if wide.len() + 1 < OLD_LIMIT {
        return None;
    }
    let Some(Component::Prefix(start)) = absolute.components().next() else {
        return None;
    };
    let (replaced, prefix) = match start.kind() {
        Prefix::Disk(_) => (0, r"\\?\"),
        // `\\server\share` becomes `\\?\UNC\server\share`. (path-ok)
        Prefix::UNC(..) => (2, r"\\?\UNC\"),
        _ => return None,
    };
    wide.splice(..replaced, prefix.encode_utf16());
    Some(wide)
}

/// A NUL-terminated UTF-16 copy of `path`, as the `W` functions want it, of any length.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains a NUL character",
        ));
    }
    if let Some(long) = verbatim(path) {
        wide = long;
    }
    wide.push(0);
    Ok(wide)
}

/// A security descriptor Windows allocated with `LocalAlloc`, freed on drop.
struct Descriptor(Owned<HLOCAL>);

/// Attributes that point into a `Descriptor`: the borrow stops it from being freed before them.
struct Attributes<'a> {
    raw: SECURITY_ATTRIBUTES,
    _descriptor: PhantomData<&'a Descriptor>,
}

impl Descriptor {
    /// # Safety
    /// `raw` is a valid descriptor allocated with `LocalAlloc`, which nothing else frees.
    unsafe fn new(raw: PSECURITY_DESCRIPTOR) -> Descriptor {
        // SAFETY: the caller hands over an allocation that LocalFree, which `Owned` calls, frees.
        Descriptor(unsafe { Owned::new(HLOCAL(raw.0)) })
    }

    fn from_sddl(sddl: &str) -> io::Result<Descriptor> {
        let wide: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR(std::ptr::null_mut());
        // SAFETY: `wide` is a live NUL-terminated string. `descriptor` is a live local the call
        // writes a LocalAlloc'd descriptor to.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(io_error)?;
        // SAFETY: the call succeeded, so this is its new descriptor, which only we have.
        Ok(unsafe { Descriptor::new(descriptor) })
    }

    /// Attributes that apply this descriptor to a new object.
    fn attributes(&self) -> Attributes<'_> {
        Attributes {
            raw: SECURITY_ATTRIBUTES {
                nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
                    .expect("SECURITY_ATTRIBUTES is a few bytes"),
                lpSecurityDescriptor: self.0.0,
                bInheritHandle: BOOL::from(false),
            },
            _descriptor: PhantomData,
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
        // LocalAlloc'd string pointer to.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                PSECURITY_DESCRIPTOR(self.0.0),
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
}

/// Creates a new file, open for writing, that only the current user and SYSTEM can open. The
/// permissions are part of the creation, so the file is never readable by anyone else. Fails if
/// the file exists.
pub(crate) fn create_private_file(path: &Path) -> io::Result<File> {
    let descriptor = Descriptor::from_sddl(&private_sddl(false)?)?;
    let attributes = descriptor.attributes();
    let path = wide(path)?;
    // SAFETY: `path` is a live NUL-terminated string and `attributes` (which borrows
    // `descriptor`, so it is still alive) is only read during the call. The sharing mode matches
    // what `std` uses, so another program (an antivirus, an indexer) isn't locked out.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            Some(&raw const attributes.raw),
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
    // SAFETY: `path` is a live NUL-terminated string and `attributes` (which borrows
    // `descriptor`, so it is still alive) is only read during the call.
    unsafe { CreateDirectoryW(PCWSTR(path.as_ptr()), Some(&raw const attributes.raw)) }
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
    // SAFETY: the call succeeded, so this is its new descriptor, which only we have.
    unsafe { Descriptor::new(descriptor) }.dacl_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_long_path_gets_the_prefix() {
        let long = "x".repeat(250);
        let wide = |path: &str| {
            let wide = wide(Path::new(path)).unwrap();
            String::from_utf16(wide.strip_suffix(&[0]).unwrap()).unwrap()
        };
        let prefixed = [
            (format!(r"C:\{long}"), format!(r"\\?\C:\{long}")), // path-ok
            (format!("C:/a/../{long}"), format!(r"\\?\C:\{long}")), // path-ok
            (
                format!(r"\\srv\share\{long}"), // path-ok
                format!(r"\\?\UNC\srv\share\{long}"),
            ),
        ];
        for (path, want) in prefixed {
            assert_eq!(wide(&path), want);
        }
        let relative = wide(&long);
        assert!(
            relative.starts_with(r"\\?\") && relative.ends_with(&long),
            "{relative}"
        );
        let same = [
            r"C:\short".to_owned(), // path-ok
            "short/../relative".to_owned(),
            String::new(),
            format!(r"\\?\C:\{long}"), // path-ok
            format!(r"\\?\UNC\srv\share\{long}"),
            format!(r"\??\C:\{long}"), // path-ok
            format!(r"\\.\pipe\{long}"),
        ];
        for path in same {
            assert_eq!(wide(&path), path);
        }
        // Either side of the limit, the NUL counted.
        let at = |len: usize| format!(r"C:\{}", "x".repeat(len - 4)); // path-ok
        assert_eq!(wide(&at(247)), at(247));
        assert_eq!(wide(&at(248)), format!(r"\\?\{}", at(248)));
    }
}
