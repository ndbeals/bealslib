//! The project's files as a plan sees them: each as the disk held it when the plan first looked, and
//! what the plan writes over it. Planning reads and writes them only through here, so the record of
//! what it read has every file it decided by or writes, as it was before the plan touched it.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::lock::LOCK_PATH;

/// What each file held on disk; `None` if there was no file.
type Seen = BTreeMap<String, Option<Vec<u8>>>;

pub(crate) struct ProjectFiles<'a> {
    dir: &'a Path,
    seen: Seen,
    /// Path to the file's final text.
    writes: BTreeMap<String, String>,
}

impl<'a> ProjectFiles<'a> {
    /// The files of the project in `dir`, the lock already looked at. Open them before the lock is
    /// parsed, so that a lock changed in between is refused, not missed.
    pub(crate) fn open(dir: &'a Path) -> Result<Self> {
        let mut files = ProjectFiles {
            dir,
            seen: Seen::new(),
            writes: BTreeMap::new(),
        };
        files.first_look(LOCK_PATH)?;
        Ok(files)
    }

    /// The file as the plan would leave it: a planned write, else what the disk held. `None` if absent.
    pub(crate) fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        match self.writes.get(path) {
            Some(text) => Ok(Some(text.clone().into_bytes())),
            None => self.first_look(path).cloned(),
        }
    }

    /// Plans a write, refusing one that `execute` could not carry out.
    pub(crate) fn write(&mut self, path: &str, text: String) -> Result<()> {
        exists(self.dir, path)?;
        // `execute` replaces what was seen, so a file that nothing read yet is looked at now.
        self.first_look(path)?;
        self.writes.insert(path.to_owned(), text);
        Ok(())
    }

    /// The paths of the planned writes.
    pub(crate) fn written(&self) -> impl Iterator<Item = &String> {
        self.writes.keys()
    }

    /// The planned writes, and what the disk held of each file the plan looked at.
    pub(crate) fn done(self) -> (BTreeMap<String, String>, Seen) {
        (self.writes, self.seen)
    }

    /// What the disk held when the plan first looked. That look wins, so a change made while
    /// planning shows up in `execute`.
    fn first_look(&mut self, path: &str) -> Result<&Option<Vec<u8>>> {
        if !self.seen.contains_key(path) {
            let bytes = on_disk(self.dir, path)?;
            self.seen.insert(path.to_owned(), bytes);
        }
        Ok(&self.seen[path])
    }
}

/// True if a file is at `path`, false if nothing is. Errors on anything that must not be written
/// to or through: a link, a directory at `path`, a file where a parent directory goes.
pub(crate) fn exists(dir: &Path, path: &str) -> Result<bool> {
    let mut at = dir.to_path_buf();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e).with_context(|| format!("reading {}", at.display())),
            Ok(meta) => {
                ensure!(
                    !meta.is_symlink(),
                    "{path}: will not write through the link {}",
                    at.display()
                );
                if parts.peek().is_some() {
                    ensure!(meta.is_dir(), "{path}: {} is not a directory", at.display());
                } else {
                    ensure!(meta.is_file(), "{path} is not a file");
                }
            }
        }
    }
    Ok(true)
}

/// The file as the disk holds it. None if absent.
pub(crate) fn on_disk(dir: &Path, path: &str) -> Result<Option<Vec<u8>>> {
    let full = dir.join(path);
    match std::fs::metadata(&full) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {path}")),
        Ok(meta) => ensure!(meta.is_file(), "{path} is not a file"),
    }
    std::fs::read(&full)
        .map(Some)
        .with_context(|| format!("reading {path}"))
}
