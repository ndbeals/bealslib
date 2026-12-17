//! Unix account lookups and ownership changes.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::ffi::{CStr, OsStr};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, FileType, Gid, Mode, OFlags, Uid, fchown, fstat, unlinkat};

use crate::Owner;
use crate::platform::nofollow::{open_in, open_parent};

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
        if rc != 0 || found.is_null() || pwd.pw_dir.is_null() {
            return Err(lookup_error(uid, rc));
        }
        // SAFETY: the call found an entry, so `pw_dir`, checked above not to be null, is a
        // NUL-terminated string in `buf`, which isn't touched while `home` borrows from it.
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

/// Gives the folder `path` to `owner`, reached without following a symlink the user could have
/// planted (see `nofollow`; `trust` as there) and changed through a handle. Never a file: by path,
/// one root made can't be told from one of root's that the user linked or moved there.
pub(crate) fn hand_over(path: &Path, owner: Owner, trust: u32) -> io::Result<()> {
    let (dir, name) = open_parent(path, trust)?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY;
    give(&open_in(&dir, name, flags, Mode::empty(), path)?, owner)
}

/// Creates `name` in `dir`, which must not exist, and gives it to `owner` at once, so an
/// interrupted start can hardly leave a file of root's.
pub(crate) fn create_for(
    dir: &OwnedFd,
    name: &OsStr,
    access: OFlags,
    owner: Owner,
    path: &Path,
) -> io::Result<File> {
    let flags = access | OFlags::CREATE | OFlags::EXCL;
    let file = open_in(dir, name, flags, Mode::from_raw_mode(0o666), path)?;
    if let Err(e) = give(&file, owner) {
        let _ = unlinkat(dir, name, AtFlags::empty());
        return Err(e);
    }
    Ok(file)
}

/// Refuses anything but a regular file (a FIFO or device would block or mislead root). Root writes
/// only a file of `owner`'s (a uid) with one name, and reads one of someone else's only with one
/// name, so a link to a file of root's can't leak it.
pub(crate) fn regular(file: &File, path: &Path, write: bool, owner: u32) -> io::Result<()> {
    let st = fstat(file)?;
    let (theirs, one_name) = (st.st_uid == owner, st.st_nlink == 1);
    // The count alone can be raced: the user removes a name between our open and this look.
    let fine = if write {
        theirs && one_name
    } else {
        theirs || one_name
    };
    if FileType::from_raw_mode(st.st_mode) == FileType::RegularFile && fine {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{}: not a regular file of that user's with one name, refused while acting for \
             another user (if no daemon is running, delete it)",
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

    /// The regression test for the owner rule: root writes only a file of the user's, however
    /// many names it has, and reads one of someone else's only with one name.
    #[test]
    fn regular_writes_only_the_owners_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("appd.lock");
        let file = File::create(&path).unwrap();
        let uid = fstat(&file).unwrap().st_uid;
        assert!(regular(&file, &path, true, uid).is_ok());
        let e = regular(&file, &path, true, uid + 1).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        assert!(regular(&file, &path, false, uid + 1).is_ok());
        std::fs::hard_link(&path, tmp.path().join("other")).unwrap();
        assert!(regular(&file, &path, true, uid).is_err());
        assert!(regular(&file, &path, false, uid).is_ok());
        assert!(regular(&file, &path, false, uid + 1).is_err());
    }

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
