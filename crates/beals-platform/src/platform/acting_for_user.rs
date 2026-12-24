//! Folders and files opened for root acting for another user (Unix), without following a symlink
//! that user, or any other user but root, could have planted, and the rules for whose files root may
//! read, look at, write and give away then. Internal: for beals-files and beals-instance only.
//!
//! A walk starts at `/` and opens one component at a time relative to the folder before it, never
//! by path again: a component swapped after it was checked can't redirect what comes after. A
//! symlink on the way is followed only if it and the folder holding it belong to root (or to the
//! `trust` uid, which tests set to their own) and nobody else can replace it there (the folder
//! isn't group- or world-writable, or is sticky), so it can't change between reading its owner and
//! its target. Any other symlink is refused: `/home -> /usr/home` is followed, a link anywhere in
//! the user's own folders never is. The cost: a user whose config or data folder is a symlink they
//! made (a dotfile manager, say) is refused while a root daemon acts for them.
//!
//! The files in a folder reached that way are opened relative to it, never through a symlink,
//! whoever owns it, and only regular ones. The user can link or move a file of root's into their
//! folder, so what else is asked depends on what the file is opened for: see [`CheckedDir`].

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};

use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::fs::{
    AtFlags, CWD, FileType, Gid, Mode, OFlags, Uid, fchown, fstat, mkdirat, openat, readlinkat,
    statat, unlinkat,
};
use rustix::io::Errno;

/// Symlinks one walk follows at most, as Linux's own limit.
const MAX_LINKS: u32 = 40;
const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// The user root acts for.
#[derive(Debug, Clone, Copy)]
pub struct User {
    pub uid: u32,
    pub gid: u32,
    /// The uid besides root whose symlinks may be followed (0 outside tests).
    pub trust: u32,
}

impl User {
    /// Opens the folder `path`, which must be absolute, following only the symlinks the module docs
    /// allow.
    ///
    /// # Errors
    ///
    /// The I/O error; `PermissionDenied` for a symlink that isn't followed.
    pub fn open_dir(self, path: &Path) -> io::Result<CheckedDir> {
        self.checked(path, None)
    }

    /// [`User::open_dir`], making the missing folders: the last one with `last_mode`, the others with
    /// `0o777` (both less the umask). With `give`, each new one is given to the user, through the
    /// handle just opened; else it stays the process's.
    ///
    /// # Errors
    ///
    /// As [`User::open_dir`], or if a folder can't be made or given away.
    pub fn make_dir(self, path: &Path, last_mode: Mode, give: bool) -> io::Result<CheckedDir> {
        let owner = give.then_some((self.uid, self.gid));
        self.checked(path, Some(&Create { owner, last_mode }))
    }

    /// The folder holding `path`, as [`User::open_dir`] opens it, and the file's name in it.
    ///
    /// # Errors
    ///
    /// As [`User::open_dir`], or if `path` has no file name.
    pub fn open_parent(self, path: &Path) -> io::Result<(CheckedDir, &OsStr)> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} has no file name", path.display()),
            ));
        };
        Ok((self.open_dir(parent)?, name))
    }

    /// Gives the folder `path` to the user, reached as by [`User::open_dir`] and changed through a
    /// handle. Never a file: by path, one root made can't be told from one of root's that the user
    /// linked or moved there.
    ///
    /// # Errors
    ///
    /// As [`User::open_dir`], or if `path` is a symlink or no folder, or can't be given away.
    pub fn hand_over(self, path: &Path) -> io::Result<()> {
        let (dir, name) = self.open_parent(path)?;
        let flags = OFlags::RDONLY | OFlags::DIRECTORY;
        give(&dir.open(name, flags, Mode::empty())?, (self.uid, self.gid))
    }

    fn checked(self, path: &Path, create: Option<&Create>) -> io::Result<CheckedDir> {
        Ok(CheckedDir {
            fd: open_dir(path, self.trust, create)?,
            path: path.to_owned(),
            user: self,
        })
    }
}

/// A folder reached without following a symlink the user could have planted, held open. What is
/// done in it relative to the handle ([`AsFd`]) can't be redirected.
///
/// Which files it opens, all of them regular ones:
///
/// | | the user's own | someone else's |
/// |---|---|---|
/// | [`open_to_read`](CheckedDir::open_to_read) | any | one name, and everybody may read it |
/// | [`look_at_lock`](CheckedDir::look_at_lock) | any | one name |
/// | [`open_to_write`](CheckedDir::open_to_write) | one name | never |
///
/// The count of names alone can be raced: the user removes a name between the open and the look at
/// it. So it never decides alone where a file's content is told or changed.
#[derive(Debug)]
pub struct CheckedDir {
    fd: OwnedFd,
    path: PathBuf, // for errors
    user: User,
}

impl AsFd for CheckedDir {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl CheckedDir {
    /// Opens `name` to read what will be told to the user. A file of someone else's must be one that
    /// everybody may read, or a private one of root's, linked or moved here, could leak.
    ///
    /// # Errors
    ///
    /// The I/O error, a missing file included; `PermissionDenied` for a symlink or a file the rule
    /// refuses.
    pub fn open_to_read(&self, name: &OsStr) -> io::Result<File> {
        self.open_existing(
            name,
            OFlags::RDONLY,
            |f| f.theirs || (f.one_name && f.public),
            "not a regular file, or another's that not everybody may read or with a second name \
             (a hard link?), refused while acting for another user",
        )
    }

    /// Opens the lock file `name` only to see whether it is locked, and by whom: a private one of
    /// root's must still show its holder. Never tell what is in it: that is
    /// [`CheckedDir::open_to_read`].
    ///
    /// # Errors
    ///
    /// As [`CheckedDir::open_to_read`].
    pub fn look_at_lock(&self, name: &OsStr) -> io::Result<File> {
        self.open_existing(
            name,
            OFlags::RDONLY,
            |f| f.theirs || f.one_name,
            NOT_THEIR_LOCK,
        )
    }

    /// Opens `name`, a lock file, to read and write.
    ///
    /// # Errors
    ///
    /// As [`CheckedDir::open_to_read`].
    pub fn open_to_write(&self, name: &OsStr) -> io::Result<File> {
        self.open_existing(
            name,
            OFlags::RDWR,
            |f| f.theirs && f.one_name,
            NOT_THEIR_LOCK,
        )
    }

    /// Opens `name` for its metadata only, whoever owns it: never read it. Look first that it is a
    /// file or a folder, as opening alone can act on a device.
    ///
    /// # Errors
    ///
    /// The I/O error, a missing file included; `PermissionDenied` for a symlink.
    pub fn open_for_metadata(&self, name: &OsStr) -> io::Result<File> {
        // NONBLOCK: it may have become a FIFO since.
        self.open(name, OFlags::RDONLY | OFlags::NONBLOCK, Mode::empty())
    }

    /// Creates `name`, which must not exist, to read and write. It stays the process's.
    ///
    /// # Errors
    ///
    /// The I/O error: `AlreadyExists` if there is one, `PermissionDenied` if it is a symlink.
    pub fn create(&self, name: &OsStr, mode: Mode) -> io::Result<File> {
        self.open(name, OFlags::RDWR | OFlags::CREATE | OFlags::EXCL, mode)
    }

    /// [`CheckedDir::create`], given to the user at once, so an interrupted start can hardly leave a
    /// file of root's. Removed again if that fails.
    ///
    /// # Errors
    ///
    /// As [`CheckedDir::create`], or if it can't be given away.
    pub fn create_for_user(&self, name: &OsStr, mode: Mode) -> io::Result<File> {
        let file = self.create(name, mode)?;
        if let Err(e) = give(&file, (self.user.uid, self.user.gid)) {
            let _ = unlinkat(&self.fd, name, AtFlags::empty());
            return Err(e);
        }
        Ok(file)
    }

    /// Opens `name` if it is a regular file (a FIFO or device would block or mislead root) that
    /// `fine` accepts.
    fn open_existing(
        &self,
        name: &OsStr,
        access: OFlags,
        fine: fn(&Facts) -> bool,
        refusal: &str,
    ) -> io::Result<File> {
        // NONBLOCK: opening a FIFO must not wait for its other end (regular files ignore it).
        let file = self.open(name, access | OFlags::NONBLOCK, Mode::empty())?;
        let st = fstat(&file)?;
        let facts = Facts {
            theirs: st.st_uid == self.user.uid,
            one_name: st.st_nlink == 1,
            public: st.st_mode & 0o004 != 0,
        };
        if FileType::from_raw_mode(st.st_mode) == FileType::RegularFile && fine(&facts) {
            return Ok(file);
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{}: {refusal}", self.path.join(name).display()),
        ))
    }

    /// Opens `name` with `flags`, never through a symlink: one there is refused, whoever owns it.
    fn open(&self, name: &OsStr, flags: OFlags, mode: Mode) -> io::Result<File> {
        let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        match openat(&self.fd, name, flags, mode) {
            Ok(fd) => Ok(File::from(fd)),
            Err(e) => {
                let link = statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW)
                    .is_ok_and(|s| FileType::from_raw_mode(s.st_mode) == FileType::Symlink);
                Err(if link {
                    refused(&self.path.join(name), name)
                } else {
                    e.into()
                })
            }
        }
    }
}

/// What the rules ask of a file, read from its open handle.
struct Facts {
    theirs: bool,
    one_name: bool,
    /// Everybody may read it.
    public: bool,
}

const NOT_THEIR_LOCK: &str = "not a regular file of that user's with one name, refused while acting \
                              for another user (if no daemon is running, delete it)";

/// Gives the open `file` to `(uid, gid)`.
///
/// # Errors
///
/// The I/O error.
pub fn give(file: &File, (uid, gid): (u32, u32)) -> io::Result<()> {
    fchown(file, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid))).map_err(io::Error::from)
}

/// What [`open_dir`] does with missing folders: it makes them.
struct Create {
    /// `(uid, gid)` each new folder is handed to, through the handle just opened; `None` leaves
    /// it to the process's user.
    owner: Option<(u32, u32)>,
    /// The mode of the last folder; the others get `0o777` (both less the umask).
    last_mode: Mode,
}

/// The walk behind [`User::open_dir`] and [`User::make_dir`].
fn open_dir(path: &Path, trust: u32, create: Option<&Create>) -> io::Result<OwnedFd> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not an absolute path", path.display()),
        ));
    }
    let mut todo = Vec::new(); // the components still to open, the next one last
    push(&mut todo, path);
    let mut dir = openat(CWD, "/", DIR, Mode::empty())?;
    let mut links = 0;
    // Whether this component was just made by us (Some(true)) or by someone else (Some(false)).
    let mut made = None;
    while let Some(name) = todo.pop() {
        if name == "/" {
            dir = openat(CWD, "/", DIR, Mode::empty())?;
            continue;
        }
        match openat(&dir, name.as_os_str(), DIR, Mode::empty()) {
            Ok(next) => {
                if made == Some(true)
                    && let Some((uid, gid)) = create.and_then(|c| c.owner)
                {
                    fchown(&next, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid)))?;
                }
                made = None;
                dir = next;
            }
            Err(Errno::NOENT) if made.is_none() && create.is_some() => {
                let mode = match create {
                    Some(c) if todo.is_empty() => c.last_mode,
                    _ => Mode::from_raw_mode(0o777),
                };
                made = Some(match mkdirat(&dir, name.as_os_str(), mode) {
                    Ok(()) => true,
                    Err(Errno::EXIST) => false,
                    Err(e) => return Err(e.into()),
                });
                todo.push(name); // open it, as if it had been there
            }
            Err(e) => {
                let Some(target) = trusted_link(&dir, &name, trust, path)? else {
                    return Err(e.into());
                };
                links += 1;
                if links > MAX_LINKS {
                    return Err(Errno::LOOP.into());
                }
                push(&mut todo, Path::new(&target));
                made = None;
            }
        }
    }
    Ok(dir)
}

/// The error for a symlink `name`, on the way to `path` or at its end, that is not followed.
fn refused(path: &Path, name: &OsStr) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{}: not following the symlink {}: acting for another user, only root's own symlinks \
             in root's own folders are followed",
            path.display(),
            Path::new(name).display()
        ),
    )
}

/// The target of the symlink `name` in `dir` if it may be followed (see the module docs), `None`
/// if `name` isn't a symlink; any other symlink is refused.
fn trusted_link(
    dir: &OwnedFd,
    name: &OsStr,
    trust: u32,
    path: &Path,
) -> io::Result<Option<OsString>> {
    let link = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(link.st_mode) != FileType::Symlink {
        return Ok(None);
    }
    let holder = fstat(dir)?;
    let trusted = |uid: u32| uid == 0 || uid == trust;
    // In a sticky folder only the link's owner, the folder's and root may replace it.
    let locked = holder.st_mode & 0o022 == 0 || holder.st_mode & 0o1000 != 0;
    if !(trusted(link.st_uid) && trusted(holder.st_uid) && locked) {
        return Err(refused(path, name));
    }
    let target = readlinkat(dir, name, Vec::new())?;
    Ok(Some(OsString::from_vec(target.into_bytes())))
}

/// Puts `path`'s components on `todo` so that the first comes off next.
fn push(todo: &mut Vec<OsString>, path: &Path) {
    for c in path.components().rev() {
        match c {
            Component::RootDir => todo.push("/".into()),
            Component::ParentDir => todo.push("..".into()),
            Component::Normal(name) => todo.push(name.to_owned()),
            Component::CurDir | Component::Prefix(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A trusted link is followed only where nobody else can swap it: not in a folder others may
    /// write, unless it's sticky.
    #[test]
    fn a_trusted_link_in_a_folder_others_can_write_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let me = rustix::process::geteuid().as_raw();
        let holder = tmp.path().join("holder");
        std::fs::create_dir(&holder).unwrap();
        std::fs::create_dir(tmp.path().join("real")).unwrap();
        symlink(tmp.path().join("real"), holder.join("link")).unwrap();
        let mode = |bits| std::fs::set_permissions(&holder, std::fs::Permissions::from_mode(bits));

        mode(0o777).unwrap();
        let e = open_dir(&holder.join("link"), me, None).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        assert!(e.to_string().contains("symlink"), "{e}");
        mode(0o1777).unwrap();
        assert!(open_dir(&holder.join("link"), me, None).is_ok());
        mode(0o755).unwrap();
        assert!(open_dir(&holder.join("link"), me, None).is_ok());
    }

    /// What root may do with a file, by whose it is, how many names it has and who may read it. A
    /// file of ours, while the user is someone else, stands in for one of root's.
    #[test]
    fn owner_names_and_mode_decide_what_a_file_is_opened_for() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let me = rustix::process::geteuid().as_raw();
        // Theirs, names, mode: may be read, looked at as a lock, written.
        let cases = [
            (true, 1, 0o644, [true, true, true]),
            (true, 1, 0o600, [true, true, true]),
            (true, 2, 0o644, [true, true, false]),
            (true, 2, 0o600, [true, true, false]),
            (false, 1, 0o644, [true, true, false]),
            (false, 1, 0o640, [false, true, false]),
            (false, 1, 0o600, [false, true, false]),
            (false, 2, 0o644, [false, false, false]),
            (false, 2, 0o600, [false, false, false]),
        ];
        for (n, (theirs, names, mode, expected)) in cases.into_iter().enumerate() {
            let name = format!("file{n}");
            let path = root.join(&name);
            std::fs::write(&path, "x").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            if names == 2 {
                std::fs::hard_link(&path, root.join(format!("second{n}"))).unwrap();
            }
            let dir = folder(&root, if theirs { me } else { me + 1 });
            let name = OsStr::new(&name);
            let opened = [
                dir.open_to_read(name),
                dir.look_at_lock(name),
                dir.open_to_write(name),
            ]
            .map(|file| match file {
                Ok(_) => true,
                Err(e) => {
                    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
                    false
                }
            });
            assert_eq!(opened, expected, "theirs {theirs}, {names} names, {mode:o}");
        }
    }

    /// Even the user's own folder or symlink isn't opened as a file.
    #[test]
    fn only_a_regular_file_is_opened() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("file"), "x").unwrap();
        symlink("file", root.join("link")).unwrap();
        let dir = folder(&root, rustix::process::geteuid().as_raw());
        for name in ["sub", "link"].map(OsStr::new) {
            assert!(dir.open_to_read(name).is_err(), "{}", name.display());
            assert!(dir.look_at_lock(name).is_err(), "{}", name.display());
            assert!(dir.open_to_write(name).is_err(), "{}", name.display());
        }
        assert!(dir.open_for_metadata(OsStr::new("link")).is_err());
        assert!(
            dir.create(OsStr::new("link"), Mode::from_raw_mode(0o600))
                .is_err()
        );
    }

    fn folder(path: &Path, uid: u32) -> CheckedDir {
        let gid = rustix::process::getegid().as_raw();
        User { uid, gid, trust: 0 }.open_dir(path).unwrap()
    }

    /// The walk follows `MAX_LINKS` symlinks and fails with ELOOP on the next one.
    #[test]
    fn a_walk_follows_40_links_and_no_more() {
        let tmp = tempfile::tempdir().unwrap();
        // Canonical, so that no link of the temp folder's own path counts (macOS has some).
        let root = tmp.path().canonicalize().unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir(root.join("real")).unwrap();
        symlink("real", root.join("link1")).unwrap();
        for n in 2..=MAX_LINKS + 1 {
            symlink(format!("link{}", n - 1), root.join(format!("link{n}"))).unwrap();
        }
        let me = rustix::process::geteuid().as_raw();
        assert!(open_dir(&root.join(format!("link{MAX_LINKS}")), me, None).is_ok());
        let e = open_dir(&root.join(format!("link{}", MAX_LINKS + 1)), me, None).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(Errno::LOOP.raw_os_error()), "{e}");
    }
}
