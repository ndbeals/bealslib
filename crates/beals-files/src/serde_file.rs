//! A TOML file only the app writes, loaded and saved through [`Fs`]. The `serde-file` feature.
//!
//! For state the app keeps for itself (not a file people edit; that is `beals-config`'s job):
//! [`load`] never fails. It gives the value, the default when there is none, and what went wrong
//! for the app to log. A file that doesn't parse is moved to `<file>.bad` and the default is used,
//! so one bad write never keeps the app from starting. [`save`] writes through [`Fs::replace`]:
//! atomic, and refused if someone else changed the file in between.
//!
//! ```
//! use beals_files::RealFs;
//! use beals_files::serde_file::{load, save};
//! use serde::{Deserialize, Serialize};
//!
//! // `#[serde(default)]` lets a file from an older version, without a newer field, still load.
//! #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
//! #[serde(default)]
//! struct State {
//!     stage: u32,
//!     names: Vec<String>,
//! }
//!
//! # fn main() -> std::io::Result<()> {
//! # let dir = tempfile::tempdir()?;
//! # let path = dir.path().join("state.toml");
//! let fs = RealFs::new("myapp");
//! save(&fs, &path, &State { stage: 3, names: vec![] }, "# Written by myapp. Do not edit by hand.\n\n")?;
//!
//! let loaded = load::<State>(&fs, &path);
//! assert_eq!(loaded.value.stage, 3);
//! assert!(loaded.problem.is_none());
//!
//! // A file that doesn't parse is moved aside, and the app starts with the default.
//! std::fs::write(&path, "stage = ")?;
//! let loaded = load::<State>(&fs, &path);
//! assert_eq!(loaded.value, State::default());
//! assert!(loaded.problem.is_some());
//! assert!(dir.path().join("state.toml.bad").exists());
//! # Ok(())
//! # }
//! ```

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::fs::{Fs, Replaced};

/// What [`load`] found. The parse error in [`Problem::Invalid`] quotes part of the file, so log it
/// only where the file's content may go.
#[derive(Debug)]
pub struct Loaded<T> {
    pub value: T,
    /// Why `value` is the default; `None` for a file that read fine, or none at all.
    pub problem: Option<Problem>,
}

#[derive(Debug)]
pub enum Problem {
    /// The file couldn't be read; it is left as it is.
    Unreadable(io::Error),
    /// The file didn't parse. Its bytes went to `aside` and it was removed; `moved` holds the error
    /// if that failed (the file is then left as it is, and `aside` may hold a copy).
    Invalid {
        error: String,
        aside: PathBuf,
        moved: io::Result<()>,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unreadable(e) => write!(f, "the file could not be read: {e}"),
            Problem::Invalid {
                error,
                aside,
                moved: Ok(()),
            } => write!(
                f,
                "the file is invalid ({error}); moved to {}",
                aside.display()
            ),
            Problem::Invalid {
                error,
                aside,
                moved: Err(e),
            } => write!(
                f,
                "the file is invalid ({error}); could not move it to {}: {e}",
                aside.display()
            ),
        }
    }
}

/// Reads the TOML file at `path`. A missing file (or folder) is `T::default()` with no problem.
/// The bytes are parsed as they are, so a file that isn't UTF-8 is invalid too.
pub fn load<T: DeserializeOwned + Default>(fs: &impl Fs, path: &Path) -> Loaded<T> {
    let bytes = match fs.read(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Loaded::default_with(None),
        Err(e) => return Loaded::default_with(Some(Problem::Unreadable(e))),
    };
    match toml_edit::de::from_slice(&bytes) {
        Ok(value) => Loaded {
            value,
            problem: None,
        },
        Err(e) => {
            let aside = bad_path(path);
            let moved = move_aside(fs, path, &aside, &bytes);
            Loaded::default_with(Some(Problem::Invalid {
                error: e.to_string(),
                aside,
                moved,
            }))
        }
    }
}

impl<T: Default> Loaded<T> {
    fn default_with(problem: Option<Problem>) -> Self {
        Loaded {
            value: T::default(),
            problem,
        }
    }
}

/// `<file name>.bad`, beside the file.
fn bad_path(path: &Path) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(".bad");
    PathBuf::from(name)
}

/// Copies `bytes` over `aside` (the latest bad file wins), then deletes `path` if it still holds
/// them. Not `Fs::rename_new`: that fails once a `.bad` exists, and doesn't check the bytes.
fn move_aside(fs: &impl Fs, path: &Path, aside: &Path, bytes: &[u8]) -> io::Result<()> {
    let changed = || io::Error::other("the file changed while it was moved");
    let old = fs.read(aside)?;
    if fs.replace(aside, old.as_deref(), Some(bytes), false)? == Replaced::Changed {
        return Err(changed());
    }
    // If this finds the file changed, `aside` already holds the bad bytes and the file stays.
    if fs.replace(path, Some(bytes), None, false)? == Replaced::Changed {
        return Err(changed());
    }
    Ok(())
}

/// Writes `value` as TOML after `header` (comment lines such as `"# Written by appd. Do not edit by
/// hand.\n\n"`; empty for none). The folder must exist.
///
/// The file is read first and replaced only if it still holds what was read, through a temporary
/// file in the same folder. The app owns the file, so a change in between is an error, not a retry.
///
/// # Panics
///
/// In a debug build, if a line of `header` is neither empty nor starts with `#`, because the header
/// could then change what the file says.
///
/// # Errors
///
/// Serialising failed, the file couldn't be read or written, or it changed while it was written.
pub fn save<T: Serialize>(fs: &impl Fs, path: &Path, value: &T, header: &str) -> io::Result<()> {
    debug_assert!(
        header.lines().all(|l| l.is_empty() || l.starts_with('#')),
        "every line of the header must be empty or a # comment"
    );
    let text = toml_edit::ser::to_string(value).map_err(io::Error::other)?;
    let bytes = format!("{header}{text}");
    let current = fs.read(path)?;
    match fs.replace(path, current.as_deref(), Some(bytes.as_bytes()), false)? {
        Replaced::Done => Ok(()),
        Replaced::Changed => Err(io::Error::other("the file changed while it was written")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::RealFs;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Data {
        count: u32,
        names: Vec<String>,
    }

    fn data() -> Data {
        Data {
            count: 7,
            names: vec!["a".into(), "b".into()],
        }
    }

    const HEADER: &str = "# Written by a test. Do not edit by hand.\n\n";

    fn names(dir: &Path) -> Vec<String> {
        RealFs::new("test").list(dir).unwrap().unwrap()
    }

    #[test]
    fn a_missing_file_or_folder_is_the_default_and_nothing_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load::<Data>(&RealFs::new("test"), &dir.path().join("state.toml"));
        assert_eq!(loaded.value, Data::default());
        assert!(loaded.problem.is_none());
        let loaded = load::<Data>(&RealFs::new("test"), &dir.path().join("no/dir/state.toml"));
        assert!(loaded.problem.is_none());
        assert!(names(dir.path()).is_empty());
    }

    #[test]
    fn a_saved_value_loads_back_under_its_header() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        let fs = RealFs::new("test");
        save(&fs, &path, &data(), HEADER).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().starts_with(HEADER));
        save(&fs, &path, &data(), HEADER).unwrap();
        let loaded = load::<Data>(&fs, &path);
        assert_eq!(loaded.value, data());
        assert!(loaded.problem.is_none());
        // A save leaves no temporary file.
        assert_eq!(names(dir.path()), ["state.toml"]);
    }

    #[test]
    fn an_older_file_without_some_fields_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, "count = 3\n").unwrap();
        let loaded = load::<Data>(&RealFs::new("test"), &path);
        assert_eq!((loaded.value.count, loaded.value.names.len()), (3, 0));
        assert!(loaded.problem.is_none());
    }

    #[test]
    fn an_invalid_file_is_moved_aside_and_the_latest_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        let bad = dir.path().join("state.toml.bad");
        let fs = RealFs::new("test");
        std::fs::write(&path, "count = ").unwrap();
        let loaded = load::<Data>(&fs, &path);
        assert_eq!(loaded.value, Data::default());
        let Some(Problem::Invalid { aside, moved, .. }) = loaded.problem else {
            panic!("not invalid");
        };
        assert_eq!(aside, bad);
        moved.unwrap();
        assert_eq!(std::fs::read(&bad).unwrap(), b"count = ");
        assert!(!path.exists());

        std::fs::write(&path, "names = 5\n").unwrap();
        let loaded = load::<Data>(&fs, &path);
        assert!(matches!(
            loaded.problem,
            Some(Problem::Invalid { moved: Ok(()), .. })
        ));
        assert_eq!(std::fs::read(&bad).unwrap(), b"names = 5\n");
        assert!(!path.exists());
        assert_eq!(names(dir.path()), ["state.toml.bad"]);
    }

    #[test]
    fn a_file_that_is_not_utf8_is_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        let loaded = load::<Data>(&RealFs::new("test"), &path);
        assert!(matches!(
            loaded.problem,
            Some(Problem::Invalid { moved: Ok(()), .. })
        ));
        assert_eq!(
            std::fs::read(dir.path().join("state.toml.bad")).unwrap(),
            [0xff, 0xfe, 0x00]
        );
        assert!(!path.exists());
    }

    #[test]
    fn an_unreadable_file_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::create_dir(&path).unwrap(); // a folder where the file should be
        let loaded = load::<Data>(&RealFs::new("test"), &path);
        assert_eq!(loaded.value, Data::default());
        assert!(matches!(loaded.problem, Some(Problem::Unreadable(_))));
        assert!(path.is_dir());
        assert_eq!(names(dir.path()), Vec::<String>::new()); // no file made, `list` skips folders
    }

    #[test]
    fn problems_read_as_one_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        std::fs::write(&path, "count = ").unwrap();
        let problem = load::<Data>(&RealFs::new("test"), &path).problem.unwrap();
        let text = problem.to_string();
        assert!(text.starts_with("the file is invalid"), "{text}");
        assert!(text.contains("state.toml.bad"), "{text}");
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "header")]
    fn a_header_line_that_is_not_a_comment_panics_in_a_debug_build() {
        let dir = tempfile::tempdir().unwrap();
        let _ = save(
            &RealFs::new("test"),
            &dir.path().join("state.toml"),
            &data(),
            "# fine\ncount = 1\n",
        );
    }

    #[cfg(feature = "testing")]
    mod faults {
        use super::*;
        use crate::testing::{Op, TestFs};

        fn invalid_file(dir: &Path) -> PathBuf {
            let path = dir.join("state.toml");
            std::fs::write(&path, "count = ").unwrap();
            path
        }

        #[test]
        fn a_failed_write_of_the_bad_copy_leaves_the_file_and_the_old_copy() {
            let dir = tempfile::tempdir().unwrap();
            let path = invalid_file(dir.path());
            let bad = dir.path().join("state.toml.bad");
            std::fs::write(&bad, "older").unwrap();
            let fs = TestFs::new();
            fs.fail(Op::Replace, &bad, 1);
            let loaded = load::<Data>(&fs, &path);
            assert_eq!(loaded.value, Data::default());
            let Some(Problem::Invalid { moved, .. }) = loaded.problem else {
                panic!("not invalid");
            };
            assert!(moved.is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"count = ");
            assert_eq!(std::fs::read(&bad).unwrap(), b"older");
        }

        #[test]
        fn a_file_changed_before_it_is_deleted_stays_and_the_copy_holds_the_bad_bytes() {
            let dir = tempfile::tempdir().unwrap();
            let path = invalid_file(dir.path());
            let bad = dir.path().join("state.toml.bad");
            let fs = TestFs::new();
            let other = path.clone();
            // Between the copy and the delete someone writes the file.
            fs.before(Op::Replace, &path, move || {
                std::fs::write(&other, "count = 9\n").unwrap();
            });
            let loaded = load::<Data>(&fs, &path);
            let Some(Problem::Invalid { moved, .. }) = loaded.problem else {
                panic!("not invalid");
            };
            let error = moved.unwrap_err();
            assert!(error.to_string().contains("changed"), "{error}");
            assert_eq!(std::fs::read(&bad).unwrap(), b"count = ");
            assert_eq!(std::fs::read(&path).unwrap(), b"count = 9\n");
        }

        #[test]
        fn a_save_after_someone_else_changed_the_file_is_an_error_and_keeps_their_bytes() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("state.toml");
            std::fs::write(&path, "count = 1\n").unwrap();
            let fs = TestFs::new();
            let other = path.clone();
            fs.before(Op::Replace, &path, move || {
                std::fs::write(&other, "count = 2\n").unwrap();
            });
            let error = save(&fs, &path, &data(), HEADER).unwrap_err();
            assert!(error.to_string().contains("changed"), "{error}");
            assert_eq!(std::fs::read(&path).unwrap(), b"count = 2\n");
            assert_eq!(names(dir.path()), ["state.toml"]);
        }
    }
}
