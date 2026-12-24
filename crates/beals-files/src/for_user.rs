//! [`RealFs`](crate::RealFs) when root acts for another user (Unix): the same operations, but
//! every path is reached from `/` without following a symlink that user could have planted (see
//! `beals_platform::acting_for_user`, which also has the rules for whose files are read), and the
//! rest happens relative to the folder that walk opened, through handles, so nothing can be swapped
//! in between. Unlike by path, a symlink as the file itself is refused, not followed.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use beals_platform::acting_for_user::{CheckedDir, User, give};
use rustix::fd::AsFd;
use rustix::fs::{AtFlags, Dir, FileType, Mode, fchmod, fsync, renameat, statat, unlinkat};
use rustix::io::Errno;

use crate::fs::{EntryKind, Meta, Replaced, Times, missing, read_part, temp_name};
use crate::platform::{is_root, rename_no_replace_in};

/// The user root acts for.
pub(crate) struct ForUser {
    pub(crate) app: &'static str,
    pub(crate) user: User,
}

impl ForUser {
    pub(crate) fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let (dir, name) = match self.user.open_parent(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        read_in(&dir, name)
    }

    pub(crate) fn read_range(
        &self,
        path: &Path,
        offset: u64,
        len: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        let (dir, name) = match self.user.open_parent(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        open_existing(&dir, name)?
            .map(|file| read_part(&file, offset, len))
            .transpose()
    }

    pub(crate) fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        let (dir, name) = match self.user.open_parent(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let st = match statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => return Ok(None),
            other => other?,
        };
        match FileType::from_raw_mode(st.st_mode) {
            // A symlink is refused there.
            FileType::RegularFile | FileType::Directory | FileType::Symlink => {
                match dir.open_for_metadata(name) {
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
        let (from_dir, from_name) = self.user.open_parent(from)?;
        // The same files as may be read: never a folder, or a file of someone else's that leaks.
        open_existing(&from_dir, from_name)?.ok_or_else(|| missing(from))?;
        refuse_read_only(&from_dir, from_name, from)?;
        let (to_dir, to_name) = self.user.open_parent(to)?;
        rename_no_replace_in(from_dir.as_fd(), from_name, to_dir.as_fd(), to_name)?;
        let _ = fsync(&to_dir); // the file is in place; see `sync_folder`
        let _ = fsync(&from_dir);
        Ok(())
    }

    pub(crate) fn set_times(&self, path: &Path, times: Times) -> io::Result<()> {
        let (dir, name) = self.user.open_parent(path)?;
        let file = open_existing(&dir, name)?.ok_or_else(|| missing(path))?;
        // Reading someone else's file can be fine; changing it for this user never is.
        if file.metadata()?.uid() != self.user.uid {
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
        let fd = match self.user.open_dir(dir) {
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
        let mode = Mode::from_raw_mode(if private { 0o700 } else { 0o777 });
        self.user.make_dir(dir, mode, is_root()).map(drop)
    }

    pub(crate) fn remove(&self, path: &Path) -> io::Result<()> {
        let (dir, name) = match self.user.open_parent(path) {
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
        let (dir, name) = self.user.open_parent(path)?;
        let Some(bytes) = new else {
            let current = read_in(&dir, name)?;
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
        let mut file = dir.create(&temp_name, Mode::from_raw_mode(mode))?;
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
                    give(&file, (self.user.uid, self.user.gid))?;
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
                let Some(current) = open_existing(&dir, name)? else {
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
    dir: &'a CheckedDir,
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

/// The file `name` in `dir`, for reading what may be told to the user, or `None` if there's none.
fn open_existing(dir: &CheckedDir, name: &OsStr) -> io::Result<Option<File>> {
    match dir.open_to_read(name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        file => file.map(Some),
    }
}

fn read_in(dir: &CheckedDir, name: &OsStr) -> io::Result<Option<Vec<u8>>> {
    open_existing(dir, name)?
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
fn refuse_read_only(dir: &CheckedDir, name: &OsStr, path: &Path) -> io::Result<()> {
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
