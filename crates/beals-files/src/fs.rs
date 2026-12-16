//! What a config store needs from the file system, and the real thing.
//!
//! [`Fs`] has one job beyond plain reads: [`Fs::replace`] changes a file only if it still holds
//! what the caller last saw, so a hand edit made in the meantime is never overwritten. Nothing
//! here reads the clock or retries; callers pass in the time and decide what to retry.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::platform;

/// How [`Fs::replace`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replaced {
    Done,
    /// The file wasn't what was expected, so nothing was written or deleted.
    Changed,
}

/// The file system, as the config store sees it.
pub trait Fs: Send + 'static {
    /// The file's bytes, or `None` if it doesn't exist (or its folder doesn't). Follows symlinks.
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>>;

    /// The names of the files (not folders) in `dir`, sorted, or `None` if `dir` doesn't exist.
    /// Names that aren't valid Unicode are left out.
    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>>;

    /// Creates `dir` and any missing parents (they go to the owner too, see
    /// [`RealFs::with_owner`]). Does nothing if `dir` exists, whatever its
    /// permissions. A `private` folder is created with permissions that admit only the current
    /// user and SYSTEM, and what's created inside inherits them; parents are made normally.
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
    ///   link is an error. Deleting removes the link, not the file it points to.
    /// - A read-only file is refused (`PermissionDenied`). Other errors, including a file that
    ///   another program holds locked, are returned as they are and leave the original untouched.
    /// - Nothing is left behind on failure, unless the temporary file can't be removed. Folders
    ///   are not created.
    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced>;

    /// Creates a file that must not exist yet (`AlreadyExists` if it does), for backups and kept
    /// copies. It's complete or absent: the bytes go to a temporary file that is then moved in.
    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> io::Result<()>;

    /// Deletes a file the daemon made itself, like a leftover temporary file (see
    /// [`is_temp_name`]). A file that's already gone is fine. Never use it on the user's files:
    /// that's [`Fs::replace`].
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
}

impl RealFs {
    pub const fn new(app: &'static str) -> RealFs {
        RealFs { app, owner: None }
    }

    /// Running as root for a user: new files and folders get this `(uid, gid)`, and a replaced
    /// file keeps its old owner. Does nothing unless the process is root, and on Windows.
    ///
    /// The owner is the user's: when root acts for one, `XDG_*` variables are ignored (see
    /// `ActFor` in beals-instance), so a user with custom XDG folders won't find these files.
    pub const fn with_owner(self, owner: Option<(u32, u32)>) -> RealFs {
        RealFs { owner, ..self }
    }
}

impl Fs for RealFs {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        read_if_exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                continue;
            }
            if let Ok(name) = entry.file_name().into_string() {
                names.push(name);
            }
        }
        names.sort();
        Ok(Some(names))
    }

    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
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
        // Find the real file first: a broken link must fail before anything is written.
        let target = resolve_link(path)?;
        match new {
            Some(bytes) => write_over(&target, expected, bytes, private, self.app, self.owner),
            None => delete_if(path, expected),
        }
    }

    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
        match self.replace(path, None, Some(bytes), private)? {
            Replaced::Done => Ok(()),
            Replaced::Changed => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", path.display()),
            )),
        }
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn pause(&self, d: Duration) {
        std::thread::sleep(d);
    }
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

/// A rename can replace a read-only file on Windows, and so can a delete; the user marked it for
/// a reason.
fn refuse_read_only(path: &Path) -> io::Result<()> {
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
            refuse_read_only(target)?;
            // The user's mode stays, private or not (spec: a hand-made 0644 file isn't tightened).
            #[cfg(unix)]
            {
                platform::copy_mode(target, temp.path())?;
                platform::copy_owner(target, temp.path())?;
            }
            fs::rename(temp.path(), target)?;
            temp.moved();
            sync_folder(target);
            Ok(Replaced::Done)
        }
    }
}

/// Gives a new file its owner (Unix, root only).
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
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = target.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "the path has no file name")
        })?;
        let mut temp_name = OsString::from(".");
        temp_name.push(name);
        temp_name.push(format!(
            ".{}-{}.{app}-tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let path = target.with_file_name(temp_name);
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
    file.sync_all()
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
mod tests {
    use super::*;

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
        assert!(names(tmp.path()).is_empty());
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

    #[cfg(windows)]
    #[test]
    fn private_files_and_folders_admit_only_the_user_and_system() {
        use crate::platform::{dacl_of, private_dacl};

        /// Checks the permissions read back from the disk: protected, and exactly the two
        /// entries.
        fn assert_private(path: &Path, dir: bool) {
            let aces = |sddl: &str| sddl[sddl.find('(').unwrap()..].to_owned();
            let got = dacl_of(path).unwrap();
            let flags = &got[..got.find('(').unwrap()];
            assert!(flags.starts_with("D:") && flags.contains('P'), "{got}");
            assert_eq!(aces(&got), aces(&private_dacl(dir).unwrap()), "{got}");
        }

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

    /// The names the apps' own tests expect: `.<file>.<pid>-<n>.<app>-tmp`, next to the target.
    #[test]
    fn temp_files_are_named_as_the_apps_name_them() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("settings.toml");
        for app in ["lghub", "pcpanel"] {
            let temp = TempFile::write(&target, b"x", false, app).unwrap();
            let name = temp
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
            assert_eq!(temp.path().parent(), target.parent());
            assert!(is_temp_name(&name, app));
        }
    }
}
