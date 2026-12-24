//! Links in folders that belong to a user, for a program that runs with more rights than that user has.
//!
//! An administrator's daemon on Windows keeps its files in the user's own folders. Any program of that user's can put
//! a junction in place of a folder there, which takes no rights, and what the daemon then writes lands where only an
//! administrator may write. So such a program refuses links in its own folders:
//!
//! - [`RealFs::refusing_links`](crate::RealFs::refusing_links) for all it does through [`RealFs`](crate::RealFs)
//! - [`check_folder`] before anything else writes in a folder, such as a log
//!
//! The check comes before the use, so a link that is made in between is still followed. On Unix, root acting for a
//! user has something stronger: [`RealFs::with_owner`](crate::RealFs::with_owner).

use std::io;
use std::path::Path;

/// Fails if `path` is a symbolic link or a junction, or is reached through one in the program's own folders: those from
/// the nearest folder called `app` (in any case) down. The folders above it are the user's, who may well keep their
/// profile on another drive with a link. Without a folder of that name, only `path` itself is looked at. A path that
/// doesn't exist is fine.
///
/// # Errors
///
/// `PermissionDenied` for a link. Returns the I/O error if a folder can't be looked at.
pub fn check(app: &str, path: &Path) -> io::Result<()> {
    let is_ours = |dir: &Path| {
        dir.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(app))
    };
    let above = path.ancestors().position(is_ours).unwrap_or(0);
    for path in path.ancestors().take(above + 1) {
        match std::fs::symlink_metadata(path) {
            // A junction counts as one too.
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "{} is a link, which a program that runs with administrator rights doesn't follow: \
                         use a real folder or file there",
                        path.display()
                    ),
                ));
            }
            Ok(_) => {}
            // Below a file there is nothing either.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// [`check`] for `dir` and everything directly in it. A folder that doesn't exist is fine.
///
/// # Errors
///
/// As for [`check`], and if `dir` can't be listed.
pub fn check_folder(app: &str, dir: &Path) -> io::Result<()> {
    check(app, dir)?;
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        check(app, &entry?.path())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fs, RealFs, Replaced};
    use std::fs;

    /// A link that takes no rights to make: a junction on Windows.
    fn link(link: &Path, target: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([link, target])
                .stdout(std::process::Stdio::null())
                .status();
            assert!(made.unwrap().success(), "mklink /J {}", link.display());
        }
    }

    fn refused<T>(result: io::Result<T>) {
        let e = result.map(drop).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        assert!(e.to_string().contains("is a link"), "{e}");
    }

    #[test]
    fn a_link_counts_in_the_programs_own_folders_only() {
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        fs::create_dir_all(elsewhere.join("myapp").join("logs")).unwrap();
        // The user's own folder is a link: fine.
        let moved = tmp.path().join("moved");
        link(&moved, &elsewhere);
        let ours = moved.join("myapp");
        check("MyApp", &ours.join("logs")).unwrap();
        check("myapp", &ours.join("not-there").join("x")).unwrap();
        check_folder("myapp", &ours).unwrap();
        check_folder("myapp", &ours.join("not-there")).unwrap();

        link(&ours.join("backups"), &elsewhere);
        refused(check("myapp", &ours.join("backups")));
        refused(check("myapp", &ours.join("backups").join("a.toml")));
        refused(check_folder("myapp", &ours));
        check("myapp", &ours.join("logs")).unwrap();
        // No folder of that name: only the path itself.
        refused(check("other", &ours.join("backups")));
        check("other", &ours.join("backups").join("a.toml")).unwrap();
    }

    #[test]
    fn a_file_system_that_refuses_links_does_nothing_through_one() {
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        let ours = tmp.path().join("myapp");
        fs::create_dir(&elsewhere).unwrap();
        fs::create_dir(&ours).unwrap();
        fs::write(elsewhere.join("a.toml"), "a").unwrap();
        fs::write(ours.join("b.toml"), "b").unwrap();
        link(&ours.join("linked"), &elsewhere);
        let through = ours.join("linked").join("a.toml");
        let new = ours.join("linked").join("new");

        let follows = RealFs::new("myapp");
        assert_eq!(follows.read(&through).unwrap(), Some(b"a".to_vec()));
        let real = follows.refusing_links(true);
        refused(real.read(&through));
        refused(real.read_range(&through, 0, 1));
        refused(real.metadata(&through));
        refused(real.list(&ours.join("linked")));
        refused(real.list_folders(&ours.join("linked")));
        refused(real.create_dir(&new, false));
        refused(real.replace(&through, Some(b"a"), Some(b"b"), false));
        refused(real.replace(&through, Some(b"a"), None, false));
        refused(real.rename_new(&through, &ours.join("c.toml")));
        refused(real.rename_new(&ours.join("b.toml"), &new));
        refused(real.set_times(&through, crate::Times::default()));
        refused(real.remove(&through));
        assert_eq!(fs::read(elsewhere.join("a.toml")).unwrap(), b"a");
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 1);

        // Beside the link, all works.
        let own = ours.join("b.toml");
        let done = real.replace(&own, Some(b"b"), Some(b"c"), false);
        assert_eq!(done.unwrap(), Replaced::Done);
        assert_eq!(real.read(&own).unwrap(), Some(b"c".to_vec()));
    }
}
