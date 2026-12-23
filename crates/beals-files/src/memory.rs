//! File systems that leave the disk alone: [`MemoryFs`] and [`OverlayFs`]. The `memory` feature.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use crate::fs::{EntryKind, Fs, Meta, Replaced, Times, is_folder, missing};

/// Files and folders in memory. It starts empty; clones share what's in it.
///
/// It behaves as [`RealFs`](crate::RealFs) does, except that there are no symlinks, permissions
/// (`private` changes nothing) or read-only files, `..` in a path isn't resolved, and names that
/// differ in case are always two files. [`Fs::pause`] returns at once.
#[derive(Debug, Clone, Default)]
pub struct MemoryFs {
    nodes: Arc<Mutex<BTreeMap<PathBuf, Node>>>,
}

#[derive(Debug, Clone)]
struct Node {
    /// `None` for a folder.
    bytes: Option<Vec<u8>>,
    modified: SystemTime,
    accessed: SystemTime,
    created: SystemTime,
}

impl Node {
    fn new(bytes: Option<Vec<u8>>) -> Node {
        let now = SystemTime::now();
        Node {
            bytes,
            modified: now,
            accessed: now,
            created: now,
        }
    }
}

type Nodes = BTreeMap<PathBuf, Node>;

/// The one spelling a path is filed under: `./a//b` is `a/b`.
fn key(path: &Path) -> PathBuf {
    path.components()
        .filter(|part| *part != Component::CurDir)
        .collect()
}

/// `/`, or where relative paths start: a folder that is always there.
fn is_root(key: &Path) -> bool {
    key.parent().is_none()
}

fn has_folder(nodes: &Nodes, key: &Path) -> bool {
    is_root(key) || nodes.get(key).is_some_and(|node| node.bytes.is_none())
}

/// Fails unless the folder `key` belongs in is there.
fn needs_parent(nodes: &Nodes, key: &Path) -> io::Result<()> {
    match key.parent() {
        Some(parent) if !has_folder(nodes, parent) => Err(missing(parent)),
        _ => Ok(()),
    }
}

fn exists_already(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{} already exists", path.display()),
    )
}

/// Nothing here panics halfway through a change, so a poisoned lock holds good data.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MemoryFs {
    #[must_use]
    pub fn new() -> MemoryFs {
        MemoryFs::default()
    }

    fn names(&self, dir: &Path, folders: bool) -> Option<Vec<String>> {
        let (nodes, dir) = (lock(&self.nodes), key(dir));
        if !has_folder(&nodes, &dir) {
            return None;
        }
        let inside = nodes
            .iter()
            .filter(|(path, node)| path.parent() == Some(&*dir) && node.bytes.is_none() == folders)
            .filter_map(|(path, _)| Some(path.file_name()?.to_str()?.to_owned()));
        let mut names: Vec<String> = inside.collect();
        names.sort();
        Some(names)
    }

    /// Every file's path.
    fn files(&self) -> Vec<PathBuf> {
        let nodes = lock(&self.nodes);
        let files = nodes.iter().filter(|(_, node)| node.bytes.is_some());
        files.map(|(path, _)| path.clone()).collect()
    }
}

impl Fs for MemoryFs {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        let (nodes, key) = (lock(&self.nodes), key(path));
        if has_folder(&nodes, &key) {
            return Err(is_folder(path));
        }
        Ok(nodes.get(&key).and_then(|node| node.bytes.clone()))
    }

    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        Ok(self.names(dir, false))
    }

    fn list_folders(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        Ok(self.names(dir, true))
    }

    fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        let (nodes, key) = (lock(&self.nodes), key(path));
        let node = nodes.get(&key);
        if node.is_none() && !is_root(&key) {
            return Ok(None);
        }
        let bytes = node.and_then(|node| node.bytes.as_ref());
        Ok(Some(Meta {
            kind: if bytes.is_some() {
                EntryKind::File
            } else {
                EntryKind::Folder
            },
            len: bytes.map_or(0, |bytes| bytes.len() as u64),
            modified: node.map(|node| node.modified),
            accessed: node.map(|node| node.accessed),
            created: node.map(|node| node.created),
        }))
    }

    fn create_dir(&self, dir: &Path, _private: bool) -> io::Result<()> {
        let (mut nodes, key) = (lock(&self.nodes), key(dir));
        let folders = || key.ancestors().filter(|folder| !is_root(folder));
        for folder in folders() {
            if nodes.get(folder).is_some_and(|node| node.bytes.is_some()) {
                return Err(exists_already(folder));
            }
        }
        for folder in folders() {
            nodes
                .entry(folder.to_path_buf())
                .or_insert_with(|| Node::new(None));
        }
        Ok(())
    }

    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        _private: bool,
    ) -> io::Result<Replaced> {
        let (mut nodes, key) = (lock(&self.nodes), key(path));
        if new.is_some() {
            needs_parent(&nodes, &key)?;
        }
        if has_folder(&nodes, &key) {
            return match expected {
                None => Ok(Replaced::Changed),
                Some(_) => Err(is_folder(path)),
            };
        }
        if nodes.get(&key).and_then(|node| node.bytes.as_deref()) != expected {
            return Ok(Replaced::Changed);
        }
        match new {
            Some(bytes) => nodes.insert(key, Node::new(Some(bytes.to_vec()))),
            None => nodes.remove(&key),
        };
        Ok(Replaced::Done)
    }

    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (mut nodes, from_key, to_key) = (lock(&self.nodes), key(from), key(to));
        if has_folder(&nodes, &from_key) {
            return Err(is_folder(from));
        }
        if !nodes.contains_key(&from_key) {
            return Err(missing(from));
        }
        needs_parent(&nodes, &to_key)?;
        if is_root(&to_key) || nodes.contains_key(&to_key) {
            return Err(exists_already(to));
        }
        if let Some(node) = nodes.remove(&from_key) {
            nodes.insert(to_key, node);
        }
        Ok(())
    }

    fn set_times(&self, path: &Path, times: Times) -> io::Result<()> {
        let (mut nodes, key) = (lock(&self.nodes), key(path));
        if has_folder(&nodes, &key) {
            return Err(is_folder(path));
        }
        let node = nodes.get_mut(&key).ok_or_else(|| missing(path))?;
        node.modified = times.modified.unwrap_or(node.modified);
        node.accessed = times.accessed.unwrap_or(node.accessed);
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let (mut nodes, key) = (lock(&self.nodes), key(path));
        if has_folder(&nodes, &key) {
            return Err(is_folder(path));
        }
        nodes.remove(&key);
        Ok(())
    }

    fn pause(&self, _d: Duration) {}
}

/// Another file system with changes over it that stay in memory: a rehearsal, or a dry run. Reads
/// see the changes first, then `base`, which is never written to.
///
/// A write that `base` would refuse (a read-only file, a folder without permission) works here, so
/// check that apart. A symlink in `base` is read through; a write to it, a move or a removal is
/// remembered for the link's own path only.
#[derive(Debug)]
pub struct OverlayFs<B> {
    base: B,
    top: MemoryFs,
    /// Files of `base` that count as gone. Never also a file in `top`. Held through each call, so
    /// that a compare and its write are one step.
    removed: Mutex<BTreeSet<PathBuf>>,
}

/// A file that [`OverlayFs::changes`] found different; `None` where it doesn't exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

impl<B: Fs> OverlayFs<B> {
    #[must_use]
    pub fn new(base: B) -> OverlayFs<B> {
        OverlayFs {
            base,
            top: MemoryFs::new(),
            removed: Mutex::default(),
        }
    }

    /// Every file whose content is not what `base` holds now, sorted by path. New folders and
    /// changed times aren't in it.
    ///
    /// # Errors
    ///
    /// Returns the error if a file in `base` can't be read.
    pub fn changes(&self) -> io::Result<Vec<Changed>> {
        let removed = lock(&self.removed);
        let mut changes = Vec::new();
        for path in self.top.files() {
            let after = self.top.read(&path)?;
            changes.push((path, after));
        }
        changes.extend(removed.iter().map(|path| (path.clone(), None)));
        changes.sort();
        let mut found = Vec::new();
        for (path, after) in changes {
            let before = self.base.read(&path)?;
            if before != after {
                found.push(Changed {
                    path,
                    before,
                    after,
                });
            }
        }
        Ok(found)
    }

    /// Asks the layer that has `path`.
    fn ask<T>(
        &self,
        removed: &BTreeSet<PathBuf>,
        path: &Path,
        top: impl FnOnce(&MemoryFs) -> io::Result<Option<T>>,
        base: impl FnOnce(&B) -> io::Result<Option<T>>,
    ) -> io::Result<Option<T>> {
        if self.top.exists(path)? {
            top(&self.top)
        } else if removed.contains(&key(path)) {
            Ok(None)
        } else {
            base(&self.base)
        }
    }

    fn content(&self, removed: &BTreeSet<PathBuf>, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.ask(removed, path, |top| top.read(path), |base| base.read(path))
    }

    fn meta(&self, removed: &BTreeSet<PathBuf>, path: &Path) -> io::Result<Option<Meta>> {
        self.ask(
            removed,
            path,
            |top| top.metadata(path),
            |base| base.metadata(path),
        )
    }

    /// Writes a file to `top`, if its folder exists in either layer.
    fn put(&self, removed: &mut BTreeSet<PathBuf>, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.needs_parent(removed, path)?;
        if let Some(parent) = path.parent() {
            self.top.create_dir(parent, false)?;
        }
        let old = self.top.read(path)?;
        self.top.replace(path, old.as_deref(), Some(bytes), false)?;
        removed.remove(&key(path));
        Ok(())
    }

    fn needs_parent(&self, removed: &BTreeSet<PathBuf>, path: &Path) -> io::Result<()> {
        let Some(parent) = path.parent().filter(|parent| !is_root(&key(parent))) else {
            return Ok(());
        };
        match self.meta(removed, parent)? {
            Some(meta) if meta.kind == EntryKind::Folder => Ok(()),
            _ => Err(missing(parent)),
        }
    }

    fn take_away(&self, removed: &mut BTreeSet<PathBuf>, path: &Path) -> io::Result<()> {
        self.top.remove(path)?;
        removed.insert(key(path));
        Ok(())
    }
}

/// The names of both layers, sorted; `None` if neither has the folder.
fn both(base: Option<Vec<String>>, top: Option<Vec<String>>) -> Option<Vec<String>> {
    if base.is_none() && top.is_none() {
        return None;
    }
    let names: BTreeSet<String> = base.into_iter().chain(top).flatten().collect();
    Some(names.into_iter().collect())
}

impl<B: Fs> Fs for OverlayFs<B> {
    fn read(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.content(&lock(&self.removed), path)
    }

    fn read_range(&self, path: &Path, offset: u64, len: usize) -> io::Result<Option<Vec<u8>>> {
        self.ask(
            &lock(&self.removed),
            path,
            |top| top.read_range(path, offset, len),
            |base| base.read_range(path, offset, len),
        )
    }

    fn list(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        let (removed, folder) = (lock(&self.removed), key(dir));
        let mut base = self.base.list(dir)?;
        if let Some(names) = &mut base {
            names.retain(|name| !removed.contains(&folder.join(name)));
        }
        Ok(both(base, self.top.list(dir)?))
    }

    fn list_folders(&self, dir: &Path) -> io::Result<Option<Vec<String>>> {
        let _removed = lock(&self.removed);
        Ok(both(
            self.base.list_folders(dir)?,
            self.top.list_folders(dir)?,
        ))
    }

    fn metadata(&self, path: &Path) -> io::Result<Option<Meta>> {
        self.meta(&lock(&self.removed), path)
    }

    fn create_dir(&self, dir: &Path, private: bool) -> io::Result<()> {
        let removed = lock(&self.removed);
        for folder in dir.ancestors().filter(|folder| !is_root(&key(folder))) {
            match self.meta(&removed, folder)? {
                None => {}
                Some(meta) if meta.kind == EntryKind::Folder => break,
                Some(_) => return Err(exists_already(folder)),
            }
        }
        self.top.create_dir(dir, private)
    }

    fn replace(
        &self,
        path: &Path,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
        _private: bool,
    ) -> io::Result<Replaced> {
        let mut removed = lock(&self.removed);
        if new.is_some() {
            self.needs_parent(&removed, path)?;
        }
        let is_expected = match expected {
            // Anything there, a folder too, is in the way.
            None => self.meta(&removed, path)?.is_none(),
            Some(bytes) => self.content(&removed, path)?.as_deref() == Some(bytes),
        };
        if !is_expected {
            return Ok(Replaced::Changed);
        }
        match new {
            Some(bytes) => self.put(&mut removed, path, bytes)?,
            None if expected.is_some() => self.take_away(&mut removed, path)?,
            None => {}
        }
        Ok(Replaced::Done)
    }

    fn rename_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut removed = lock(&self.removed);
        let meta = self.meta(&removed, from)?.ok_or_else(|| missing(from))?;
        let bytes = self.content(&removed, from)?.ok_or_else(|| missing(from))?;
        if self.meta(&removed, to)?.is_some() {
            return Err(exists_already(to));
        }
        self.put(&mut removed, to, &bytes)?;
        self.top.set_times(
            to,
            Times {
                modified: meta.modified,
                accessed: meta.accessed,
            },
        )?;
        self.take_away(&mut removed, from)
    }

    fn set_times(&self, path: &Path, times: Times) -> io::Result<()> {
        let mut removed = lock(&self.removed);
        let meta = self.meta(&removed, path)?.ok_or_else(|| missing(path))?;
        let bytes = self.content(&removed, path)?.ok_or_else(|| missing(path))?;
        self.put(&mut removed, path, &bytes)?;
        let times = Times {
            modified: times.modified.or(meta.modified),
            accessed: times.accessed.or(meta.accessed),
        };
        self.top.set_times(path, times)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let mut removed = lock(&self.removed);
        match self.meta(&removed, path)? {
            None => Ok(()),
            Some(meta) if meta.kind == EntryKind::Folder => Err(is_folder(path)),
            Some(_) => self.take_away(&mut removed, path),
        }
    }

    fn pause(&self, d: Duration) {
        self.base.pause(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::RealFs;
    use crate::fs::tests::behaves;

    const REAL: RealFs = RealFs::new("test");

    #[test]
    fn memory_behaves_as_the_real_file_system() {
        let fs = MemoryFs::new();
        fs.create_dir(Path::new("root"), false).unwrap();
        behaves(&fs, Path::new("root"));
        // The folder relative paths start in is always there.
        behaves(&MemoryFs::new(), Path::new(""));
    }

    #[test]
    fn an_overlay_behaves_as_the_real_file_system_and_leaves_the_disk_alone() {
        let tmp = tempfile::tempdir().unwrap();
        behaves(&OverlayFs::new(REAL), tmp.path());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    #[test]
    fn one_file_has_one_name_and_clones_share_it() {
        let fs = MemoryFs::new();
        fs.create_dir(Path::new("./a/"), false).unwrap();
        fs.write_new(Path::new("a//./b.toml"), b"b", false).unwrap();
        let read = fs.clone().read(Path::new("a/b.toml"));
        assert_eq!(read.unwrap().unwrap(), b"b");
        // A file is no folder.
        assert!(fs.create_dir(Path::new("a/b.toml/c"), false).is_err());
    }

    #[test]
    fn an_overlay_hides_the_files_it_changed_moved_or_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        for name in ["changed", "gone", "moved", "same", "timed"] {
            std::fs::write(path(name), name).unwrap();
        }
        let fs = OverlayFs::new(REAL);
        fs.replace(&path("changed"), Some(b"changed"), Some(b"new"), false)
            .unwrap();
        fs.replace(&path("gone"), Some(b"gone"), None, false)
            .unwrap();
        fs.rename_new(&path("moved"), &path("here")).unwrap();
        fs.replace(&path("same"), Some(b"same"), Some(b"same"), false)
            .unwrap();
        let old = SystemTime::UNIX_EPOCH;
        let times = Times {
            modified: Some(old),
            accessed: None,
        };
        fs.set_times(&path("timed"), times).unwrap();

        assert_eq!(
            fs.list(tmp.path()).unwrap().unwrap(),
            ["changed", "here", "same", "timed"]
        );
        assert_eq!(fs.read_range(&path("gone"), 0, 9).unwrap(), None);
        assert!(!fs.exists(&path("moved")).unwrap());
        assert_eq!(
            fs.metadata(&path("timed")).unwrap().unwrap().modified,
            Some(old)
        );
        let change = |name: &str, before: Option<&str>, after: Option<&str>| Changed {
            path: path(name),
            before: before.map(|text| text.as_bytes().to_vec()),
            after: after.map(|text| text.as_bytes().to_vec()),
        };
        assert_eq!(
            fs.changes().unwrap(),
            [
                change("changed", Some("changed"), Some("new")),
                change("gone", Some("gone"), None),
                change("here", None, Some("moved")),
                change("moved", Some("moved"), None),
            ]
        );

        // A removed file can be made again, and then it isn't gone.
        fs.write_new(&path("gone"), b"gone", false).unwrap();
        assert_eq!(fs.changes().unwrap().len(), 3);
        // The disk is as it was.
        assert_eq!(std::fs::read(path("changed")).unwrap(), b"changed");
        assert!(path("gone").exists() && path("moved").exists() && !path("here").exists());
    }
}
