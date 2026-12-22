//! The file system of a dry run: writes land in memory, over the real files.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use beals_files::{Fs, Replaced};
use vfs::error::VfsErrorKind;
use vfs::{MemoryFS, OverlayFS, PhysicalFS, VfsError, VfsPath};

use crate::engine::ensure_writable;

/// Reads fall through to the project folder; writes stay in memory, for [`DryRun::changes`].
#[derive(Debug)]
pub struct DryRun {
    dir: PathBuf,
    memory: VfsPath,
    disk: VfsPath,
    merged: VfsPath,
}

/// A file the run would have written, and what it holds now (`None`: it is new).
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    /// Relative to the project folder, `/` separated.
    pub path: String,
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
}

impl DryRun {
    /// Over the project folder `dir`, which need not exist yet.
    #[must_use]
    pub fn new(dir: &Path) -> DryRun {
        let memory: VfsPath = MemoryFS::new().into();
        let disk: VfsPath = PhysicalFS::new(dir).into();
        DryRun {
            dir: dir.to_owned(),
            merged: OverlayFS::new(&[memory.clone(), disk.clone()]).into(),
            memory,
            disk,
        }
    }

    /// Every file whose content would change, sorted by path.
    ///
    /// # Errors
    ///
    /// Fails if the file on disk cannot be read.
    pub fn changes(&self) -> io::Result<Vec<Change>> {
        let mut changes = Vec::new();
        for file in self.memory.walk_dir().map_err(to_io)? {
            let file = file.map_err(to_io)?;
            if !file.is_file().map_err(to_io)? {
                continue;
            }
            let path = file.as_str().trim_start_matches('/').to_owned();
            let before = read(&self.disk.join(&path).map_err(to_io)?)?;
            let after = read(&file)?.unwrap_or_default();
            if before.as_ref() != Some(&after) {
                changes.push(Change {
                    path,
                    before,
                    after,
                });
            }
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    }

    /// `path` in the overlay; it must be inside the project folder.
    fn at(&self, path: &Path) -> io::Result<VfsPath> {
        let rel = path.strip_prefix(&self.dir).map_err(io::Error::other)?;
        let parts: Option<Vec<&str>> = rel.iter().map(|part| part.to_str()).collect();
        let parts = parts.ok_or_else(|| io::Error::other("the path is not valid Unicode"))?;
        self.merged.join(parts.join("/")).map_err(to_io)
    }
}

/// `beals` only reads, replaces and creates folders; the rest says it is unsupported.
impl Fs for DryRun {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        read(&self.at(path)?)
    }

    fn create_dir(&self, dir: &Path, _private: bool) -> io::Result<()> {
        self.at(dir)?.create_dir_all().map_err(to_io)
    }

    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        _private: bool,
    ) -> io::Result<Replaced> {
        let Some(new) = new else {
            return unsupported();
        };
        // Memory takes any write, so ask the disk whether it would.
        ensure_writable(path)?;
        let file = self.at(path)?;
        if read(&file)?.as_deref() != expected {
            return Ok(Replaced::Changed);
        }
        file.create_file().map_err(to_io)?.write_all(new)?;
        Ok(Replaced::Done)
    }

    fn write_new(&self, _path: &Path, _bytes: &[u8], _private: bool) -> io::Result<()> {
        unsupported()
    }

    fn list(&self, _dir: &Path) -> io::Result<Option<Vec<String>>> {
        unsupported()
    }

    fn remove(&self, _path: &Path) -> io::Result<()> {
        unsupported()
    }

    fn pause(&self, _d: Duration) {}
}

fn unsupported<T>() -> io::Result<T> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "not supported in a dry run",
    ))
}

fn read(file: &VfsPath) -> io::Result<Option<Vec<u8>>> {
    match file.open_file() {
        Ok(mut open) => {
            let mut bytes = Vec::new();
            open.read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        }
        Err(e) if matches!(e.kind(), VfsErrorKind::FileNotFound) => Ok(None),
        Err(e) => Err(to_io(e)),
    }
}

fn to_io(e: VfsError) -> io::Error {
    io::Error::other(e)
}
