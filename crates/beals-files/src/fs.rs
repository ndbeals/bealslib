//! What a config store needs from the file system, and the real thing.
//!
//! [`Fs`] has one job beyond plain reads: [`Fs::replace`] changes a file only if it still holds
//! what the caller last saw, so a hand edit made in the meantime is never overwritten. Nothing
//! here reads the clock or retries; callers pass in the time and decide what to retry.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::platform;

/// How [`Fs::replace`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replaced {
    Done,
    /// The file wasn't what was expected, so nothing was written or deleted.
    Changed,
}

/// What a path is. See [`Meta`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
    /// A pipe, a socket or a device.
    Other,
}

/// What [`Fs::metadata`] says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    pub kind: EntryKind,
    /// A file's size in bytes; 0 for anything else.
    pub len: u64,
    /// `None` where the system doesn't say, as for the other times.
    pub modified: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub created: Option<SystemTime>,
}

impl Meta {
    pub(crate) fn of(meta: &fs::Metadata) -> Meta {
        let kind = if meta.is_file() {
            EntryKind::File
        } else if meta.is_dir() {
            EntryKind::Folder
        } else {
            EntryKind::Other
        };
        Meta {
            kind,
            len: if meta.is_file() { meta.len() } else { 0 },
            modified: meta.modified().ok(),
            accessed: meta.accessed().ok(),
            created: meta.created().ok(),
        }
    }
}

/// The times [`Fs::set_times`] sets; `None` leaves one as it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Times {
    pub modified: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
}

impl Times {
    pub(crate) fn set_on(self, file: &File) -> io::Result<()> {
        let mut times = fs::FileTimes::new();
        if let Some(t) = self.modified {
            times = times.set_modified(t);
        }
        if let Some(t) = self.accessed {
            times = times.set_accessed(t);
        }
        file.set_times(times)
    }
}

/// The file system, as the config store sees it.
///
/// Every write is whole or absent, so there is no append, no writing in place and no open file to
/// write to. Folders are never removed or moved.
pub trait Fs: Send + 'static {
    /// The file's bytes, or `None` if it doesn't exist (or its folder doesn't). Follows symlinks.
    ///
    /// # Errors
    ///
    /// Returns any I/O error other than the file not existing.
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>>;

    /// The names of the files (not folders) in `dir`, sorted, or `None` if `dir` doesn't exist.
    /// Names that aren't valid Unicode are left out.
    ///
    /// # Errors
    ///
    /// Returns any I/O error other than `dir` not existing.
    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>>;

    /// What is at `path`, or `None` if nothing is (or its folder doesn't exist). Follows symlinks.
    ///
    /// # Errors
    ///
    /// Returns any I/O error other than nothing being there.
    fn metadata(&self, path: &Path) -> io::Result<Option<Meta>>;

    /// Whether there's anything at `path`: a file, a folder or something else. Follows symlinks.
    ///
    /// # Errors
    ///
    /// As for [`Fs::metadata`]: a path that can't be looked at is an error, not `false`.
    fn exists(&self, path: &Path) -> io::Result<bool> {
        Ok(self.metadata(path)?.is_some())
    }

    /// At most `len` of the file's bytes, from `offset`: fewer where the file ends first, none
    /// past its end. `None` if it doesn't exist. Follows symlinks. The default reads the whole
    /// file; [`RealFs`] reads only the part.
    ///
    /// # Errors
    ///
    /// As for [`Fs::read`].
    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Option<Vec<u8>>> {
        Ok(self.read(path)?.map(|bytes| {
            let start = usize::try_from(offset).map_or(bytes.len(), |n| n.min(bytes.len()));
            let end = start.saturating_add(len).min(bytes.len());
            bytes[start..end].to_vec()
        }))
    }

    /// The names of the folders in `dir`, sorted, or `None` if `dir` doesn't exist. A symlink to a
    /// folder is not one: [`Fs::list`] has it. Names that aren't valid Unicode are left out.
    ///
    /// # Errors
    ///
    /// Returns any I/O error other than `dir` not existing. The default is `Unsupported`.
    fn list_folders(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        let _ = dir;
        Err(io::ErrorKind::Unsupported.into())
    }

    /// The paths (starting with `dir`) of what [`Fs::list`] finds in `dir` and every folder below
    /// it, sorted, or `None` if `dir` doesn't exist. Doesn't go through symlinks, so it always
    /// ends. A folder that goes away meanwhile is skipped.
    ///
    /// # Errors
    ///
    /// Returns the first error from listing a folder.
    fn walk(&self, dir: &Path) -> io::Result<Option<Vec<PathBuf>>> {
        let Some(names) = self.list(dir)? else {
            return Ok(None);
        };
        let mut files: Vec<PathBuf> = names.iter().map(|name| dir.join(name)).collect();
        let mut folders = vec![dir.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for name in self.list_folders(&folder)?.unwrap_or_default() {
                let sub = folder.join(name);
                let names = self.list(&sub)?.unwrap_or_default();
                files.extend(names.iter().map(|name| sub.join(name)));
                folders.push(sub);
            }
        }
        files.sort();
        Ok(Some(files))
    }

    /// Creates `dir` and any missing parents (they go to the owner too, see
    /// [`RealFs::with_owner`]). Does nothing if `dir` exists, whatever its
    /// permissions. A `private` folder is created with permissions that admit only the current
    /// user and SYSTEM, and what's created inside inherits them; parents are made normally. On Unix
    /// it is `0700` and nothing is inherited, so ask for `private` files too.
    ///
    /// # Errors
    ///
    /// Returns the I/O error if `dir` or a missing parent can't be created.
    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()>;

    /// Replaces the file at `path` with `new`, or deletes it if `new` is `None`, but only if it
    /// holds `expected` (`None`: doesn't exist). Otherwise returns [`Replaced::Changed`] and
    /// touches nothing.
    ///
    /// - `new` is written to a temporary file in the same folder, flushed, and then renamed over
    ///   `path`. The target's content is compared just before the rename, so a change made in
    ///   the instant between the two can still be overwritten.
    /// - A file with `expected: None` is moved into place without replacing, so one that has
    ///   just appeared is never overwritten.
    /// - A `private` file is created with permissions that admit only the current user and
    ///   SYSTEM, and keeps them through the rename; replacing a file that has other permissions
    ///   gives the new version these. Other files get their folder's normal permissions. On Unix
    ///   a new `private` file is `0600`, and a replace always keeps the old file's mode (a file
    ///   the user made as `0644` stays so).
    /// - If `path` is a symlink, the file it points to is replaced and the link stays. A broken
    ///   link is an error. Deleting removes the link, not the file it points to. Acting for
    ///   another user ([`RealFs::with_owner`]), a symlink is refused instead.
    /// - A read-only file is refused (`PermissionDenied`). Other errors, including a file that
    ///   another program holds locked, are returned as they are and leave the original untouched.
    /// - Nothing is left behind on failure, unless the temporary file can't be removed. Folders
    ///   are not created.
    ///
    /// # Errors
    ///
    /// Returns the I/O error if the file can't be read, the temporary file can't be written, or
    /// the rename or delete fails; a read-only target is `PermissionDenied`.
    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced>;

    /// Creates a file that must not exist yet (`AlreadyExists` if it does), for backups and kept
    /// copies. It's complete or absent: the bytes go to a temporary file that is then moved in.
    ///
    /// # Errors
    ///
    /// `AlreadyExists` if `path` exists; otherwise the I/O error from writing or moving the file.
    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
        match self.replace(path, None, Some(bytes), private)? {
            Replaced::Done => Ok(()),
            Replaced::Changed => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", path.display()),
            )),
        }
    }

    /// Copies the content of the file `from` to `to`, which must not exist yet, as
    /// [`Fs::write_new`] does. Not its times or permissions: ask for a `private` copy of a private
    /// file. The whole file is held in memory meanwhile.
    ///
    /// # Errors
    ///
    /// `NotFound` if `from` doesn't exist, `AlreadyExists` if `to` does; otherwise the I/O error.
    fn copy_new(&self, from: &Path, to: &Path, private: bool) -> io::Result<()> {
        let bytes = self.read(from)?.ok_or_else(|| missing(from))?;
        self.write_new(to, &bytes, private)
    }

    /// Moves the file `from` to `to`, which must not exist yet, in one step. It keeps its times and
    /// permissions. Both must be on the same drive. A symlink is moved itself, not the file it
    /// points to; acting for another user ([`RealFs::with_owner`]), it is refused instead.
    ///
    /// Unlike [`Fs::replace`] it doesn't check what the file holds.
    ///
    /// # Errors
    ///
    /// `NotFound` if `from` doesn't exist, `AlreadyExists` if `to` does, `PermissionDenied` if
    /// `from` is read-only; a folder is refused. Otherwise the I/O error, such as `CrossesDevices`.
    /// The default is `Unsupported`.
    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        let _ = (from, to);
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Sets the times of the file at `path`. Follows symlinks.
    ///
    /// # Errors
    ///
    /// `NotFound` if it doesn't exist, `PermissionDenied` if it is read-only; anything but a file is
    /// refused. Otherwise the I/O error. The default is `Unsupported`.
    fn set_times(&self, path: &Path, times: Times) -> io::Result<()> {
        let _ = (path, times);
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Deletes a file the daemon made itself, like a leftover temporary file (see
    /// [`is_temp_name`]). A file that's already gone is fine. Never use it on the user's files:
    /// that's [`Fs::replace`].
    ///
    /// # Errors
    ///
    /// Returns the I/O error if the file exists but can't be deleted.
    fn remove(&self, path: &Path) -> io::Result<()>;

    /// Waits between retries. Tests replace it with something that doesn't sleep.
    fn pause(&self, d: Duration);
}

/// The real file system. `app` names the program using it: its temporary files end in
/// `.<app>-tmp`, so one program never mistakes another's leftovers for its own.
#[derive(Debug, Clone, Copy)]
pub struct RealFs {
    app: &'static str,
    owner: Option<(u32, u32)>,
    refuses_links: bool,
    /// Besides root, the uid whose symlinks are followed when acting for another user (tests set
    /// their own; see `beals_platform::acting_for_user`).
    #[cfg_attr(not(unix), allow(dead_code))]
    trust: u32,
}

impl RealFs {
    #[must_use]
    pub const fn new(app: &'static str) -> RealFs {
        RealFs {
            app,
            owner: None,
            refuses_links: false,
            trust: 0,
        }
    }

    #[cfg(all(test, unix))]
    const fn trusting(self, trust: u32) -> RealFs {
        RealFs { trust, ..self }
    }

    /// Running as root for a user: new files and folders get this `(uid, gid)`, and a replaced
    /// file keeps its old owner. The ownership changes happen only when the process is root, and
    /// never on Windows; the symlink rules below apply whenever an owner is given (Unix).
    ///
    /// The owner is the user's: when root acts for one, `XDG_*` variables are ignored (see
    /// `ActFor` in beals-instance), so a user with custom XDG folders won't find these files.
    ///
    /// With an owner (Unix), no symlink that user could have planted is followed, on the way to a
    /// file or as the file itself: only root's own symlinks in root's own folders are, such as
    /// `/home -> /usr/home`. Anything else is refused with `PermissionDenied`, so a user whose
    /// config folder is a symlink they made (a dotfile manager, say) can't be served this way.
    /// Paths must be absolute. Every call then works through handles on the folder it checked.
    #[must_use]
    pub const fn with_owner(self, owner: Option<(u32, u32)>) -> RealFs {
        RealFs { owner, ..self }
    }

    /// With `true`, every call fails with `PermissionDenied` for a path that is a symbolic link or a junction, or is
    /// reached through one in the program's own folders, as [`links::check`](crate::links::check) says with the name
    /// given to [`RealFs::new`]. For a program that runs as administrator in folders that belong to the user:
    ///
    /// ```
    /// # let is_elevated = false;
    /// let fs = beals_files::RealFs::new("myapp").refusing_links(is_elevated);
    /// ```
    ///
    /// The user's own links there, such as those of a dotfile manager, are refused too.
    #[must_use]
    pub const fn refusing_links(self, refuses_links: bool) -> RealFs {
        RealFs {
            refuses_links,
            ..self
        }
    }
}

impl RealFs {
    /// Makes `bytes` the content of `path`, whatever it holds now: for a program's output, such as the
    /// file named after `-o`. A file that people edit too is [`Fs::replace`]'s.
    ///
    /// - A file is replaced whole, as by [`Fs::replace`]: after an error an earlier one is as it was. It
    ///   keeps its mode on Unix, and a symlink to it stays. A broken link is an error.
    /// - A device or a pipe (`/dev/null`, `/dev/stdout`) takes the bytes itself, and nothing takes its
    ///   place. Opening a pipe waits for its reader.
    ///
    /// # Errors
    ///
    /// Returns the I/O error if the file can't be written: `PermissionDenied` if it is read-only, this
    /// user may not write to it, or its folder takes no new file. With [`RealFs::with_owner`] it is
    /// `Unsupported`.
    pub fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.owner.is_some() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.check_links(path)?;
        // Opened though a rename doesn't need it: a rename could replace a file this user may not write to.
        let exists = match OpenOptions::new().write(true).open(path) {
            Ok(mut file) => {
                if !file.metadata()?.is_file() {
                    return file.write_all(bytes);
                }
                true
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        let target = resolve_link(path)?;
        // Private until it has the old file's mode, as in `write_over`.
        let temp = TempFile::write(&target, bytes, cfg!(unix) && exists, self.app)?;
        move_over(temp, &target)
    }

    fn check_links(&self, path: &Path) -> io::Result<()> {
        if self.refuses_links {
            crate::links::check(self.app, path)?;
        }
        Ok(())
    }

    /// Acting for another user (Unix): see `for_user`.
    #[cfg(unix)]
    fn for_user(&self) -> Option<crate::for_user::ForUser> {
        self.owner.map(|(uid, gid)| crate::for_user::ForUser {
            app: self.app,
            user: beals_platform::acting_for_user::User {
                uid,
                gid,
                trust: self.trust,
            },
        })
    }
}

impl Fs for RealFs {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.check_links(path)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.read(path);
        }
        read_if_exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.check_links(dir)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.list(dir, false);
        }
        names_in(dir, false)
    }

    fn list_folders(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.check_links(dir)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.list(dir, true);
        }
        names_in(dir, true)
    }

    fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        self.check_links(path)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.metadata(path);
        }
        match fs::metadata(path) {
            Ok(meta) => Ok(Some(Meta::of(&meta))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Option<Vec<u8>>> {
        self.check_links(path)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.read_range(path, offset, len);
        }
        match File::open(path) {
            Ok(file) => read_part(&file, offset, len).map(Some),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
        self.check_links(dir)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.create_dir(dir, private);
        }
        // Parents that don't exist yet, nearest first; they are made top-down so each can be
        // handed to the owner (create_dir_all would leave them to root).
        let missing: Vec<&Path> = dir
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
            .take_while(|p| !p.exists())
            .collect();
        for parent in missing.into_iter().rev() {
            match fs::create_dir(parent) {
                Ok(()) =>
                {
                    #[cfg(unix)]
                    if let Some(owner) = self.owner {
                        platform::set_owner(parent, owner)?;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && parent.is_dir() => {}
                Err(e) => return Err(e),
            }
        }
        let made = if private {
            platform::create_private_dir(dir)
        } else {
            fs::create_dir(dir)
        };
        match made {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => Ok(()),
            Ok(()) => {
                #[cfg(unix)]
                if let Some(owner) = self.owner {
                    platform::set_owner(dir, owner)?;
                }
                Ok(())
            }
            other => other,
        }
    }

    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced> {
        self.check_links(path)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.replace(path, expected, new, private);
        }
        // Find the real file first: a broken link must fail before anything is written.
        let target = resolve_link(path)?;
        match new {
            Some(bytes) => write_over(&target, expected, bytes, private, self.app, self.owner),
            None => delete_if(path, expected),
        }
    }

    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.check_links(from)?;
        self.check_links(to)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.rename_new(from, to);
        }
        if fs::symlink_metadata(from)?.is_dir() {
            return Err(is_folder(from));
        }
        refuse_read_only(from)?;
        platform::rename_no_replace(from, to)?;
        sync_folder(to);
        sync_folder(from);
        Ok(())
    }

    fn set_times(&self, path: &Path, times: Times) -> io::Result<()> {
        self.check_links(path)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.set_times(path, times);
        }
        // Before it is opened: opening a pipe waits.
        if !fs::metadata(path)?.is_file() {
            return Err(not_a_file(path));
        }
        refuse_read_only(path)?;
        // Windows wants a handle that may write; on Unix being the owner is enough.
        let file = OpenOptions::new()
            .read(true)
            .write(cfg!(windows))
            .open(path)?;
        times.set_on(&file)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.check_links(path)?;
        #[cfg(unix)]
        if let Some(user) = self.for_user() {
            return user.remove(path);
        }
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn pause(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// The names of the folders in `dir`, or of everything else, sorted.
fn names_in(dir: &Path, folders: bool) -> io::Result<Option<Vec<String>>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() == folders
            && let Ok(name) = entry.file_name().into_string()
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(Some(names))
}

/// At most `len` bytes of `file`, from `offset`.
pub(crate) fn read_part(mut file: &File, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(len as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn missing(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("{} doesn't exist", path.display()),
    )
}

pub(crate) fn is_folder(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::IsADirectory,
        format!("{} is a folder", path.display()),
    )
}

pub(crate) fn not_a_file(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{} is not a file", path.display()),
    )
}

fn read_if_exists(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The file that really holds `path`'s content: `path` itself, or what it links to.
fn resolve_link(path: &Path) -> io::Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => match fs::canonicalize(path) {
            Ok(real) => Ok(real),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(io::Error::other(format!(
                "{} is a link to a file that doesn't exist",
                path.display()
            ))),
            Err(e) => Err(e),
        },
        Ok(_) => Ok(path.to_path_buf()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(path.to_path_buf()),
        Err(e) => Err(e),
    }
}

/// Fails if the file at `path` is read-only, as [`RealFs`] does before it replaces or deletes one: for a
/// program that checks several files before it writes the first. A missing file is fine.
///
/// It goes by the file's mode or attribute, not by what this user may do: a rename can replace a
/// read-only file on Windows, and so can a delete, and root may write to any. The user marked it for
/// a reason.
///
/// # Errors
///
/// `PermissionDenied` if it is read-only.
pub fn refuse_read_only(path: &Path) -> io::Result<()> {
    match fs::metadata(path) {
        Ok(meta) if meta.permissions().readonly() => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is read-only", path.display()),
        )),
        _ => Ok(()),
    }
}

fn delete_if(path: &Path, expected: Option<&[u8]>) -> io::Result<Replaced> {
    let current = read_if_exists(path)?;
    if current.as_deref() != expected {
        return Ok(Replaced::Changed);
    }
    if current.is_none() {
        return Ok(Replaced::Done);
    }
    refuse_read_only(path)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(Replaced::Done),
        // It was there a moment ago: somebody else just changed it.
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Replaced::Changed),
        Err(e) => Err(e),
    }
}

fn write_over(
    target: &Path,
    expected: Option<&[u8]>,
    bytes: &[u8],
    private: bool,
    app: &str,
    owner: Option<(u32, u32)>,
) -> io::Result<Replaced> {
    #[cfg(not(unix))]
    let _ = owner;
    // Before the temporary file, so a refused write leaves nothing behind.
    if expected.is_some() {
        refuse_read_only(target)?;
        // Root's rename would put a file where a device was.
        if fs::metadata(target).is_ok_and(|meta| !meta.is_file()) {
            return Err(not_a_file(target));
        }
    }
    // On Unix a file that exists gets its mode copied over the temp file's before the rename, so
    // the temp file starts private: its bytes are never readable by others, even briefly.
    let temp_private = private || (cfg!(unix) && expected.is_some());
    let mut temp = TempFile::write(target, bytes, temp_private, app)?;
    match expected {
        None => match give_owner(temp.path(), owner)
            .and_then(|()| platform::rename_no_replace(temp.path(), target))
        {
            Ok(()) => {
                temp.moved();
                sync_folder(target);
                Ok(Replaced::Done)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Replaced::Changed),
            Err(e) => Err(e),
        },
        Some(expected) => {
            if read_if_exists(target)?.as_deref() != Some(expected) {
                return Ok(Replaced::Changed);
            }
            move_over(temp, target)?;
            Ok(Replaced::Done)
        }
    }
}

/// Renames `temp` over `target`, if that isn't read-only.
fn move_over(mut temp: TempFile, target: &Path) -> io::Result<()> {
    refuse_read_only(target)?;
    // The user's mode stays, private or not (spec: a hand-made 0644 file isn't tightened).
    #[cfg(unix)]
    {
        // Owner first: a chown by root clears setuid/setgid, which the mode must keep. The
        // temp file is 0600 until the mode is copied, so it is never more readable.
        platform::copy_owner(target, temp.path())?;
        platform::copy_mode(target, temp.path())?;
    }
    fs::rename(temp.path(), target)?;
    temp.moved();
    sync_folder(target);
    Ok(())
}

/// Gives a new file its owner (Unix, root only).
#[cfg_attr(
    not(unix),
    allow(
        clippy::unnecessary_wraps,
        reason = "setting the owner can fail on Unix"
    )
)]
fn give_owner(path: &Path, owner: Option<(u32, u32)>) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(owner) = owner {
        return platform::set_owner(path, owner);
    }
    #[cfg(not(unix))]
    let _ = (path, owner);
    Ok(())
}

/// Flushes the folder after a rename into it (Unix only). The file is already in place, so a
/// failure here is not reported as a failed save.
fn sync_folder(target: &Path) {
    #[cfg(unix)]
    if let Some(dir) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = platform::sync_dir(dir);
    }
    #[cfg(not(unix))]
    let _ = target;
}

/// Numbers the temporary files of this process.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A new temporary name for the file `name`: `.<name>.<pid>-<n>.<app>-tmp`.
pub(crate) fn temp_name(name: &OsStr, app: &str) -> OsString {
    let mut temp = OsString::from(".");
    temp.push(name);
    temp.push(format!(
        ".{}-{}.{app}-tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    temp
}

/// A temporary file beside its target, removed on drop unless [`TempFile::moved`] says it has
/// been moved into place.
struct TempFile {
    path: PathBuf,
    present: bool,
}

impl TempFile {
    /// Creates `.<file>.<pid>-<n>.<app>-tmp` next to `target`, writes `bytes` and flushes them
    /// to disk. A failure removes the file again.
    fn write(target: &Path, bytes: &[u8], private: bool, app: &str) -> io::Result<TempFile> {
        let name = target.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "the path has no file name")
        })?;
        let path = target.with_file_name(temp_name(name, app));
        // Never reuses a name: if it exists, that file isn't ours to overwrite.
        let file = if private {
            platform::create_private_file(&path)?
        } else {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?
        };
        // From here the file exists, and `temp` removes it on any early return.
        let temp = TempFile {
            path,
            present: true,
        };
        fill(file, bytes)?;
        Ok(temp)
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn moved(&mut self) {
        self.present = false;
    }
}

/// Writes `bytes` and flushes them to disk, then closes the file (a rename needs it closed).
fn fill(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    beals_platform::sync_file(&file)
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.present {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Whether `name` looks like a temporary file left by [`Fs::replace`]:
/// `.<file>.<pid>-<n>.<app>-tmp`. Startup deletes these, and only these.
#[must_use]
pub fn is_temp_name(name: &str, app: &str) -> bool {
    let Some(rest) = name
        .strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(format!(".{app}-tmp").as_str()))
    else {
        return false;
    };
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    rest.rsplit_once('.')
        .and_then(|(file, ids)| ids.split_once('-').map(|ids| (file, ids)))
        .is_some_and(|(file, (pid, n))| !file.is_empty() && digits(pid) && digits(n))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What every [`Fs`] does alike, in the empty folder `root`.
    pub(crate) fn behaves(fs: &impl Fs, root: &Path) {
        let kind = |e: io::Result<()>| e.unwrap_err().kind();
        let (a, sub) = (root.join("a.toml"), root.join("sub"));
        let deep = sub.join("deep").join("c.toml");
        fs.create_dir(&sub.join("deep"), false).unwrap();
        fs.write_new(&a, b"0123456789", false).unwrap();
        fs.write_new(&deep, b"c", false).unwrap();
        assert_eq!(
            kind(fs.write_new(&a, b"x", false)),
            io::ErrorKind::AlreadyExists
        );
        let orphan = root.join("none").join("a.toml");
        assert_eq!(
            kind(fs.write_new(&orphan, b"x", false)),
            io::ErrorKind::NotFound
        );

        let meta = fs.metadata(&a).unwrap().unwrap();
        assert_eq!((meta.kind, meta.len), (EntryKind::File, 10));
        assert!(meta.modified.is_some());
        let meta = fs.metadata(&sub).unwrap().unwrap();
        assert_eq!((meta.kind, meta.len), (EntryKind::Folder, 0));
        assert_eq!(fs.metadata(&orphan).unwrap(), None);
        assert!(fs.exists(&a).unwrap() && fs.exists(&sub).unwrap());
        assert!(!fs.exists(&orphan).unwrap());

        let part = |offset, len| fs.read_range(&a, offset, len).unwrap().unwrap();
        assert_eq!(part(2, 3), b"234");
        assert_eq!(part(8, usize::MAX), b"89");
        assert_eq!(part(10, 1), b"");
        assert_eq!(part(99, 1), b"");
        assert_eq!(fs.read_range(&orphan, 0, 1).unwrap(), None);

        assert_eq!(fs.list(root).unwrap().unwrap(), ["a.toml"]);
        assert_eq!(fs.list_folders(root).unwrap().unwrap(), ["sub"]);
        assert_eq!(fs.list_folders(&root.join("none")).unwrap(), None);
        assert_eq!(fs.walk(root).unwrap().unwrap(), [a.clone(), deep.clone()]);
        assert_eq!(fs.walk(&root.join("none")).unwrap(), None);

        let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        let modified = |path: &Path| fs.metadata(path).unwrap().unwrap().modified;
        let times = Times {
            modified: Some(at(1_000_000)),
            accessed: Some(at(2_000_000)),
        };
        fs.set_times(&a, times).unwrap();
        fs.set_times(
            &a,
            Times {
                accessed: Some(at(3_000_000)),
                ..Times::default()
            },
        )
        .unwrap();
        assert_eq!(modified(&a), Some(at(1_000_000)));
        assert_eq!(
            fs.metadata(&a).unwrap().unwrap().accessed,
            Some(at(3_000_000))
        );
        assert_eq!(kind(fs.set_times(&orphan, times)), io::ErrorKind::NotFound);
        assert!(fs.set_times(&sub, times).is_err());

        let b = sub.join("b.toml");
        fs.copy_new(&a, &b, false).unwrap();
        assert_eq!(fs.read(&b).unwrap().unwrap(), b"0123456789");
        assert_eq!(
            kind(fs.copy_new(&a, &deep, false)),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            kind(fs.copy_new(&orphan, &a, false)),
            io::ErrorKind::NotFound
        );

        // A move keeps the time, never overwrites, and takes no folder.
        let moved = sub.join("moved.toml");
        assert_eq!(kind(fs.rename_new(&a, &deep)), io::ErrorKind::AlreadyExists);
        assert_eq!(fs.read(&deep).unwrap().unwrap(), b"c");
        assert_eq!(
            kind(fs.rename_new(&orphan, &moved)),
            io::ErrorKind::NotFound
        );
        assert_eq!(kind(fs.rename_new(&a, &orphan)), io::ErrorKind::NotFound);
        assert!(fs.rename_new(&sub, &root.join("other")).is_err());
        fs.rename_new(&a, &moved).unwrap();
        assert_eq!(fs.read(&a).unwrap(), None);
        assert_eq!(fs.read(&moved).unwrap().unwrap(), b"0123456789");
        assert_eq!(modified(&moved), Some(at(1_000_000)));

        let swap =
            |old: Option<&[u8]>, new: Option<&[u8]>| fs.replace(&b, old, new, false).unwrap();
        assert_eq!(swap(Some(b"stale"), Some(b"x")), Replaced::Changed);
        assert_eq!(swap(None, Some(b"x")), Replaced::Changed);
        assert_eq!(swap(Some(b"0123456789"), Some(b"new")), Replaced::Done);
        assert_eq!(swap(Some(b"stale"), None), Replaced::Changed);
        assert_eq!(swap(Some(b"new"), None), Replaced::Done);
        assert_eq!(swap(None, None), Replaced::Done);
        assert_eq!(fs.list(&sub).unwrap().unwrap(), ["moved.toml"]);
        fs.remove(&moved).unwrap();
        fs.remove(&moved).unwrap();
        assert!(fs.list(&sub).unwrap().unwrap().is_empty());
    }

    #[test]
    fn the_real_file_system_behaves() {
        let tmp = tempfile::tempdir().unwrap();
        behaves(&FS, tmp.path());
    }

    /// Acting for a user goes through its own code (see for_user.rs).
    #[cfg(unix)]
    #[test]
    fn acting_for_a_user_behaves() {
        use std::os::unix::fs::MetadataExt;

        let tmp = tempfile::tempdir().unwrap();
        // Canonical: macOS's temporary folder is behind a symlink.
        let root = tmp.path().canonicalize().unwrap();
        let me = fs::metadata(&root).unwrap();
        behaves(&FS.with_owner(Some((me.uid(), me.gid()))), &root);
    }

    #[test]
    fn a_read_only_file_is_not_moved_or_given_times() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.toml");
        fs::write(&path, b"a").unwrap();
        let original = fs::metadata(&path).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();
        let moved = FS.rename_new(&path, &tmp.path().join("b.toml"));
        assert_eq!(moved.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        let timed = FS.set_times(&path, Times::default());
        assert_eq!(timed.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(names(tmp.path()), ["a.toml"]);
        fs::set_permissions(&path, original).unwrap();
    }

    /// A folder that links to its own parent would never end.
    #[cfg(unix)]
    #[test]
    fn walk_does_not_go_through_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("loop");
        std::os::unix::fs::symlink(tmp.path(), &link).unwrap();
        assert_eq!(FS.walk(tmp.path()).unwrap().unwrap(), [link]);
    }

    const FS: RealFs = RealFs::new("test");

    /// The names in `dir` (files and folders), sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replace_swaps_in_the_new_content_and_leaves_nothing_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.toml");
        fs::write(&path, b"old").unwrap();

        let done = FS.replace(&path, Some(b"old"), Some(b"new"), false);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(names(tmp.path()), ["settings.toml"]);
    }

    #[test]
    fn write_makes_or_replaces_the_whole_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("out.stl");
        FS.write(&path, b"a long first one").unwrap();
        FS.write(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(names(tmp.path()), ["out.stl"]);

        assert!(FS.write(tmp.path(), b"x").is_err());
        let orphan = FS.write(&tmp.path().join("none/out.stl"), b"x");
        assert_eq!(orphan.unwrap_err().kind(), io::ErrorKind::NotFound);
        let owned = FS.with_owner(Some((1, 1))).write(&path, b"x");
        assert_eq!(owned.unwrap_err().kind(), io::ErrorKind::Unsupported);

        let original = fs::metadata(&path).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();
        let refused = FS.write(&path, b"third");
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        fs::set_permissions(&path, original).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(names(tmp.path()), ["out.stl"]);
    }

    #[cfg(unix)]
    #[test]
    fn write_keeps_a_link_and_the_mode_of_its_file() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let tmp = tempfile::tempdir().unwrap();
        let (real, link) = (tmp.path().join("real"), tmp.path().join("link"));
        fs::write(&real, b"old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        symlink("real", &link).unwrap();
        FS.write(&link, b"new").unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"new");
        let mode = fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);

        fs::remove_file(&real).unwrap();
        assert!(FS.write(&link, b"new").is_err());
        assert_eq!(names(tmp.path()), ["link"]);
    }

    /// Nothing may take the place of a device or a pipe.
    #[cfg(unix)]
    #[test]
    fn a_device_or_pipe_takes_the_bytes_itself() {
        use std::os::unix::fs::FileTypeExt;

        let null = Path::new("/dev/null");
        FS.write(null, b"x").unwrap();
        let replaced = FS.replace(null, Some(b""), Some(b"x"), false);
        assert_eq!(replaced.unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(fs::metadata(null).unwrap().file_type().is_char_device());

        let tmp = tempfile::tempdir().unwrap();
        let pipe = tmp.path().join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let reader = std::thread::spawn({
            let pipe = pipe.clone();
            move || fs::read(pipe).unwrap()
        });
        FS.write(&pipe, b"through").unwrap();
        assert_eq!(reader.join().unwrap(), b"through");
        assert!(fs::metadata(&pipe).unwrap().file_type().is_fifo());
    }

    #[test]
    fn a_new_file_never_overwrites_one_that_has_appeared() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("default.toml");

        let done = FS.replace(&path, None, Some(b"first"), false);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_eq!(fs::read(&path).unwrap(), b"first");

        // Somebody created it since we looked: it stays as it is.
        let again = FS.replace(&path, None, Some(b"second"), false);
        assert_eq!(again.unwrap(), Replaced::Changed);
        let e = FS.write_new(&path, b"third", false).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert_eq!(names(tmp.path()), ["default.toml"]);

        let other = tmp.path().join("kept.toml");
        FS.write_new(&other, b"copy", false).unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"copy");
        assert_eq!(names(tmp.path()), ["default.toml", "kept.toml"]);
    }

    #[test]
    fn a_changed_target_is_not_touched() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.toml");
        fs::write(&path, b"edited by hand").unwrap();

        let swap = FS.replace(&path, Some(b"old"), Some(b"new"), false);
        assert_eq!(swap.unwrap(), Replaced::Changed);
        let delete = FS.replace(&path, Some(b"old"), None, false);
        assert_eq!(delete.unwrap(), Replaced::Changed);
        assert_eq!(fs::read(&path).unwrap(), b"edited by hand");

        // A file that was expected but is gone isn't created either.
        let missing = tmp.path().join("gone.toml");
        let swap = FS.replace(&missing, Some(b"old"), Some(b"new"), false);
        assert_eq!(swap.unwrap(), Replaced::Changed);
        assert_eq!(names(tmp.path()), ["settings.toml"]);
    }

    #[test]
    fn delete_removes_only_the_file_that_was_expected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("profiles.toml");
        fs::write(&path, b"old").unwrap();

        let done = FS.replace(&path, Some(b"old"), None, false);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_eq!(names(tmp.path()), [] as [std::string::String; 0]);
        // Already gone, as expected: nothing to do.
        let done = FS.replace(&path, None, None, false);
        assert_eq!(done.unwrap(), Replaced::Done);

        // A file where none was expected is somebody else's.
        fs::write(&path, b"new").unwrap();
        let kept = FS.replace(&path, None, None, false);
        assert_eq!(kept.unwrap(), Replaced::Changed);
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }

    #[test]
    fn a_read_only_file_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.toml");
        fs::write(&path, b"old").unwrap();
        let original = fs::metadata(&path).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();

        let swap = FS.replace(&path, Some(b"old"), Some(b"new"), false);
        assert_eq!(swap.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        let delete = FS.replace(&path, Some(b"old"), None, false);
        assert_eq!(delete.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(names(tmp.path()), ["settings.toml"]);

        // So the temporary folder can be cleaned up.
        fs::set_permissions(&path, original).unwrap();
    }

    /// Another program holding the file locked: the error comes back as it is (sharing
    /// violation) for the caller to retry, and nothing changes.
    #[cfg(windows)]
    #[test]
    fn a_locked_file_returns_the_error_as_it_is() {
        use std::os::windows::fs::OpenOptionsExt;

        const ERROR_SHARING_VIOLATION: i32 = 32;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.toml");
        fs::write(&path, b"old").unwrap();

        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let swap = FS.replace(&path, Some(b"old"), Some(b"new"), false);
        assert_eq!(
            swap.unwrap_err().raw_os_error(),
            Some(ERROR_SHARING_VIOLATION)
        );
        assert_eq!(names(tmp.path()), ["settings.toml"]);
        drop(lock);
        assert_eq!(fs::read(&path).unwrap(), b"old");
    }

    /// Checks the permissions read back from the disk: protected, and exactly the two entries.
    #[cfg(windows)]
    fn assert_private(path: &Path, dir: bool) {
        use crate::platform::{dacl_of, private_dacl};

        let aces = |sddl: &str| sddl[sddl.find('(').unwrap()..].to_owned();
        let got = dacl_of(path).unwrap();
        let flags = &got[..got.find('(').unwrap()];
        assert!(flags.starts_with("D:") && flags.contains('P'), "{got}");
        assert_eq!(aces(&got), aces(&private_dacl(dir).unwrap()), "{got}");
    }

    /// Longer than 260 characters, where Windows needs the `\\?\` prefix.
    #[cfg(windows)]
    #[test]
    fn private_files_and_folders_can_have_long_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let deep = tmp.path().join("a".repeat(120)).join("b".repeat(120));
        fs::create_dir_all(&deep).unwrap();
        let folder = deep.join("backups");
        FS.create_dir(&folder, true).unwrap();
        assert_private(&folder, true);

        // Written beside its place, then moved there without replacing.
        let path = folder.join("private.toml");
        let done = FS.replace(&path, None, Some(b"a"), true);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_private(&path, false);
        let taken = FS.replace(&path, None, Some(b"b"), true);
        assert_eq!(taken.unwrap(), Replaced::Changed);
        assert_eq!(fs::read(&path).unwrap(), b"a");
        assert_eq!(names(&folder), ["private.toml"]);
    }

    #[cfg(windows)]
    #[test]
    fn private_files_and_folders_admit_only_the_user_and_system() {
        use crate::platform::{dacl_of, private_dacl};

        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("backups");
        FS.create_dir(&folder, true).unwrap();
        assert_private(&folder, true);

        let created = folder.join("private.toml");
        FS.write_new(&created, b"x", true).unwrap();
        assert_private(&created, false);

        // A file that already exists without them: the new version has them, and keeps them.
        let plain = tmp.path().join("plain.toml");
        fs::write(&plain, b"a").unwrap();
        let before = dacl_of(&plain).unwrap();
        assert_ne!(before, private_dacl(false).unwrap());
        let done = FS.replace(&plain, Some(b"a"), Some(b"b"), true);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_private(&plain, false);
        let done = FS.replace(&plain, Some(b"b"), Some(b"c"), true);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_private(&plain, false);
        assert_eq!(fs::read(&plain).unwrap(), b"c");
        assert_eq!(names(tmp.path()), ["backups", "plain.toml"]);
    }

    #[test]
    fn reading_listing_and_creating_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert_eq!(FS.read(&root.join("nope.toml")).unwrap(), None);
        assert_eq!(FS.read(&root.join("nope").join("a.toml")).unwrap(), None);
        assert_eq!(FS.list(&root.join("nope")).unwrap(), None);

        let profiles = root.join("a").join("profiles");
        FS.create_dir(&profiles, false).unwrap();
        FS.create_dir(&profiles, false).unwrap();
        assert_eq!(FS.list(&profiles).unwrap(), Some(Vec::new()));
        fs::write(profiles.join("b.toml"), b"b").unwrap();
        fs::write(profiles.join("a.toml"), b"a").unwrap();
        fs::create_dir(profiles.join("sub")).unwrap();
        assert_eq!(
            FS.list(&profiles).unwrap(),
            Some(vec!["a.toml".to_owned(), "b.toml".to_owned()])
        );
        assert_eq!(
            FS.read(&profiles.join("a.toml")).unwrap(),
            Some(b"a".to_vec())
        );

        // `remove` is for leftovers: gone already is fine.
        let leftover = profiles.join(".a.toml.12-3.test-tmp");
        fs::write(&leftover, b"half").unwrap();
        assert!(is_temp_name(".a.toml.12-3.test-tmp", "test"));
        FS.remove(&leftover).unwrap();
        FS.remove(&leftover).unwrap();
        assert!(!leftover.exists());

        assert!(!is_temp_name("a.toml", "test"));
        assert!(!is_temp_name(".gitignore", "test"));
        assert!(!is_temp_name(".a.toml.test-tmp", "test"));
        assert!(!is_temp_name(".a.toml.12-x.test-tmp", "test"));
        assert!(!is_temp_name("..12-3.test-tmp", "test"));
    }

    #[test]
    fn is_temp_name_ignores_other_apps() {
        assert!(!is_temp_name(".a.toml.12-3.pcpanel-tmp", "lghub"));
        assert!(is_temp_name(".a.toml.12-3.lghub-tmp", "lghub"));
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    #[test]
    fn private_files_and_folders_are_0600_and_0700() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("backups");
        FS.create_dir(&folder, true).unwrap();
        assert_eq!(mode_of(&folder), 0o700);

        let created = folder.join("private.toml");
        FS.write_new(&created, b"x", true).unwrap();
        assert_eq!(mode_of(&created), 0o600);
        assert_eq!(names(&folder), ["private.toml"]);
    }

    #[cfg(unix)]
    #[test]
    fn replace_keeps_the_mode_of_a_hand_made_file() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.toml");
        fs::write(&path, b"a").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

        let done = FS.replace(&path, Some(b"a"), Some(b"b"), false);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_eq!(fs::read(&path).unwrap(), b"b");
        assert_eq!(mode_of(&path), 0o640);

        // Whether or not the replace asks for private files, the user's mode stays.
        let hand = tmp.path().join("hand.toml");
        fs::write(&hand, b"a").unwrap();
        fs::set_permissions(&hand, fs::Permissions::from_mode(0o640)).unwrap();
        FS.replace(&hand, Some(b"a"), Some(b"b"), true).unwrap();
        assert_eq!(fs::read(&hand).unwrap(), b"b");
        assert_eq!(mode_of(&hand), 0o640);

        // A new private file is private, and keeps that through a replace.
        let private = tmp.path().join("private.toml");
        FS.replace(&private, None, Some(b"a"), true).unwrap();
        assert_eq!(mode_of(&private), 0o600);
        FS.replace(&private, Some(b"a"), Some(b"b"), false).unwrap();
        assert_eq!(mode_of(&private), 0o600);
    }

    /// Missing parents are made top-down, whoever owns them. As root they go to the owner (the
    /// beals-daemon live test checks that); here the owner calls must do nothing.
    #[test]
    fn create_dir_makes_every_missing_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let deep = tmp.path().join("a").join("b").join("c");
        FS.with_owner(Some((0, 0)))
            .create_dir(&deep, false)
            .unwrap();
        assert!(deep.is_dir());
        // Again, and with a longer path through the existing part.
        FS.create_dir(&deep, false).unwrap();
        let deeper = deep.join("d").join("e");
        FS.create_dir(&deeper, true).unwrap();
        assert!(deeper.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn owner_calls_are_noops_when_not_root() {
        use std::os::unix::fs::MetadataExt;

        let me = fs::metadata(".").unwrap().uid();
        let fs_owned = FS.with_owner(Some((0, 0)));
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.toml");
        fs_owned.write_new(&path, b"a", false).unwrap();
        assert_eq!(
            fs_owned
                .replace(&path, Some(b"a"), Some(b"b"), false)
                .unwrap(),
            Replaced::Done
        );
        fs_owned.create_dir(&tmp.path().join("sub"), false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"b");
        assert_eq!(fs::metadata(&path).unwrap().uid(), me);
        assert_eq!(fs::metadata(tmp.path().join("sub")).unwrap().uid(), me);
    }

    #[cfg(unix)]
    #[test]
    fn replace_through_a_symlink_writes_the_target() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("real.toml");
        let link = tmp.path().join("link.toml");
        fs::write(&target, b"old").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let done = FS.replace(&link, Some(b"old"), Some(b"new"), false);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(names(tmp.path()), ["link.toml", "real.toml"]);
    }

    #[cfg(unix)]
    fn refused<T: std::fmt::Debug>(result: io::Result<T>) {
        let e = result.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        assert!(e.to_string().contains("symlink"), "{e}");
    }

    /// Acting for a user (who is really us, so no root is needed): none of their symlinks is
    /// followed, on the way, as the folder or the file, or where the temporary file goes, and
    /// nothing behind one changes. One the trusted uid owns, in its own folder, is followed on the
    /// way.
    #[cfg(unix)]
    #[test]
    fn acting_for_a_user_never_follows_their_symlinks() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

        if platform::is_root() {
            return; // root's own symlinks are always followed
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        // Whatever the umask: a trusted link isn't followed in a group-writable folder.
        fs::set_permissions(root, fs::Permissions::from_mode(0o755)).unwrap();
        let me = fs::metadata(root).unwrap();
        let for_me = FS.with_owner(Some((me.uid(), me.gid())));
        let real = root.join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("settings.toml"), b"old").unwrap();
        let link = root.join("link");
        symlink(&real, &link).unwrap();

        // A folder on the way, and the folder itself.
        let via = link.join("settings.toml");
        refused(for_me.read(&via));
        refused(for_me.list(&link));
        refused(for_me.create_dir(&link.join("sub"), false));
        refused(for_me.create_dir(&link, false));
        refused(for_me.replace(&via, Some(b"old"), Some(b"new"), false));
        refused(for_me.replace(&via, Some(b"old"), None, false));
        refused(for_me.write_new(&link.join("new.toml"), b"x", false));
        refused(for_me.remove(&via));
        refused(for_me.metadata(&via));
        refused(for_me.read_range(&via, 0, 1));
        refused(for_me.list_folders(&link));
        refused(for_me.set_times(&via, Times::default()));
        refused(for_me.rename_new(&via, &root.join("taken.toml")));
        fs::write(root.join("mine.toml"), b"m").unwrap();
        refused(for_me.rename_new(&root.join("mine.toml"), &link.join("mine.toml")));

        // The file itself.
        let file_link = root.join("settings.toml");
        symlink(real.join("settings.toml"), &file_link).unwrap();
        refused(for_me.read(&file_link));
        refused(for_me.replace(&file_link, Some(b"old"), Some(b"new"), false));
        refused(for_me.replace(&file_link, Some(b"old"), None, false));
        refused(for_me.metadata(&file_link));
        refused(for_me.read_range(&file_link, 0, 1));
        refused(for_me.set_times(&file_link, Times::default()));
        refused(for_me.rename_new(&file_link, &root.join("taken.toml")));

        // Where the temporary file goes (the next names this process would use).
        let plain = root.join("plain.toml");
        fs::write(&plain, b"old").unwrap();
        let next = NEXT.load(Ordering::Relaxed);
        let temps: Vec<PathBuf> = (next..next + 64)
            .map(|n| root.join(format!(".plain.toml.{}-{n}.test-tmp", std::process::id())))
            .collect();
        for temp in &temps {
            symlink(real.join("settings.toml"), temp).unwrap();
        }
        refused(for_me.replace(&plain, Some(b"old"), Some(b"new"), false));
        assert_eq!(fs::read(&plain).unwrap(), b"old");
        for temp in &temps {
            fs::remove_file(temp).unwrap();
        }

        // Nothing behind the links changed.
        assert_eq!(names(&real), ["settings.toml"]);
        assert_eq!(fs::read(real.join("settings.toml")).unwrap(), b"old");

        // A link the trusted uid owns is followed on the way, never as the file.
        let trusted = for_me.trusting(me.uid());
        assert_eq!(trusted.read(&via).unwrap(), Some(b"old".to_vec()));
        let done = trusted.replace(&via, Some(b"old"), Some(b"new"), false);
        assert_eq!(done.unwrap(), Replaced::Done);
        trusted.create_dir(&link.join("sub"), false).unwrap();
        assert_eq!(names(&real), ["settings.toml", "sub"]);
        refused(trusted.read(&file_link));

        // Without links it all works as before.
        let own = root.join("own").join("deep");
        for_me.create_dir(&own, true).unwrap();
        assert_eq!(mode_of(&own), 0o700);
        let file = own.join("a.toml");
        for_me.write_new(&file, b"1", true).unwrap();
        assert_eq!(mode_of(&file), 0o600);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        assert_eq!(for_me.read(&file).unwrap(), Some(b"1".to_vec()));
        let done = for_me.replace(&file, Some(b"1"), Some(b"2"), false);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_eq!(mode_of(&file), 0o640);
        let stale = for_me.replace(&file, Some(b"1"), Some(b"3"), false);
        assert_eq!(stale.unwrap(), Replaced::Changed);
        let again = for_me.replace(&file, None, Some(b"4"), false);
        assert_eq!(again.unwrap(), Replaced::Changed);
        assert_eq!(for_me.list(&own).unwrap(), Some(vec!["a.toml".to_owned()]));
        assert_eq!(for_me.list(&own.join("none")).unwrap(), None);
        assert_eq!(for_me.read(&own.join("none").join("a")).unwrap(), None);
        let deleted = for_me.replace(&file, Some(b"2"), None, false);
        assert_eq!(deleted.unwrap(), Replaced::Done);
        for_me.remove(&file).unwrap();
        assert!(names(&own).is_empty());
        assert_eq!(fs::read(&via).unwrap(), b"new");
    }

    /// Acting for a user: a FIFO as the file is refused at once instead of blocking root, and so is
    /// someone else's file with a second name, or one that not everybody may read (all the cases are
    /// tested in beals-platform's `acting_for_user`).
    #[cfg(unix)]
    #[test]
    fn acting_for_a_user_refuses_fifos_and_others_hard_links() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        use std::sync::mpsc;

        fn within<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(f());
            });
            rx.recv_timeout(Duration::from_secs(5))
                .expect("blocked, on a FIFO?")
        }

        let tmp = tempfile::tempdir().unwrap();
        let me = fs::metadata(tmp.path()).unwrap();
        let for_me = FS.with_owner(Some((me.uid(), me.gid())));
        let fifo = tmp.path().join("settings.toml");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.unwrap().success());
        let path = fifo.clone();
        assert!(within(move || for_me.read(&path)).is_err());
        let path = fifo.clone();
        assert!(within(move || for_me.replace(&path, Some(b"a"), Some(b"b"), false)).is_err());
        let path = fifo.clone();
        assert!(within(move || for_me.replace(&path, Some(b"a"), None, false)).is_err());
        assert_eq!(names(tmp.path()), ["settings.toml"]);
        fs::remove_file(&fifo).unwrap();

        let file = tmp.path().join("a.toml");
        fs::write(&file, b"a").unwrap();
        fs::hard_link(&file, tmp.path().join("b.toml")).unwrap();
        assert_eq!(for_me.read(&file).unwrap(), Some(b"a".to_vec()));
        if me.uid() != 0 {
            let other = FS.with_owner(Some((me.uid() + 1, me.gid())));
            let e = other.read(&file).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
            // Not theirs, so root must not change it for them, readable or not.
            fs::remove_file(tmp.path().join("b.toml")).unwrap();
            let mode = |bits| fs::set_permissions(&file, fs::Permissions::from_mode(bits)).unwrap();
            mode(0o644);
            assert_eq!(other.read(&file).unwrap(), Some(b"a".to_vec()));
            let e = other.set_times(&file, Times::default()).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
            mode(0o600);
            let e = other.read(&file).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        }
    }

    /// The names the apps' own tests expect: `.<file>.<pid>-<n>.<app>-tmp`, next to the target.
    #[test]
    fn temp_files_are_named_as_the_apps_name_them() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("settings.toml");
        for app in ["lghub", "pcpanel"] {
            let file = TempFile::write(&target, b"x", false, app).unwrap();
            let name = file
                .path()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            let rest = name
                .strip_prefix(".settings.toml.")
                .and_then(|rest| rest.strip_suffix(&format!(".{app}-tmp")))
                .unwrap_or_else(|| panic!("{name}"));
            let (pid, n) = rest.split_once('-').unwrap();
            assert_eq!(pid, std::process::id().to_string());
            assert!(n.bytes().all(|b| b.is_ascii_digit()), "{name}");
            assert_eq!(file.path().parent(), target.parent());
            assert!(is_temp_name(&name, app));
        }
    }
}
