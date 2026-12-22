//! The log and data folders. They are used by plain path, so a root process takes only folders
//! that nobody else can change: it would follow a symlink another user planted there.

use std::io;
use std::path::Path;

/// Creates `dir` and its missing parents, if [`check`] allows it.
pub(crate) fn create(dir: &Path) -> io::Result<()> {
    check(dir)?;
    std::fs::create_dir_all(dir)?;
    check(dir) // again: under a umask of 0, or with an inherited ACL, others can change the new folder
}

/// For root on Unix: refuses (`PermissionDenied`) a folder that someone else could change, or
/// swap through a folder or symlink on the way. A missing one is fine if only root can make it.
#[cfg_attr(
    not(unix),
    allow(clippy::unnecessary_wraps, reason = "the check can fail on Unix")
)]
pub(crate) fn check(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if unix::is_root() {
        return unix::only_root_changes(&std::path::absolute(dir)?, 0);
    }
    let _ = dir;
    Ok(())
}

#[cfg(unix)]
pub(crate) mod unix {
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use std::{fs, io};

    /// Symlinks followed at most, as Linux's own limit.
    const MAX_LINKS: u32 = 40;

    #[cfg(test)]
    thread_local! {
        /// Makes this thread pass for root, for tests.
        pub(crate) static AS_ROOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Makes this thread pass for root. False if it really is: then its temp folders are root's too.
    #[cfg(test)]
    pub(crate) fn pass_for_root() -> bool {
        AS_ROOT.set(true);
        !rustix::process::geteuid().is_root()
    }

    pub(super) fn is_root() -> bool {
        #[cfg(test)]
        if AS_ROOT.get() {
            return true;
        }
        rustix::process::geteuid().is_root()
    }

    /// `path` must be absolute. `trust` is a uid that counts as root (0 outside tests).
    pub(super) fn only_root_changes(path: &Path, trust: u32) -> io::Result<()> {
        if walk(path, trust, 0)? {
            return Err(refused(path));
        }
        Ok(())
    }

    /// Goes down from `/`, so each step is looked up in folders already found safe. Returns whether
    /// anyone may add names to the last folder that exists (a sticky one, like `/tmp`).
    fn walk(path: &Path, trust: u32, links: u32) -> io::Result<bool> {
        let mut steps: Vec<&Path> = path.ancestors().collect();
        steps.reverse();
        let mut shared = false;
        for step in steps {
            let meta = match fs::symlink_metadata(step) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => break, // root makes the rest
                found => found?,
            };
            if meta.uid() != 0 && meta.uid() != trust {
                return Err(refused(step));
            }
            shared = if meta.file_type().is_symlink() {
                if links == MAX_LINKS {
                    return Err(io::Error::other("too many levels of symbolic links"));
                }
                let target = step.parent().unwrap_or(step).join(fs::read_link(step)?);
                walk(&target, trust, links + 1)?
            } else {
                // On Linux the group's bits also cover what an ACL allows.
                let others_write = meta.mode() & 0o022 != 0;
                if others_write && meta.mode() & 0o1000 == 0 {
                    return Err(refused(step));
                }
                #[cfg(target_os = "macos")]
                if super::acl::allows_anything(step)? {
                    return Err(refused(step));
                }
                others_write
            };
        }
        Ok(shared)
    }

    fn refused(path: &Path) -> io::Error {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "someone other than root can change {}, so a root process writes nothing there",
                path.display()
            ),
        )
    }
}

/// macOS access control lists, which the mode doesn't show.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod acl {
    use std::ffi::{CString, c_char, c_int, c_uint, c_void};
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    // From <sys/acl.h>.
    const ACL_TYPE_EXTENDED: c_uint = 0x100;
    const ACL_FIRST_ENTRY: c_int = 0;
    const ACL_NEXT_ENTRY: c_int = -1;
    const ACL_EXTENDED_DENY: c_uint = 2;

    unsafe extern "C" {
        fn acl_get_link_np(path: *const c_char, kind: c_uint) -> *mut c_void;
        fn acl_get_entry(acl: *mut c_void, id: c_int, entry: *mut *mut c_void) -> c_int;
        fn acl_get_tag_type(entry: *mut c_void, tag: *mut c_uint) -> c_int;
        fn acl_free(object: *mut c_void) -> c_int;
    }

    /// Whether `path` (not what it links to) has an ACL entry that isn't a denial. What the entry
    /// allows, and whom, isn't looked at. Home folders have a denial by default.
    pub(super) fn allows_anything(path: &Path) -> io::Result<bool> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: `path` is a live string that ends with a NUL.
        let acl = unsafe { acl_get_link_np(path.as_ptr(), ACL_TYPE_EXTENDED) };
        if acl.is_null() {
            let error = io::Error::last_os_error();
            // The caller has just seen the file, so this means that it has no ACL.
            return match error.kind() {
                io::ErrorKind::NotFound => Ok(false),
                _ => Err(error),
            };
        }
        let mut entry = ptr::null_mut();
        let mut id = ACL_FIRST_ENTRY;
        let mut allows = false;
        // SAFETY: `acl` is the live ACL from above, and `entry` a live local the call fills in.
        while !allows && unsafe { acl_get_entry(acl, id, &raw mut entry) } == 0 {
            let mut tag = 0;
            // SAFETY: `entry` was just filled in and points into `acl`; `tag` is a live local.
            let read = unsafe { acl_get_tag_type(entry, &raw mut tag) };
            allows = read != 0 || tag != ACL_EXTENDED_DENY;
            id = ACL_NEXT_ENTRY;
        }
        // SAFETY: `acl` came from `acl_get_link_np`, and neither it nor `entry` is used after this.
        unsafe { acl_free(acl) };
        Ok(allows)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::path::{Path, PathBuf};

    use super::unix::{only_root_changes, pass_for_root};
    use super::*;

    /// A folder `name` in `dir` with this mode.
    fn folder(dir: &Path, name: &str, mode: u32) -> PathBuf {
        let path = dir.join(name);
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
        path
    }

    /// A temp folder, and whether a path in it is accepted when our own user counts as root.
    fn temp() -> (tempfile::TempDir, impl Fn(&Path) -> bool) {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), Permissions::from_mode(0o755)).unwrap();
        let uid = fs::metadata(dir.path()).unwrap().uid();
        (dir, move |path: &Path| {
            only_root_changes(path, uid)
                .inspect_err(|e| assert_eq!(e.kind(), io::ErrorKind::PermissionDenied))
                .is_ok()
        })
    }

    #[test]
    fn a_folder_only_root_can_change_is_accepted() {
        let (dir, accepts) = temp();
        let dir = dir.path();
        assert!(accepts(dir));
        assert!(accepts(&dir.join("missing/too")));
        let sticky = folder(dir, "sticky", 0o1777);
        assert!(accepts(&folder(&sticky, "ours", 0o755)));
        symlink(dir, dir.join("link")).unwrap();
        assert!(accepts(&dir.join("link/missing")));
    }

    #[test]
    fn a_folder_others_can_change_is_refused() {
        let (dir, accepts) = temp();
        let dir = dir.path();
        let open = folder(dir, "open", 0o777);
        let sticky = folder(dir, "sticky", 0o1777);
        assert!(!accepts(&open) && !accepts(&open.join("missing")));
        assert!(!accepts(&folder(dir, "group", 0o775)));
        assert!(!accepts(&sticky) && !accepts(&sticky.join("missing")));
        // Through links: to such a folder, and to a link that lies in one.
        symlink(&open, dir.join("to-open")).unwrap();
        assert!(!accepts(&dir.join("to-open")));
        symlink(dir, open.join("back")).unwrap();
        symlink("open/back", dir.join("through-open")).unwrap();
        assert!(!accepts(&dir.join("through-open")));
    }

    #[test]
    fn a_link_to_itself_is_an_error() {
        let (dir, _) = temp();
        let link = dir.path().join("loop");
        symlink(&link, &link).unwrap();
        let uid = fs::metadata(dir.path()).unwrap().uid();
        assert!(only_root_changes(&link, uid).is_err());
    }

    #[test]
    fn root_refuses_another_users_folder_and_makes_nothing_there() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        if !pass_for_root() {
            return;
        }
        let refused = create(&logs).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert!(!logs.exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_acl_that_allows_something_is_refused() {
        let (dir, accepts) = temp();
        let chmod = |entry: &str| {
            let mut chmod = std::process::Command::new("/bin/chmod");
            let done = chmod.args(["+a", entry]).arg(dir.path()).status().unwrap();
            assert!(done.success());
        };
        chmod("everyone deny add_file");
        assert!(accepts(dir.path()));
        chmod("everyone allow add_file");
        assert!(!accepts(dir.path()));
        assert!(!accepts(&dir.path().join("missing")));
    }
}
