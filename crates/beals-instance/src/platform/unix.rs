//! Unix account lookups and ownership changes.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::ffi::{CStr, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, CWD, Gid, Uid, chownat};

use crate::Owner;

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
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }
        if found.is_null() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no account with uid {uid}"),
            ));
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

/// Gives `path` to `owner`. A symlink is changed itself, not followed, so a link planted in a
/// user's folder cannot redirect root's `chown` to another file.
pub(crate) fn chown(path: &Path, owner: Owner) -> io::Result<()> {
    let (uid, gid) = (Uid::from_raw(owner.uid), Gid::from_raw(owner.gid));
    chownat(CWD, path, Some(uid), Some(gid), AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from)
}
