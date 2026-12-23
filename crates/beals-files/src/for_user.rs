//! [`RealFs`](crate::RealFs) when root acts for another user (Unix): the same operations, but
//! every path is reached from `/` without following a symlink that user could have planted (see
//! `platform::nofollow`), and the rest happens relative to the folder that walk opened, through
//! handles, so nothing can be swapped in between. Unlike by path, a symlink as the file itself is
//! refused, not followed.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fd::{AsFd, OwnedFd};
use rustix::fs::{
    AtFlags, Dir, FileType, Gid, Mode, OFlags, Uid, fchmod, fchown, fsync, renameat, statat,
    unlinkat,
};
use rustix::io::Errno;

use crate::fs::{EntryKind, Meta, Replaced, Times, missing, read_part, temp_name};
use crate::platform::nofollow::{Create, open_dir, open_in, open_parent, refused};
use crate::platform::{is_root, rename_no_replace_in};

/// The user root acts for.
pub(crate) struct ForUser {
    pub(crate) app: &'static str,
    pub(crate) owner: (u32, u32),
    /// See `platform::nofollow`.
    pub(crate) trust: u32,
}

impl ForUser {
    pub(crate) fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let (dir, name) = match open_parent(path, self.trust) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        read_in(&dir, name, path, self.owner.0)
    }

    pub(crate) fn read_range(
        &self,
        path: &Path,
        offset: u64,
        len: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        let (dir, name) = match open_parent(path, self.trust) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        open_existing(&dir, name, path, self.owner.0)?
            .map(|file| read_part(&file, offset, len))
            .transpose()
    }

    pub(crate) fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        let (dir, name) = match open_parent(path, self.trust) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let st = match statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => return Ok(None),
            other => other?,
        };
        match FileType::from_raw_mode(st.st_mode) {
            FileType::Symlink => Err(refused(path, name)),
            FileType::RegularFile | FileType::Directory => {
                // NONBLOCK: it may have become a FIFO since.
                let flags = OFlags::RDONLY | OFlags::NONBLOCK;
                match open_in(&dir, name, flags, Mode::empty(), path) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                    file => Ok(Some(Meta::of(&file?.metadata()?))),
                }
            }
            // Never opened: that alone can act on a device.
            _ => Ok(Some(Meta {
                kind: EntryKind::Other,
                len: 0,
                modified: None,
                accessed: None,
                created: None,
            })),
        }
    }

    pub(crate) fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (from_dir, from_name) = open_parent(from, self.trust)?;
        // The same files as may be read: never a folder, or a file of someone else's that leaks.
        open_existing(&from_dir, from_name, from, self.owner.0)?.ok_or_else(|| missing(from))?;
        refuse_read_only(&from_dir, from_name, from)?;
        let (to_dir, to_name) = open_parent(to, self.trust)?;
        rename_no_replace_in(from_dir.as_fd(), from_name, to_dir.as_fd(), to_name)?;
        let _ = fsync(&to_dir); // the file is in place; see `sync_folder`
        let _ = fsync(&from_dir);
        Ok(())
    }

    pub(crate) fn set_times(&self, path: &Path, times: Times) -> io::Result<()> {
        let (dir, name) = open_parent(path, self.trust)?;
        let file = open_existing(&dir, name, path, self.owner.0)?.ok_or_else(|| missing(path))?;
        // Reading someone else's file can be fine; changing it for this user never is.
        if file.metadata()?.uid() != self.owner.0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} belongs to another user", path.display()),
            ));
        }
        refuse_read_only(&dir, name, path)?;
        times.set_on(&file)
    }

    /// The names of the folders in `dir`, or of everything else.
    pub(crate) fn list(&self, dir: &Path, folders: bool) -> io::Result<Option<Vec<String>>> {
        let fd = match open_dir(dir, self.trust, None) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let mut names = Vec::new();
        for entry in Dir::read_from(&fd)? {
            let entry = entry?;
            let name = entry.file_name();
            let kind = match entry.file_type() {
                FileType::Unknown => {
                    FileType::from_raw_mode(statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode)
                }
                kind => kind,
            };
            if (kind == FileType::Directory) == folders
                && let Ok(name) = name.to_str()
                && !matches!(name, "." | "..")
            {
                names.push(name.to_owned());
            }
        }
        names.sort();
        Ok(Some(names))
    }

    pub(crate) fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
        let create = Create {
            owner: is_root().then_some(self.owner),
            last_mode: Mode::from_raw_mode(if private { 0o700 } else { 0o777 }),
        };
        open_dir(dir, self.trust, Some(&create)).map(drop)
    }

    pub(crate) fn remove(&self, path: &Path) -> io::Result<()> {
        let (dir, name) = match open_parent(path, self.trust) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        match unlinkat(&dir, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// [`Fs::replace`](crate::Fs::replace), relative to the folder of `path`.
    pub(crate) fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced> {
        let (dir, name) = open_parent(path, self.trust)?;
        let Some(bytes) = new else {
            let current = read_in(&dir, name, path, self.owner.0)?;
            if current.as_deref() != expected {
                return Ok(Replaced::Changed);
            }
            if current.is_none() {
                return Ok(Replaced::Done);
            }
            refuse_read_only(&dir, name, path)?;
            return match unlinkat(&dir, name, AtFlags::empty()) {
                Ok(()) => Ok(Replaced::Done),
                Err(Errno::NOENT) => Ok(Replaced::Changed),
                Err(e) => Err(e.into()),
            };
        };
        if expected.is_some() {
            refuse_read_only(&dir, name, path)?;
        }
        // Private until the old file's mode is copied over, as by path.
        let mode = if private || expected.is_some() {
            0o600
        } else {
            0o666
        };
        let temp_name = temp_name(name, self.app);
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL;
        let mut file = open_in(&dir, &temp_name, flags, Mode::from_raw_mode(mode), path)?;
        // From here the file exists, and `temp` removes it on any early return.
        let temp = Temp {
            dir: &dir,
            name: temp_name,
        };
        file.write_all(bytes)?;
        beals_platform::sync_file(&file)?;
        match expected {
            None => {
                if is_root() {
                    give(&file, self.owner)?;
                }
                drop(file);
                // Never replaces: a file that has just appeared stays.
                match rename_no_replace_in(dir.as_fd(), temp.name.as_os_str(), dir.as_fd(), name) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                        return Ok(Replaced::Changed);
                    }
                    Err(e) => return Err(e),
                }
            }
            Some(expected) => {
                let Some(current) = open_existing(&dir, name, path, self.owner.0)? else {
                    return Ok(Replaced::Changed);
                };
                if read_all(&current)? != expected {
                    return Ok(Replaced::Changed);
                }
                let meta = current.metadata()?;
                if meta.permissions().readonly() {
                    return Err(read_only(path));
                }
                // The old file's owner and mode, set-id bits dropped, through the handle.
                if is_root() {
                    give(&file, (meta.uid(), meta.gid()))?;
                }
                fchmod(&file, Mode::from_raw_mode((meta.mode() & 0o777) as _))?;
                drop(file);
                renameat(&dir, &temp.name, &dir, name)?;
            }
        }
        temp.moved();
        let _ = fsync(&dir); // the file is in place; see `sync_folder`
        Ok(Replaced::Done)
    }
}

/// A temporary file in `dir`, removed on drop unless [`Temp::moved`] says it was moved in.
struct Temp<'a> {
    dir: &'a OwnedFd,
    name: OsString,
}

impl Temp<'_> {
    /// The temporary name is gone (renamed, or removed after a link): nothing to remove.
    fn moved(self) {
        std::mem::forget(self);
    }
}

impl Drop for Temp<'_> {
    fn drop(&mut self) {
        let _ = unlinkat(self.dir, &self.name, AtFlags::empty());
    }
}

/// The file `name` in `dir`, for reading, or `None` if there's none.
/// Only a regular file: NONBLOCK and the check keep a FIFO from blocking root. One of someone
/// else's (not `owner`, a uid) must also have one name and be readable by everybody, or a file of
/// root's, linked or moved into the user's folder, could leak.
fn open_existing(dir: &OwnedFd, name: &OsStr, path: &Path, owner: u32) -> io::Result<Option<File>> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK;
    let file = match open_in(dir, name, flags, Mode::empty(), path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    // The count alone can be raced: the user removes a name between our open and this look. So a
    // file of someone else's must also be one that everybody may read.
    let leaks = meta.uid() != owner && (meta.nlink() != 1 || meta.mode() & 0o004 == 0);
    if !meta.file_type().is_file() || leaks {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{}: not a regular file, or another's that not everybody may read or with a \
                 second name (a hard link?), refused while acting for another user",
                path.display()
            ),
        ));
    }
    Ok(Some(file))
}

fn read_in(dir: &OwnedFd, name: &OsStr, path: &Path, owner: u32) -> io::Result<Option<Vec<u8>>> {
    open_existing(dir, name, path, owner)?
        .map(|file| read_all(&file))
        .transpose()
}

fn read_all(mut file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn read_only(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{} is read-only", path.display()),
    )
}

/// Refuses a read-only `name`, as by path; a missing one is fine.
fn refuse_read_only(dir: &OwnedFd, name: &OsStr, path: &Path) -> io::Result<()> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(st)
            if FileType::from_raw_mode(st.st_mode) != FileType::Symlink
                && st.st_mode & 0o222 == 0 =>
        {
            Err(read_only(path))
        }
        Ok(_) | Err(Errno::NOENT) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn give(file: &File, (uid, gid): (u32, u32)) -> io::Result<()> {
    fchown(file, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid))).map_err(io::Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    /// Someone else's file with one name is read only if everybody may read it.
    #[test]
    fn a_private_file_of_someone_elses_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.toml");
        std::fs::write(&file, b"a").unwrap();
        let uid = std::fs::metadata(&file).unwrap().uid();
        let other = ForUser {
            app: "test",
            owner: (uid + 1, 0),
            trust: 0,
        };
        std::fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        let e = other.read(&file).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        std::fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
        assert_eq!(other.read(&file).unwrap(), Some(b"a".to_vec()));
    }
}
