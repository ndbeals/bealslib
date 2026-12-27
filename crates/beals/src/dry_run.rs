//! The file system of a dry run: writes land in memory, over the real files.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use beals_files::{Fs, Meta, OverlayFs, RealFs, Replaced};

use crate::engine::ensure_writable;
use crate::git;
use crate::lock::LOCK_PATH;

/// Reads fall through to the project folder; writes stay in memory, for [`DryRun::changes`].
#[derive(Debug)]
pub struct DryRun {
    dir: PathBuf,
    overlay: OverlayFs<RealFs>,
}

/// A file the run would have written, and what it holds now (`None`: it is new).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Relative to the project folder, `/` separated.
    pub path: String,
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
}

/// What `changes` do to the project, as `git diff` text. Without the lock: it holds every template's text,
/// so its diff would bury the others.
///
/// # Errors
///
/// Fails if a file cannot be hashed.
pub fn diff(changes: &[Change]) -> anyhow::Result<String> {
    let mut diff = String::new();
    for c in changes.iter().filter(|c| c.path != LOCK_PATH) {
        let sides = ("project", "updated");
        diff += &git::diff(&c.path, sides, c.before.as_deref(), Some(&c.after))?;
    }
    Ok(diff)
}

impl DryRun {
    /// Over the project folder `dir`, which need not exist yet.
    #[must_use]
    pub fn new(dir: &Path) -> DryRun {
        DryRun {
            // As the overlay spells its paths, which `changes` takes this off.
            dir: dir
                .components()
                .filter(|part| *part != Component::CurDir)
                .collect(),
            overlay: OverlayFs::new(RealFs::new("beals")),
        }
    }

    /// Every file whose content would change, sorted by path.
    ///
    /// # Errors
    ///
    /// Fails if the file on disk cannot be read, or the run wrote outside the project folder.
    pub fn changes(&self) -> io::Result<Vec<Change>> {
        let mut changes = Vec::new();
        for change in self.overlay.changes()? {
            let rel = change
                .path
                .strip_prefix(&self.dir)
                .map_err(io::Error::other)?;
            let parts: Option<Vec<&str>> = rel.iter().map(|part| part.to_str()).collect();
            let parts = parts.ok_or_else(|| io::Error::other("the path is not valid Unicode"))?;
            changes.push(Change {
                path: parts.join("/"),
                before: change.before,
                after: change.after.unwrap_or_default(),
            });
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    }
}

/// `beals` never deletes, moves or touches a file, so those say they are unsupported.
impl Fs for DryRun {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.overlay.read(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.overlay.list(dir)
    }

    fn list_folders(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        self.overlay.list_folders(dir)
    }

    fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        self.overlay.metadata(path)
    }

    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
        self.overlay.create_dir(dir, private)
    }

    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        private: bool,
    ) -> io::Result<Replaced> {
        if new.is_none() {
            return Err(unsupported());
        }
        // Memory takes any write, so ask the disk whether it would.
        ensure_writable(path)?;
        self.overlay.replace(path, expected, new, private)
    }

    fn remove(&self, _path: &Path) -> io::Result<()> {
        Err(unsupported())
    }

    fn pause(&self, _d: Duration) {}
}

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "not supported in a dry run")
}
