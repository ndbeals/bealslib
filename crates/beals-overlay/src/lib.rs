//! An overlay over a real folder: reads fall through to it, writes are kept apart, and
//! [`Engine::changes`] lists what differs. `mount` (Linux so far) serves one as a real folder, so any
//! program can run on it.
//!
//! [`Engine`] is the seam: [`SandfsEngine`] keeps the files, and nothing outside its module names the
//! library under it. Another engine has to pass the same tests (`tests/engine.rs`).

#[cfg(target_os = "linux")]
pub mod mount;
mod sandfs;

use std::io;
use std::time::SystemTime;

pub use sandfs::SandfsEngine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    /// A symbolic link. Engines never follow one.
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    pub kind: Kind,
    /// In bytes; of a link, its target's length; of a folder, 0.
    pub size: u64,
    pub executable: bool,
    pub modified: SystemTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    /// Other content, another executable bit, or a file that became a link or the reverse.
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
}

/// The files of an overlay.
///
/// Paths start with `/` (the folder itself) and use `/` on every OS. Failures carry the
/// [`io::ErrorKind`] the same call on a real folder would give, because programs act on it: `NotFound`,
/// `AlreadyExists`, `NotADirectory`, `IsADirectory`, `DirectoryNotEmpty`.
///
/// It has no hard links, which programs do without, and no open files: a writer hands over whole files,
/// so buffering is the caller's and every engine shares it.
#[allow(
    clippy::missing_errors_doc,
    reason = "the errors are the same for all: see above"
)]
pub trait Engine: Send + Sync {
    fn stat(&self, path: &str) -> io::Result<Stat>;
    /// The entries of a folder, sorted by name.
    fn list(&self, path: &str) -> io::Result<Vec<(String, Kind)>>;
    /// Up to `len` bytes of a file from `offset`: fewer at its end, none past it.
    fn read(&self, path: &str, offset: u64, len: u64) -> io::Result<Vec<u8>>;
    fn read_link(&self, path: &str) -> io::Result<String>;

    /// Creates a file, or replaces its content and keeps its executable bit.
    fn write(&self, path: &str, bytes: &[u8]) -> io::Result<()>;
    fn set_executable(&self, path: &str, executable: bool) -> io::Result<()>;
    fn set_modified(&self, path: &str, modified: SystemTime) -> io::Result<()>;
    fn make_folder(&self, path: &str) -> io::Result<()>;
    fn make_link(&self, path: &str, target: &str) -> io::Result<()>;
    /// Removes a file, a link or an empty folder.
    fn remove(&self, path: &str) -> io::Result<()>;
    /// Moves a file, link or folder with all it holds and all its properties. As on Unix, a file
    /// replaces a file and a folder replaces an empty folder.
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;

    /// The files and links that differ from the real folder, sorted by path. Folders are not listed.
    fn changes(&self) -> io::Result<Vec<Change>>;
}

/// The folder a path is in; the root is its own.
pub(crate) fn parent(path: &str) -> &str {
    match path.rfind('/') {
        None | Some(0) => "/",
        Some(end) => &path[..end],
    }
}

/// Where `path` is once `from` is called `to`, if it is `from` or below it.
pub(crate) fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.strip_prefix(from)?;
    (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
}
