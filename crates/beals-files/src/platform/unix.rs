//! The same calls for Unix systems (Linux, macOS): permission bits instead of a Windows ACL.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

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
// shortcut: hard link plus remove needs a file system with hard links (not FAT or exFAT); switch
// to renameat2(RENAME_NOREPLACE) / renamex_np(RENAME_EXCL) if that bites.
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    // If this fails the caller gets `Err` although `to` now exists (carried over from the apps).
    fs::remove_file(from)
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

/// Flushes the folder's entry for a file that was just renamed into it, so the rename survives a
/// power cut. (`File::sync_all` is `F_FULLFSYNC` on macOS, which is what that system needs.)
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}
