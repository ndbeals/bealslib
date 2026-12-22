//! The engine on `sandfs-core`, which keeps the files, links, executable bits and the change list. Added
//! here: times of what was written, and a temporary folder for large files.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use sandfs_core::{DirSource, Error, Listing, Source, SourceKey, Stored, Workspace};
use tempfile::TempDir;

use crate::{Change, ChangeKind, Engine, Kind, Stat, moved, parent};

/// Files from this size on are kept on disk instead of in memory.
const LARGE: usize = 1 << 20;

/// Where the real folder is in the workspace: `sandfs-core` cannot mount one at `/`.
const ROOT: &str = "/root";

fn inside(path: &str) -> String {
    format!("{ROOT}{}", path.trim_end_matches('/'))
}

/// Known differences from the real folder: names and link targets that are not UTF-8 are left out,
/// and an absolute link into the folder shows as a relative one.
#[derive(Debug)]
pub struct SandfsEngine {
    root: PathBuf,
    state: Mutex<State>,
    large: Arc<Large>,
}

#[derive(Debug)]
struct State {
    files: Workspace,
    /// Of files written here and folders changed here. The real folder has the others.
    times: HashMap<String, SystemTime>,
}

impl SandfsEngine {
    /// Over the folder `root`, which must not change while the overlay is in use: what was listed once
    /// is not looked at again.
    ///
    /// # Errors
    ///
    /// Fails if `root` is not a folder, or no temporary folder can be made.
    pub fn new(root: &Path) -> io::Result<SandfsEngine> {
        let mut files = Workspace::new();
        let source = DirSource::new(root).map_err(to_io)?;
        files.mount(ROOT, Arc::new(source)).map_err(to_io)?;
        Ok(SandfsEngine {
            root: root.to_owned(),
            state: Mutex::new(State {
                files,
                times: HashMap::new(),
            }),
            large: Arc::new(Large {
                dir: tempfile::tempdir()?,
                next: AtomicU64::new(0),
            }),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The time of the real folder at `path`, which `sandfs-core` does not keep.
    fn folder_time(&self, path: &str) -> SystemTime {
        std::fs::metadata(self.root.join(path.trim_start_matches('/')))
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    }
}

impl State {
    /// `path` was made, or is gone: its folder changed now.
    fn touch_parent(&mut self, path: &str) {
        self.times
            .insert(parent(path).to_owned(), SystemTime::now());
    }

    fn kind(&self, path: &str) -> io::Result<Kind> {
        Ok(kind(self.files.stat(&inside(path)).map_err(to_io)?.kind))
    }
}

impl Engine for SandfsEngine {
    fn stat(&self, path: &str) -> io::Result<Stat> {
        let state = self.state();
        let meta = state.files.stat(&inside(path)).map_err(to_io)?;
        let modified = state.times.get(path).copied().or(meta.modified);
        Ok(Stat {
            kind: kind(meta.kind),
            size: meta.size,
            executable: meta.kind == sandfs_core::Kind::File { executable: true },
            modified: modified.unwrap_or_else(|| self.folder_time(path)),
        })
    }

    fn list(&self, path: &str) -> io::Result<Vec<(String, Kind)>> {
        let entries = self.state().files.list(&inside(path)).map_err(to_io)?;
        let mut entries: Vec<_> = entries
            .into_iter()
            .map(|e| (e.name, kind(e.kind)))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }

    fn read(&self, path: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let bytes = self.state().files.read_range(&inside(path), offset, len);
        Ok(bytes.map_err(to_io)?.to_vec())
    }

    fn read_link(&self, path: &str) -> io::Result<String> {
        self.state().files.read_link(&inside(path)).map_err(to_io)
    }

    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let mut state = self.state();
        let new = !state.files.exists(&inside(path));
        if bytes.len() < LARGE {
            state
                .files
                .write(&inside(path), bytes.to_vec())
                .map_err(to_io)?;
        } else {
            let stored = Stored {
                source: Arc::clone(&self.large) as Arc<dyn Source>,
                key: self.large.keep(bytes)?,
                size: bytes.len() as u64,
            };
            state
                .files
                .write_stored(&inside(path), stored)
                .map_err(to_io)?;
        }
        state.times.insert(path.to_owned(), SystemTime::now());
        if new {
            state.touch_parent(path);
        }
        Ok(())
    }

    fn set_executable(&self, path: &str, executable: bool) -> io::Result<()> {
        let set = self.state().files.set_executable(&inside(path), executable);
        set.map(drop).map_err(to_io)
    }

    fn set_modified(&self, path: &str, modified: SystemTime) -> io::Result<()> {
        let mut state = self.state();
        state.kind(path)?;
        state.times.insert(path.to_owned(), modified);
        Ok(())
    }

    fn make_folder(&self, path: &str) -> io::Result<()> {
        let mut state = self.state();
        state.files.mkdir(&inside(path), false).map_err(to_io)?;
        state.times.insert(path.to_owned(), SystemTime::now());
        state.touch_parent(path);
        Ok(())
    }

    fn make_link(&self, path: &str, target: &str) -> io::Result<()> {
        let mut state = self.state();
        state.files.symlink(&inside(path), target).map_err(to_io)?;
        state.times.insert(path.to_owned(), SystemTime::now());
        state.touch_parent(path);
        Ok(())
    }

    fn remove(&self, path: &str) -> io::Result<()> {
        let mut state = self.state();
        state.files.remove(&inside(path), false).map_err(to_io)?;
        state.times.remove(path);
        state.touch_parent(path);
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let mut state = self.state();
        let kind = state.kind(from)?;
        if from == to {
            return Ok(());
        }
        // `sandfs-core` moves only to a free name.
        match state.kind(to) {
            Ok(Kind::Folder) if kind != Kind::Folder => {
                return Err(io::ErrorKind::IsADirectory.into());
            }
            Ok(there) if there != Kind::Folder && kind == Kind::Folder => {
                return Err(io::ErrorKind::NotADirectory.into());
            }
            // Into itself: refuse before anything is removed.
            Ok(_) if moved(from, to, "").is_some() => {
                return Err(io::ErrorKind::DirectoryNotEmpty.into());
            }
            Ok(_) => state.files.remove(&inside(to), false).map_err(to_io)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        state
            .files
            .rename(&inside(from), &inside(to))
            .map_err(to_io)?;
        state.times.remove(to);
        let times = std::mem::take(&mut state.times);
        state.times = times
            .into_iter()
            .map(|(path, time)| (moved(&path, from, to).unwrap_or(path), time))
            .collect();
        state.touch_parent(from);
        state.touch_parent(to);
        Ok(())
    }

    fn changes(&self) -> io::Result<Vec<Change>> {
        let changes = self.state().files.changes().map_err(to_io)?;
        Ok(changes
            .into_iter()
            .map(|change| Change {
                path: change.path.as_str()[ROOT.len()..].to_owned(),
                kind: match change.kind {
                    sandfs_core::ChangeKind::Added => ChangeKind::Added,
                    sandfs_core::ChangeKind::Modified => ChangeKind::Modified,
                    sandfs_core::ChangeKind::Deleted => ChangeKind::Deleted,
                },
            })
            .collect())
    }
}

fn kind(kind: sandfs_core::Kind) -> Kind {
    match kind {
        sandfs_core::Kind::Dir => Kind::Folder,
        sandfs_core::Kind::File { .. } => Kind::File,
        sandfs_core::Kind::Symlink => Kind::Link,
    }
}

fn to_io(e: Error) -> io::Error {
    let kind = match e {
        Error::NotFound(_) => io::ErrorKind::NotFound,
        Error::AlreadyExists(_) => io::ErrorKind::AlreadyExists,
        Error::NotADirectory(_) => io::ErrorKind::NotADirectory,
        Error::IsADirectory(_) => io::ErrorKind::IsADirectory,
        Error::DirectoryNotEmpty(_) => io::ErrorKind::DirectoryNotEmpty,
        Error::InvalidPath(_) | Error::NotText(_) => io::ErrorKind::InvalidInput,
        Error::Unsupported(..) => io::ErrorKind::Unsupported,
        Error::ReadOnly(_) => io::ErrorKind::ReadOnlyFilesystem,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, e)
}

/// The large files, each under a number of its own, until the engine is dropped.
/// shortcut: a file written again leaves its old copy there; reuse them if a build fills the disk.
#[derive(Debug)]
struct Large {
    dir: TempDir,
    next: AtomicU64,
}

impl Large {
    fn keep(&self, bytes: &[u8]) -> io::Result<SourceKey> {
        let key = self.next.fetch_add(1, Ordering::Relaxed).to_string();
        std::fs::write(self.dir.path().join(&key), bytes)?;
        Ok(key.into())
    }

    fn open(&self, key: &str) -> sandfs_core::Result<std::fs::File> {
        std::fs::File::open(self.dir.path().join(key)).map_err(|e| Error::Source(e.to_string()))
    }
}

impl Source for Large {
    fn root(&self) -> sandfs_core::Result<SourceKey> {
        Ok("".into())
    }

    fn read_dir(&self, _key: &str) -> sandfs_core::Result<Listing> {
        Ok(Listing::new())
    }

    fn read_file(&self, key: &str) -> sandfs_core::Result<bytes::Bytes> {
        self.read_range(key, 0, u64::MAX)
    }

    fn read_range(&self, key: &str, offset: u64, len: u64) -> sandfs_core::Result<bytes::Bytes> {
        use std::io::{Read, Seek, SeekFrom};
        let mut file = self.open(key)?;
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.take(len).read_to_end(&mut bytes))
            .map_err(|e| Error::Source(e.to_string()))?;
        Ok(bytes.into())
    }
}
