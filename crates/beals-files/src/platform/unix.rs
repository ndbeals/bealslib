//! The same calls for Unix systems (Linux, macOS): permission bits instead of a Windows ACL.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use rustix::fd::BorrowedFd;
use rustix::fs::{AtFlags, CWD, linkat, unlinkat};
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
use rustix::fs::{RenameFlags, renameat_with};
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
use rustix::io::Errno;
use rustix::path::Arg;

/// Creates a new file, open for writing, that only the owner can open (`0600`). Fails if it exists.
pub(crate) fn create_private_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Creates a folder (the parent must exist) that only the owner can open (`0700`). Fails if it
/// exists.
pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)
}

/// Renames `from` to `to`, failing with `AlreadyExists` if `to` exists.
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    rename_no_replace_in(CWD, from, CWD, to)
}

/// [`rename_no_replace`], with each path relative to the open folder before it.
pub(crate) fn rename_no_replace_in(
    from_dir: BorrowedFd<'_>,
    from: impl Arg + Copy,
    to_dir: BorrowedFd<'_>,
    to: impl Arg + Copy,
) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    match renameat_with(from_dir, from, to_dir, to, RenameFlags::NOREPLACE) {
        // This kernel or file system can't: the hard link below may work.
        // (NOTSUP and OPNOTSUPP are one number on Linux and two on macOS.)
        Err(e) if [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&e) => {}
        done => return done.map_err(io::Error::from),
    }
    linkat(from_dir, from, to_dir, to, AtFlags::empty())?;
    // If this fails the caller gets `Err` although `to` now exists (carried over from the apps).
    unlinkat(from_dir, from, AtFlags::empty())?;
    Ok(())
}

/// Gives `to` the permission bits of `from`, so a replaced file keeps the mode the user chose. A
/// `from` that has gone is not an error: the rename that follows then just creates the file.
pub(crate) fn copy_mode(from: &Path, to: &Path) -> io::Result<()> {
    match fs::metadata(from) {
        Ok(meta) => fs::set_permissions(to, meta.permissions()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// True when the process is root, the only user who may hand a file to someone else.
pub(crate) fn is_root() -> bool {
    rustix::process::geteuid().is_root()
}

/// Gives `to` the owner of `from` (root only; otherwise nothing happens). A `from` that has gone
/// is not an error, like in [`copy_mode`].
pub(crate) fn copy_owner(from: &Path, to: &Path) -> io::Result<()> {
    if !is_root() {
        return Ok(());
    }
    match fs::metadata(from) {
        Ok(meta) => std::os::unix::fs::lchown(to, Some(meta.uid()), Some(meta.gid())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Makes `(uid, gid)` the owner of `path` (root only; otherwise nothing happens).
pub(crate) fn set_owner(path: &Path, (uid, gid): (u32, u32)) -> io::Result<()> {
    if !is_root() {
        return Ok(());
    }
    // lchown: never follow a link someone planted where root is about to hand a file over.
    std::os::unix::fs::lchown(path, Some(uid), Some(gid))
}

/// Flushes the folder's entry for a file that was just renamed into it, so the rename survives a
/// power cut.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    beals_platform::sync_file(&File::open(dir)?)
}
