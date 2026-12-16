//! Unix account lookups and ownership changes.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fs::{FileType, Gid, Mode, OFlags, Uid, fchown, fstat};

use crate::Owner;
use crate::platform::nofollow::{open_in, open_parent};

/// Whether this process runs as root (the effective uid is 0).
pub fn is_elevated() -> bool {
    rustix::process::geteuid().is_root()
}

pub(crate) fn geteuid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// The home folder and primary group of user `uid`, from the account database.
pub(crate) fn lookup(uid: u32) -> io::Result<(PathBuf, u32)> {
    /// A passwd entry never needs more than this.
    const MAX_BUF: usize = 1 << 20;
    let mut buf = vec![0u8; 1024];
    loop {
        // SAFETY: `passwd` is plain data (integers and pointers); all-zero is a valid value.
        let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: `pwd`, `found` and `buf` are live locals; the buffer length passed is its real
        // length. On success the strings in `pwd` point into `buf`, which outlives their use below.
        let rc = unsafe {
            libc::getpwuid_r(
                uid,
                &mut pwd,
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut found,
            )
        };
        if rc == libc::ERANGE && buf.len() < MAX_BUF {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if rc != 0 || found.is_null() {
            return Err(lookup_error(uid, rc));
        }
        // SAFETY: `found` is non-null, so `pw_dir` is a valid NUL-terminated string in `buf`.
        let home = unsafe { CStr::from_ptr(pwd.pw_dir) };
        let home = PathBuf::from(OsStr::from_bytes(home.to_bytes()));
        if !home.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("the home folder of uid {uid} is not an absolute path"),
            ));
        }
        return Ok((home, pwd.pw_gid));
    }
}

/// Why `getpwuid_r` found no entry for `uid`, from its return code `rc`. POSIX lets "no such
/// user" come back as 0 with no entry, or as `ENOENT`, `ESRCH`, `EBADF` or `EPERM`.
fn lookup_error(uid: u32, rc: i32) -> io::Error {
    match rc {
        0 | libc::ENOENT | libc::ESRCH | libc::EBADF | libc::EPERM => io::Error::new(
            io::ErrorKind::NotFound,
            format!("no account with uid {uid}"),
        ),
        rc => io::Error::from_raw_os_error(rc),
    }
}

/// Gives `path` to `owner`, reached without following a symlink the user could have planted
/// (see `nofollow`; `trust` as there) and changed through a handle, so nothing can be swapped in
/// between. Only a folder or a plain file with one name: see [`plain`].
pub(crate) fn hand_over(path: &Path, owner: Owner, trust: u32) -> io::Result<()> {
    let (dir, name) = open_parent(path, trust)?;
    let flags = OFlags::RDONLY | OFlags::NONBLOCK; // a FIFO must not block the open
    let file = open_in(&dir, name, flags, Mode::empty(), path)?;
    plain(&file, path)?;
    give(&file, owner)
}

/// Refuses anything but a folder or a regular file with no other name. A hard link the user made
/// to a file of root's would otherwise lead root's writes and `chown` to that file (Linux's
/// `protected_hardlinks` stops such links; macOS has nothing like it).
pub(crate) fn plain(file: &File, path: &Path) -> io::Result<()> {
    let st = fstat(file)?;
    match FileType::from_raw_mode(st.st_mode) {
        FileType::Directory => Ok(()),
        FileType::RegularFile if st.st_nlink == 1 => Ok(()),
        _ => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{}: not a plain file with one name (a hard link?), refused while acting for \
                 another user",
                path.display()
            ),
        )),
    }
}

/// Refuses anything but a regular file (a FIFO or device would block or mislead root). A file
/// with another name (a hard link) is refused too when root writes it (`write`), and when it
/// belongs to anyone but `owner` (a uid): a link to a file of root's would otherwise leak it.
pub(crate) fn regular(file: &File, path: &Path, write: bool, owner: u32) -> io::Result<()> {
    let st = fstat(file)?;
    let shared = st.st_nlink != 1 && (write || st.st_uid != owner);
    if FileType::from_raw_mode(st.st_mode) == FileType::RegularFile && !shared {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{}: not a regular file, or one with another name (a hard link?), refused while \
             acting for another user",
            path.display()
        ),
    ))
}

/// Gives the open `file` to `owner`.
pub(crate) fn give(file: &File, owner: Owner) -> io::Result<()> {
    let (uid, gid) = (Uid::from_raw(owner.uid), Gid::from_raw(owner.gid));
    fchown(file, Some(uid), Some(gid)).map_err(io::Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_no_such_user_code_is_not_found() {
        for rc in [0, libc::ENOENT, libc::ESRCH, libc::EBADF, libc::EPERM] {
            let e = lookup_error(7, rc);
            assert_eq!(e.kind(), io::ErrorKind::NotFound, "{rc}");
            assert_eq!(e.to_string(), "no account with uid 7");
        }
        assert_eq!(lookup_error(7, libc::EIO).raw_os_error(), Some(libc::EIO));
    }

    /// beals-files has the same walk; neither crate depends on the other, so the copies must
    /// stay equal.
    #[test]
    fn nofollow_is_the_same_as_beals_files() {
        assert!(
            include_str!("nofollow.rs")
                == include_str!("../../../beals-files/src/platform/nofollow.rs"),
            "crates/beals-instance/src/platform/nofollow.rs and its beals-files copy differ"
        );
    }
}
