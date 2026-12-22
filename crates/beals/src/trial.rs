//! `beals try`: runs any command on an overlay of the project, then lists what it changed and, once
//! approved, writes that to the real files.

use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::io::{self, ErrorKind, Seek, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail, ensure};
use beals_overlay::mount::Mount;
use beals_overlay::{Engine, Kind, SandfsEngine, copy_out};
use tempfile::TempDir;

use crate::git;

/// Set for git's own hooks, for one: they would send the command's git to the real repository.
const GIT_VARS: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
];

/// What a command did to a project, none of it real until [`Trial::apply`].
#[derive(Debug)]
pub struct Trial {
    pub status: ExitStatus,
    /// Sorted by path.
    pub changes: Vec<Change>,
    /// How many changed files are left out of `changes` because git ignores them.
    pub ignored: usize,
    /// A program the command started still runs; what it does from now on is lost.
    pub still_used: bool,
    engine: Arc<SandfsEngine>,
    root: PathBuf,
    started: SystemTime,
    /// Folders the command removed, or put a file in the place of.
    removed_folders: BTreeSet<String>,
}

/// The mounted overlay.
struct Overlay {
    mount: Mount,
    at: PathBuf,
    /// Removed after `mount` is gone.
    _temp: TempDir,
}

impl Overlay {
    fn mount(engine: &Arc<SandfsEngine>, root: &Path) -> Result<Overlay> {
        let temp = tempfile::tempdir()?;
        // Named like the project, for programs that look at it.
        let at = temp
            .path()
            .join(root.file_name().unwrap_or("project".as_ref()));
        fs::create_dir(&at)?;
        let mount = Mount::new(Arc::clone(engine) as Arc<dyn Engine>, &at)
            .context("mounting the overlay (it needs FUSE: /dev/fuse and fusermount3)")?;
        Ok(Overlay {
            mount,
            at,
            _temp: temp,
        })
    }

    /// `program`, to run in the folder `dir` of the overlay.
    fn command(&self, program: &str, dir: &Path) -> Command {
        let dir = self.at.join(dir);
        let mut command = Command::new(program);
        command.current_dir(&dir).env("PWD", &dir);
        for var in GIT_VARS {
            command.env_remove(var);
        }
        // Maintenance would go on in the background, and its repacking be caught halfway.
        let count = std::env::var("GIT_CONFIG_COUNT").ok();
        let count: usize = count.and_then(|count| count.parse().ok()).unwrap_or(0);
        command
            .env("GIT_CONFIG_COUNT", (count + 1).to_string())
            .env(format!("GIT_CONFIG_KEY_{count}"), "maintenance.auto")
            .env(format!("GIT_CONFIG_VALUE_{count}"), "false");
        command
    }

    /// True if a program still uses it.
    fn unmount(self) -> Result<bool> {
        match self.mount.unmount() {
            Err(e) if e.kind() == ErrorKind::ResourceBusy => Ok(true),
            unmounted => unmounted.map(|()| false).context("unmounting the overlay"),
        }
    }
}

#[derive(Debug)]
pub struct Change {
    /// Relative to the top of the project.
    pub path: String,
    pub before: Option<File>,
    pub after: Option<File>,
}

#[derive(Debug)]
pub struct File {
    pub size: u64,
    pub link: bool,
    pub executable: bool,
    modified: SystemTime,
}

impl Change {
    /// Part of git's own data, such as a commit.
    #[must_use]
    pub fn in_git(&self) -> bool {
        self.path.split('/').any(|part| part == ".git")
    }

    /// Git's data goes in the order git writes it: nothing names an object that is not there yet.
    fn order(&self) -> u8 {
        match self.path.strip_prefix(".git/") {
            None => 0,
            Some(path) if path.starts_with("objects/") => 1,
            Some(path)
                if !(path.starts_with("refs/") || path == "packed-refs" || path == "HEAD") =>
            {
                2
            }
            Some(_) => 3,
        }
    }
}

impl Trial {
    /// Runs `command` in `dir`, on an overlay of the git repository around it, or of `dir` if there is
    /// none.
    ///
    /// # Errors
    ///
    /// Fails if the overlay cannot be mounted, the command cannot be started, or the git data is
    /// outside the project, where the command would really change it.
    pub fn run(dir: &Path, command: &[String]) -> Result<Trial> {
        let (program, args) = command.split_first().context("no command given")?;
        let dir = fs::canonicalize(dir).with_context(|| dir.display().to_string())?;
        let root = gix::discover(&dir)
            .ok()
            .and_then(|repo| fs::canonicalize(repo.workdir()?).ok())
            .filter(|root| dir.starts_with(root))
            .unwrap_or_else(|| dir.clone());
        let repository = fs::symlink_metadata(root.join(".git"));
        ensure!(
            repository.as_ref().map_or(true, fs::Metadata::is_dir),
            "{}: its git data is elsewhere, as in a linked worktree, so a commit would be real",
            root.display()
        );

        let started = SystemTime::now();
        let mut engine = SandfsEngine::new(&root)?;
        // What git ignores is mostly build output: too much for memory, however small each file is.
        if repository.is_ok() {
            let mut ignored = git::ignores(&root)?;
            engine = engine.keep_in_memory(move |path| {
                let path = path.trim_start_matches('/');
                path.starts_with(".git/") || !ignored(path)
            });
        }
        let engine = Arc::new(engine);
        let overlay = Overlay::mount(&engine, &root)?;
        let status = overlay
            .command(program, dir.strip_prefix(&root)?)
            .args(args)
            .status()
            .with_context(|| format!("starting {program}"))?;
        // Before looking at the changes: it waits a few seconds for programs left running.
        let still_used = overlay.unmount()?;

        let changed: Vec<_> = engine
            .changes()?
            .into_iter()
            .map(|change| change.path.trim_start_matches('/').to_owned())
            .collect();
        let ignored = if repository.is_ok() {
            let overlay = Overlay::mount(&engine, &root)?;
            let ignored = ignored(overlay.command("git", Path::new("")), &changed)?;
            overlay.unmount()?;
            ignored
        } else {
            BTreeSet::new()
        };

        let mut trial = Trial {
            status,
            changes: Vec::new(),
            ignored: ignored.len(),
            still_used,
            engine: Arc::clone(&engine),
            root,
            started,
            removed_folders: BTreeSet::new(),
        };
        for path in changed.into_iter().filter(|path| !ignored.contains(path)) {
            let after = after(&*engine, &path).with_context(|| path.clone())?;
            if after.is_none() {
                let above = Path::new(&path)
                    .ancestors()
                    .skip(1)
                    .filter_map(Path::to_str);
                for folder in above.take_while(|folder| !folder.is_empty()) {
                    if !engine
                        .stat(&format!("/{folder}"))
                        .is_ok_and(|s| s.kind == Kind::Folder)
                    {
                        trial.removed_folders.insert(folder.to_owned());
                    }
                }
            }
            let real = trial.root.join(&path);
            if after.is_some() && fs::symlink_metadata(&real).is_ok_and(|meta| meta.is_dir()) {
                trial.removed_folders.insert(path.clone());
            }
            let before = before(&real).with_context(|| path.clone())?;
            // Made and removed again by a program that still runs.
            if before.is_none() && after.is_none() {
                continue;
            }
            trial.changes.push(Change {
                path,
                before,
                after,
            });
        }
        Ok(trial)
    }

    /// What the file held before and holds now. Read when asked for: a change can be of any size.
    ///
    /// # Errors
    ///
    /// Fails if it cannot be read.
    pub fn contents(&self, change: &Change) -> Result<[Option<Vec<u8>>; 2]> {
        let real = self.root.join(&change.path);
        let before = match &change.before {
            Some(file) if file.link => {
                Some(fs::read_link(real)?.into_os_string().into_encoded_bytes())
            }
            Some(_) => Some(fs::read(real)?),
            None => None,
        };
        let path = format!("/{}", change.path);
        let after = match &change.after {
            Some(file) if file.link => Some(self.engine.read_link(&path)?.into_bytes()),
            Some(_) => Some(self.engine.read(&path, 0, u64::MAX)?),
            None => None,
        };
        Ok([before, after])
    }

    /// Writes the changes to the real files.
    ///
    /// # Errors
    ///
    /// Fails before writing anything if one of the files changed since the command started. A write
    /// that fails after that leaves the ones before it in place.
    pub fn apply(&self) -> Result<()> {
        for change in &self.changes {
            self.ensure_unchanged(change)?;
        }
        let (mut writes, deletes): (Vec<_>, Vec<_>) =
            self.changes.iter().partition(|c| c.after.is_some());
        writes.sort_by_key(|change| change.order());
        // Where a file became a folder or the reverse, the old one has to make room first.
        let written: BTreeSet<_> = writes.iter().map(|c| Path::new(&c.path)).collect();
        let (first, last): (Vec<_>, Vec<_>) = deletes.into_iter().partition(|c| {
            let path = Path::new(&c.path);
            path.ancestors().any(|above| written.contains(above))
                || written.iter().any(|written| written.starts_with(path))
        });
        self.delete(&first)?;
        for change in writes {
            if let Some(file) = &change.after {
                self.write(&change.path, file)
                    .with_context(|| change.path.clone())?;
            }
        }
        self.delete(&last)
    }

    fn ensure_unchanged(&self, change: &Change) -> Result<()> {
        let path = self.root.join(&change.path);
        let same = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => self.removed_folders.contains(&change.path),
            // The time of the last change of any kind, which programs cannot set back.
            Ok(meta) => {
                let changed = Duration::new(
                    meta.ctime().try_into().unwrap_or(0),
                    meta.ctime_nsec().try_into().unwrap_or(0),
                );
                change.before.is_some() && SystemTime::UNIX_EPOCH + changed < self.started
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                change.before.is_none()
            }
            Err(e) => return Err(e).with_context(|| change.path.clone()),
        };
        if !same {
            bail!(
                "{} changed while the command ran or since; nothing written",
                change.path
            );
        }
        Ok(())
    }

    fn write(&self, path: &str, file: &File) -> Result<()> {
        let from = format!("/{path}");
        let path = self.root.join(path);
        let folder = path.parent().context("no folder")?;
        fs::create_dir_all(folder)?;
        // Written beside it and moved over it, so the file is never half there.
        let mut new = tempfile::Builder::new();
        new.prefix(".beals-try-");
        if file.link {
            let target = &self.engine.read_link(&from)?;
            new.make_in(folder, |at| symlink(target, at))?
                .persist(&path)?;
            return Ok(());
        }
        // As for any new file: the user's umask takes its part.
        let mut new = new
            .permissions(Permissions::from_mode(0o666))
            .tempfile_in(folder)?;
        let old = fs::symlink_metadata(&path)
            .ok()
            .filter(fs::Metadata::is_file);
        let mode = old.map_or(new.as_file().metadata()?.mode(), |old| old.mode());
        let mode = if file.executable {
            mode | (mode & 0o444) >> 2
        } else {
            mode & !0o111
        };
        copy_out(&*self.engine, &from, &mut new)?;
        new.as_file()
            .set_permissions(Permissions::from_mode(mode & 0o7777))?;
        new.as_file().set_modified(file.modified)?;
        new.persist(&path)?;
        Ok(())
    }

    fn delete(&self, changes: &[&Change]) -> Result<()> {
        for change in changes {
            fs::remove_file(self.root.join(&change.path)).with_context(|| change.path.clone())?;
        }
        // Deepest first. One that still holds something, such as ignored files, stays.
        for folder in self.removed_folders.iter().rev() {
            let _ = fs::remove_dir(self.root.join(folder));
        }
        Ok(())
    }
}

/// Those of `paths` that git ignores. `git` runs in the overlay, where the command may have changed
/// what is ignored.
fn ignored(mut git: Command, paths: &[String]) -> Result<BTreeSet<String>> {
    let mut input = tempfile::tempfile()?;
    for path in paths {
        write!(input, "{path}\0")?;
    }
    input.rewind()?;
    let out = git
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(input)
        .stderr(Stdio::null())
        .output()
        .context("starting git")?;
    // If git cannot tell, everything is shown.
    let names = String::from_utf8(out.stdout)?;
    Ok(names.split_terminator('\0').map(str::to_owned).collect())
}

fn after(engine: &impl Engine, path: &str) -> io::Result<Option<File>> {
    let path = format!("/{path}");
    let stat = match engine.stat(&path) {
        Ok(stat) if stat.kind != Kind::Folder => stat,
        Err(e) if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Err(e);
        }
        _ => return Ok(None),
    };
    Ok(Some(File {
        size: stat.size,
        link: stat.kind == Kind::Link,
        executable: stat.executable,
        modified: stat.modified,
    }))
}

fn before(path: &Path) -> io::Result<Option<File>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_dir() => meta,
        Err(e) if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Err(e);
        }
        _ => return Ok(None),
    };
    let link = meta.is_symlink();
    Ok(Some(File {
        size: meta.len(),
        link,
        executable: !link && meta.mode() & 0o111 != 0,
        modified: meta.modified()?,
    }))
}
