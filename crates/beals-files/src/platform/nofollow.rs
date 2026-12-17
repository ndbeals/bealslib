//! Folders and files opened for root acting for another user (Unix), without following a symlink
//! that user, or any other user but root, could have planted.
//!
//! The same file is in beals-instance and beals-files (a beals-instance test keeps the two equal),
//! so neither crate needs the other.
//!
//! A walk starts at `/` and opens one component at a time relative to the folder before it, never
//! by path again: a component swapped after it was checked can't redirect what comes after. A
//! symlink on the way is followed only if it and the folder holding it belong to root (or to the
//! `trust` uid, which tests set to their own) and nobody else can replace it there (the folder
//! isn't group- or world-writable, or is sticky), so it can't change between reading its owner and
//! its target. Any other symlink is refused: `/home -> /usr/home` is followed, a link anywhere in
//! the user's own folders never is. The cost: a user whose config or data folder is a symlink they
//! made (a dotfile manager, say) is refused while a root daemon acts for them.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path};

use rustix::fd::OwnedFd;
use rustix::fs::{
    AtFlags, CWD, FileType, Gid, Mode, OFlags, Uid, fchown, fstat, mkdirat, openat, readlinkat,
    statat,
};
use rustix::io::Errno;

/// Symlinks one walk follows at most, as Linux's own limit.
const MAX_LINKS: u32 = 40;
const DIR: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// What [`open_dir`] does with missing folders: it makes them.
pub(crate) struct Create {
    /// `(uid, gid)` each new folder is handed to, through the handle just opened; `None` leaves
    /// it to the process's user.
    pub(crate) owner: Option<(u32, u32)>,
    /// The mode of the last folder; the others get `0o777` (both less the umask).
    pub(crate) last_mode: Mode,
}

/// Opens the folder `path`, which must be absolute, following only the symlinks the module docs
/// allow. `trust` is the uid besides root whose symlinks may be followed (0 outside tests). With
/// `create`, missing folders are made.
pub(crate) fn open_dir(path: &Path, trust: u32, create: Option<&Create>) -> io::Result<OwnedFd> {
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

/// The folder holding `path`, opened by [`open_dir`], and the file's name in it.
pub(crate) fn open_parent(path: &Path, trust: u32) -> io::Result<(OwnedFd, &OsStr)> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no file name", path.display()),
        ));
    };
    Ok((open_dir(parent, trust, None)?, name))
}

/// Opens `name` in the folder `dir` with `flags`, never through a symlink: one there is refused,
/// whoever owns it. `path` is the file's whole path, for errors.
pub(crate) fn open_in(
    dir: &OwnedFd,
    name: &OsStr,
    flags: OFlags,
    mode: Mode,
    path: &Path,
) -> io::Result<File> {
    match openat(dir, name, flags | OFlags::NOFOLLOW | OFlags::CLOEXEC, mode) {
        Ok(fd) => Ok(File::from(fd)),
        Err(e) => {
            let link = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|s| FileType::from_raw_mode(s.st_mode) == FileType::Symlink);
            Err(if link { refused(path, name) } else { e.into() })
        }
    }
}

/// The error for a symlink `name`, on the way to `path` or at its end, that is not followed.
pub(crate) fn refused(path: &Path, name: &OsStr) -> io::Error {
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
