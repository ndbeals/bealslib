//! Serves an [`Engine`] as a real folder through FUSE. Hard links are refused, and of the permissions
//! only the executable bit is kept.
//!
//! It is no sandbox: a program run in the folder can still reach every other place the user can.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use fuser::{
    BackgroundSession, Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags,
    Generation, INodeNo, LockOwner, Mode, MountOption, OpenFlags, Owner, RenameFlags, ReplyAttr,
    ReplyCreate, ReplyData, ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyOpen, ReplyWrite, Request,
    SecurityContext, SetAttr, TimeOrNow, WriteFlags,
};

use tempfile::SpooledTempFile;

use crate::{Engine, Kind, Stat, copy_out, moved, scratch};

/// How long the kernel may answer from its own memory. Every change comes through it, so what it
/// remembers stays right.
const REMEMBER: Duration = Duration::from_secs(1);

/// A mounted overlay; dropping it unmounts too, without saying whether that worked.
#[derive(Debug)]
pub struct Mount {
    session: BackgroundSession,
    state: Arc<Mutex<State>>,
}

impl Mount {
    /// Serves `engine` at the empty folder `at`.
    ///
    /// # Errors
    ///
    /// Fails if this machine cannot mount FUSE file systems, or not there.
    pub fn new(engine: Arc<dyn Engine>, at: &Path) -> io::Result<Mount> {
        let mut config = Config::default();
        config.mount_options = vec![MountOption::FSName("beals-overlay".to_owned())];
        let files = Files {
            engine,
            state: Arc::new(Mutex::new(State::new())),
        };
        let state = Arc::clone(&files.state);
        let session = fuser::spawn_mount(files, at, &config)?;
        Ok(Mount { session, state })
    }

    /// Unmounts. After this the engine has everything that was written.
    ///
    /// # Errors
    ///
    /// Fails with `ResourceBusy` if a program still uses the folder after a few seconds. The folder is
    /// gone for others then, and that program can change nothing more.
    pub fn unmount(self) -> io::Result<()> {
        let unmounted = self.session.umount_and_join();
        lock(&self.state).closed = true;
        unmounted
    }
}

struct Files {
    engine: Arc<dyn Engine>,
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The kernel names files by number. shortcut: numbers are kept until the unmount; implement
/// `forget` if a mount is to live for days.
#[derive(Debug)]
struct State {
    nodes: HashMap<u64, Node>,
    numbers: HashMap<String, u64>,
    /// What an open folder listed when it was opened, so removing files does not shift the rest.
    folders: HashMap<u64, Vec<(u64, FileType, String)>>,
    last: u64,
    /// Unmounted: nothing may change any more.
    closed: bool,
}

#[derive(Debug, Default)]
struct Node {
    /// `None` once removed, while programs still have it open.
    path: Option<String>,
    /// How many times it is open.
    open: usize,
    /// The content while it is written to, or has no name.
    content: Option<Content>,
}

#[derive(Debug)]
struct Content {
    /// In memory only as far as the engine allows.
    file: SpooledTempFile,
    modified: SystemTime,
    /// The engine does not have it yet.
    unsaved: bool,
}

impl Content {
    fn read(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        (&mut self.file).take(len).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

type Answer<T> = Result<T, Errno>;

impl State {
    fn new() -> State {
        let mut state = State {
            nodes: HashMap::new(),
            numbers: HashMap::new(),
            folders: HashMap::new(),
            last: 0,
            closed: false,
        };
        // The kernel calls the root 1.
        state.number("/");
        state
    }

    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn number(&mut self, path: &str) -> u64 {
        if let Some(number) = self.numbers.get(path) {
            return *number;
        }
        let number = self.next();
        self.numbers.insert(path.to_owned(), number);
        let node = Node {
            path: Some(path.to_owned()),
            ..Node::default()
        };
        self.nodes.insert(number, node);
        number
    }

    fn node(&mut self, number: u64) -> Answer<&mut Node> {
        self.nodes.get_mut(&number).ok_or(Errno::ENOENT)
    }

    fn path(&self, number: INodeNo) -> Answer<String> {
        let node = self.nodes.get(&number.0);
        node.and_then(|n| n.path.clone()).ok_or(Errno::ENOENT)
    }

    fn child(&self, folder: INodeNo, name: &OsStr) -> Answer<String> {
        // The engine's paths are text.
        let name = name.to_str().ok_or(Errno::EINVAL)?;
        Ok(join(&self.path(folder)?, name))
    }

    /// The content of an open file, taken from the engine the first time.
    fn content(&mut self, engine: &dyn Engine, number: u64) -> Answer<&mut Content> {
        let node = self.node(number)?;
        if node.content.is_none() {
            let path = node.path.as_deref().ok_or(Errno::ENOENT)?;
            let mut file = tempfile::spooled_tempfile_in(engine.memory_for(path), scratch());
            copy_out(engine, path, &mut file)?;
            node.content = Some(Content {
                file,
                modified: engine.stat(path)?.modified,
                unsaved: false,
            });
        }
        node.content.as_mut().ok_or(Errno::EIO)
    }

    /// Hands what was written to the engine.
    fn save(&mut self, engine: &dyn Engine, number: u64) -> Answer<()> {
        let closed = self.closed;
        let node = self.node(number)?;
        if let (Some(path), Some(content)) = (&node.path, &mut node.content)
            && content.unsaved
        {
            if closed {
                return Err(Errno::EROFS);
            }
            content.file.rewind()?;
            engine.write(path, &mut content.file)?;
            engine.set_modified(path, content.modified)?;
            content.unsaved = false;
        }
        Ok(())
    }

    /// Keeps the content of the file at `path`, which is about to go, for programs that have it open.
    fn keep_open(&mut self, engine: &dyn Engine, path: &str) -> Answer<()> {
        if let Some(number) = self.numbers.get(path).copied()
            && self.node(number)?.open > 0
        {
            self.content(engine, number)?;
        }
        Ok(())
    }

    /// The file at `path` is gone.
    fn unname(&mut self, path: &str) {
        if let Some(number) = self.numbers.remove(path)
            && let Some(node) = self.nodes.get_mut(&number)
        {
            node.path = None;
            if node.open == 0 {
                self.nodes.remove(&number);
            }
        }
    }

    fn renamed(&mut self, from: &str, to: &str) {
        for (number, node) in &mut self.nodes {
            if let Some(path) = &mut node.path
                && let Some(new) = moved(path, from, to)
            {
                self.numbers.remove(path);
                self.numbers.insert(new.clone(), *number);
                *path = new;
            }
        }
    }
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

fn file_type(kind: Kind) -> FileType {
    match kind {
        Kind::Folder => FileType::Directory,
        Kind::File => FileType::RegularFile,
        Kind::Link => FileType::Symlink,
    }
}

fn attributes(number: u64, stat: &Stat) -> FileAttr {
    FileAttr {
        ino: INodeNo(number),
        size: stat.size,
        blocks: stat.size.div_ceil(512),
        atime: stat.modified,
        mtime: stat.modified,
        ctime: stat.modified,
        crtime: stat.modified,
        kind: file_type(stat.kind),
        perm: match stat.kind {
            Kind::Link => 0o777,
            Kind::Folder => 0o755,
            Kind::File if stat.executable => 0o755,
            Kind::File => 0o644,
        },
        nlink: 1,
        uid: rustix::process::getuid().as_raw(),
        gid: rustix::process::getgid().as_raw(),
        rdev: 0,
        blksize: 4096,
        flags: 0,
    }
}

fn executable(mode: Mode) -> bool {
    mode.bits() & 0o100 != 0
}

impl Files {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// The state, for a call that changes files.
    fn changing(&self) -> Answer<MutexGuard<'_, State>> {
        let state = self.state();
        if state.closed {
            return Err(Errno::EROFS);
        }
        Ok(state)
    }

    fn attr(&self, state: &mut State, number: u64) -> Answer<FileAttr> {
        let node = state.node(number)?;
        let mut stat = match &node.path {
            Some(path) => self.engine.stat(path)?,
            None => Stat {
                kind: Kind::File,
                size: 0,
                executable: false,
                modified: SystemTime::UNIX_EPOCH,
            },
        };
        if let Some(content) = &mut node.content {
            stat.size = content.file.seek(SeekFrom::End(0))?;
            stat.modified = content.modified;
        }
        Ok(attributes(number, &stat))
    }

    fn entry(&self, state: &mut State, path: &str) -> Answer<FileAttr> {
        // Asked first, so that names that are not there get no number.
        self.engine.stat(path)?;
        let number = state.number(path);
        self.attr(state, number)
    }

    fn set(&self, number: u64, set: &SetAttr) -> Answer<FileAttr> {
        let mut state = self.changing()?;
        if let Some(size) = set.size {
            let content = state.content(&*self.engine, number)?;
            content.file.set_len(size)?;
            content.modified = SystemTime::now();
            content.unsaved = true;
        }
        let modified = set.mtime.map(|time| match time {
            TimeOrNow::SpecificTime(time) => time,
            TimeOrNow::Now => SystemTime::now(),
        });
        if let (Some(modified), Some(content)) = (modified, &mut state.node(number)?.content) {
            content.modified = modified;
        }
        state.save(&*self.engine, number)?;
        let node = state.node(number)?;
        if node.open == 0 {
            node.content = None;
        }
        if let Some(path) = &node.path {
            if let Some(modified) = modified {
                self.engine.set_modified(path, modified)?;
            }
            if let Some(mode) = set.mode
                && self.engine.stat(path)?.kind == Kind::File
            {
                self.engine.set_executable(path, executable(mode))?;
            }
        }
        self.attr(&mut state, number)
    }

    fn remove(&self, folder: INodeNo, name: &OsStr) -> Answer<()> {
        let mut state = self.changing()?;
        let path = state.child(folder, name)?;
        state.keep_open(&*self.engine, &path)?;
        self.engine.remove(&path)?;
        state.unname(&path);
        Ok(())
    }

    fn list(&self, folder: INodeNo) -> Answer<u64> {
        let mut state = self.state();
        let path = state.path(folder)?;
        let mut entries: Vec<_> = [".", ".."]
            .map(|name| (folder.0, FileType::Directory, name.to_owned()))
            .into();
        for (name, kind) in self.engine.list(&path)? {
            let number = state.number(&join(&path, &name));
            entries.push((number, file_type(kind), name));
        }
        let handle = state.next();
        state.folders.insert(handle, entries);
        Ok(handle)
    }
}

/// Answers with `$answer` if it worked, else with the error.
macro_rules! answer {
    ($reply:ident, $result:expr, |$value:pat_param| $answer:expr) => {
        match $result {
            Ok($value) => $answer,
            Err(error) => $reply.error(error),
        }
    };
}

impl Filesystem for Files {
    fn destroy(&self) {
        let mut state = self.state();
        let numbers: Vec<_> = state.nodes.keys().copied().collect();
        for number in numbers {
            // Closing a file already saved it and reported a failure.
            let _ = state.save(&*self.engine, number);
        }
    }

    fn lookup(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let mut state = self.state();
        let path = state.child(parent, name);
        answer!(reply, path.and_then(|p| self.entry(&mut state, &p)), |a| {
            reply.entry(&REMEMBER, &a, Generation(0));
        });
    }

    fn getattr(&self, _: &Request, ino: INodeNo, _: Option<FileHandle>, reply: ReplyAttr) {
        answer!(reply, self.attr(&mut self.state(), ino.0), |a| {
            reply.attr(&REMEMBER, &a);
        });
    }

    fn setattr(
        &self,
        _: &Request,
        ino: INodeNo,
        set: SetAttr,
        _: Option<FileHandle>,
        _: bool,
        reply: ReplyAttr,
    ) {
        answer!(reply, self.set(ino.0, &set), |a| reply.attr(&REMEMBER, &a));
    }

    fn readlink(&self, _: &Request, ino: INodeNo, reply: ReplyData) {
        let path = self.state().path(ino);
        let target = path.and_then(|p| Ok(self.engine.read_link(&p)?));
        answer!(reply, target, |t| reply.data(t.as_bytes()));
    }

    fn mkdir(
        &self,
        _: &Request,
        parent: INodeNo,
        name: &OsStr,
        _: Mode,
        _: Mode,
        _: Owner,
        _: &[SecurityContext<'_>],
        reply: ReplyEntry,
    ) {
        let mut state = match self.changing() {
            Ok(state) => state,
            Err(error) => return reply.error(error),
        };
        let made = state.child(parent, name).and_then(|path| {
            self.engine.make_folder(&path)?;
            self.entry(&mut state, &path)
        });
        answer!(reply, made, |a| reply.entry(&REMEMBER, &a, Generation(0)));
    }

    fn symlink(
        &self,
        _: &Request,
        parent: INodeNo,
        name: &OsStr,
        target: &Path,
        _: Owner,
        _: &[SecurityContext<'_>],
        reply: ReplyEntry,
    ) {
        let mut state = match self.changing() {
            Ok(state) => state,
            Err(error) => return reply.error(error),
        };
        let made = state.child(parent, name).and_then(|path| {
            let target = target.to_str().ok_or(Errno::EINVAL)?;
            self.engine.make_link(&path, target)?;
            self.entry(&mut state, &path)
        });
        answer!(reply, made, |a| reply.entry(&REMEMBER, &a, Generation(0)));
    }

    /// What a file system without hard links says; git and cargo then copy.
    fn link(&self, _: &Request, _: INodeNo, _: INodeNo, _: &OsStr, reply: ReplyEntry) {
        reply.error(Errno::EPERM);
    }

    fn unlink(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        answer!(reply, self.remove(parent, name), |()| reply.ok());
    }

    fn rmdir(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        answer!(reply, self.remove(parent, name), |()| reply.ok());
    }

    fn rename(
        &self,
        _: &Request,
        parent: INodeNo,
        name: &OsStr,
        new_parent: INodeNo,
        new_name: &OsStr,
        flags: RenameFlags,
        _: Option<Owner>,
        reply: ReplyEmpty,
    ) {
        let mut state = match self.changing() {
            Ok(state) => state,
            Err(error) => return reply.error(error),
        };
        let renamed = (|| {
            let from = state.child(parent, name)?;
            let to = state.child(new_parent, new_name)?;
            if flags.contains(RenameFlags::RENAME_NOREPLACE) && self.engine.stat(&to).is_ok() {
                return Err(Errno::EEXIST);
            }
            if !(flags - RenameFlags::RENAME_NOREPLACE).is_empty() {
                return Err(Errno::EINVAL);
            }
            state.keep_open(&*self.engine, &to)?;
            self.engine.rename(&from, &to)?;
            if from != to {
                state.unname(&to);
                state.renamed(&from, &to);
            }
            Ok(())
        })();
        answer!(reply, renamed, |()| reply.ok());
    }

    fn open(&self, _: &Request, ino: INodeNo, _: OpenFlags, _: bool, reply: ReplyOpen) {
        let mut state = self.state();
        answer!(reply, state.node(ino.0), |node| {
            node.open += 1;
            reply.opened(FileHandle(0), FopenFlags::empty());
        });
    }

    fn create(
        &self,
        _: &Request,
        parent: INodeNo,
        name: &OsStr,
        mode: Mode,
        _: Mode,
        _: OpenFlags,
        _: bool,
        _: Owner,
        _: &[SecurityContext<'_>],
        reply: ReplyCreate,
    ) {
        let mut state = match self.changing() {
            Ok(state) => state,
            Err(error) => return reply.error(error),
        };
        let made = (|| {
            let path = state.child(parent, name)?;
            self.engine.write(&path, &mut io::empty())?;
            self.engine.set_executable(&path, executable(mode))?;
            let attr = self.entry(&mut state, &path)?;
            state.node(attr.ino.0)?.open += 1;
            Ok(attr)
        })();
        answer!(reply, made, |a| {
            let no_flags = FopenFlags::empty();
            reply.created(&REMEMBER, &a, Generation(0), FileHandle(0), no_flags);
        });
    }

    fn read(
        &self,
        _: &Request,
        ino: INodeNo,
        _: FileHandle,
        offset: u64,
        size: u32,
        _: OpenFlags,
        _: Option<LockOwner>,
        reply: ReplyData,
    ) {
        let mut state = self.state();
        let node = match state.node(ino.0) {
            Ok(node) => node,
            Err(error) => return reply.error(error),
        };
        let bytes = match (&mut node.content, &node.path) {
            (Some(content), _) => content.read(offset, size.into()),
            (None, Some(path)) => self.engine.read(path, offset, size.into()),
            (None, None) => Err(io::ErrorKind::NotFound.into()),
        };
        let bytes = bytes.map_err(Errno::from);
        answer!(reply, bytes, |b| reply.data(&b));
    }

    fn write(
        &self,
        _: &Request,
        ino: INodeNo,
        _: FileHandle,
        offset: u64,
        data: &[u8],
        _: WriteFlags,
        _: OpenFlags,
        _: Option<LockOwner>,
        reply: ReplyWrite,
    ) {
        let mut state = match self.changing() {
            Ok(state) => state,
            Err(error) => return reply.error(error),
        };
        let written = state.content(&*self.engine, ino.0).and_then(|content| {
            // Past the end this leaves a hole, which reads as zeros.
            content.file.seek(SeekFrom::Start(offset))?;
            content.file.write_all(data)?;
            content.modified = SystemTime::now();
            content.unsaved = true;
            u32::try_from(data.len()).map_err(|_| Errno::EFBIG)
        });
        answer!(reply, written, |n| reply.written(n));
    }

    fn flush(&self, _: &Request, ino: INodeNo, _: FileHandle, _: LockOwner, reply: ReplyEmpty) {
        let saved = self.state().save(&*self.engine, ino.0);
        answer!(reply, saved, |()| reply.ok());
    }

    fn fsync(&self, _: &Request, ino: INodeNo, _: FileHandle, _: bool, reply: ReplyEmpty) {
        let saved = self.state().save(&*self.engine, ino.0);
        answer!(reply, saved, |()| reply.ok());
    }

    fn release(
        &self,
        _: &Request,
        ino: INodeNo,
        _: FileHandle,
        _: OpenFlags,
        _: Option<LockOwner>,
        _: bool,
        reply: ReplyEmpty,
    ) {
        let mut state = self.state();
        // Memory-mapped writes can come after the last flush.
        let saved = state.save(&*self.engine, ino.0);
        if let Ok(node) = state.node(ino.0) {
            node.open = node.open.saturating_sub(1);
            if node.open == 0 && saved.is_ok() {
                node.content = None;
                if node.path.is_none() {
                    state.nodes.remove(&ino.0);
                }
            }
        }
        answer!(reply, saved, |()| reply.ok());
    }

    fn opendir(&self, _: &Request, ino: INodeNo, _: OpenFlags, reply: ReplyOpen) {
        answer!(reply, self.list(ino), |handle| {
            reply.opened(FileHandle(handle), FopenFlags::empty());
        });
    }

    fn readdir(
        &self,
        _: &Request,
        _: INodeNo,
        handle: FileHandle,
        offset: u64,
        mut reply: ReplyDirectory,
    ) {
        let state = self.state();
        let Some(entries) = state.folders.get(&handle.0) else {
            return reply.error(Errno::EBADF);
        };
        let skip = usize::try_from(offset).unwrap_or(usize::MAX);
        for ((number, kind, name), next) in entries.iter().zip(1..).skip(skip) {
            if reply.add(INodeNo(*number), next, *kind, name) {
                break;
            }
        }
        reply.ok();
    }

    fn releasedir(
        &self,
        _: &Request,
        _: INodeNo,
        handle: FileHandle,
        _: OpenFlags,
        reply: ReplyEmpty,
    ) {
        self.state().folders.remove(&handle.0);
        reply.ok();
    }
}
