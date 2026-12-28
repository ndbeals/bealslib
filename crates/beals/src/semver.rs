//! Version math for `beals semver`.

use std::cmp::Ordering;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail, ensure};
use beals_files::{Fs, Replaced};
use semver::{BuildMetadata, Prerelease, Version};
use tempfile::TempDir;
use toml_edit::{DocumentMut, Item, Value};
use usage_rs::ValueEnum;

use crate::engine::DISK;
use crate::git;
use crate::merge::Text;

/// Which part of a version `bump` increments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Part {
    Major,
    Minor,
    Patch,
}

/// Parses a version, accepting one leading `v` (tags carry it).
///
/// # Errors
/// If the text is not a full `major.minor.patch` version.
pub fn parse(text: &str) -> Result<Version> {
    let bare = text.strip_prefix('v').unwrap_or(text);
    Version::parse(bare)
        .with_context(|| format!("{text:?} is not a version (want major.minor.patch)"))
}

/// The next version: the chosen part goes up, the lower parts, pre-release and build clear.
///
/// # Errors
/// If the part is already at its maximum, so going up would overflow.
pub fn bump(version: &Version, part: Part) -> Result<Version> {
    let up = |n: u64| {
        n.checked_add(1)
            .with_context(|| format!("{version}: the {part:?} part is at its maximum"))
    };
    let (major, minor, patch) = match part {
        Part::Major => (up(version.major)?, 0, 0),
        Part::Minor => (version.major, up(version.minor)?, 0),
        Part::Patch => (version.major, version.minor, up(version.patch)?),
    };
    Ok(Version {
        major,
        minor,
        patch,
        pre: Prerelease::EMPTY,
        build: BuildMetadata::EMPTY,
    })
}

/// Orders two versions; build metadata does not count (semver spec).
#[must_use]
pub fn compare(a: &Version, b: &Version) -> Ordering {
    let strip = |v: &Version| Version {
        build: BuildMetadata::EMPTY,
        ..v.clone()
    };
    strip(a).cmp(&strip(b))
}

const KEY: &str = "[workspace.package] version";

/// The parse of `<dir>/Cargo.toml`, its text, its bytes and its path for messages.
fn manifest(fs: &impl Fs, dir: &Path) -> Result<(DocumentMut, Text, Vec<u8>, String)> {
    let file = dir.join("Cargo.toml");
    let path = file.display().to_string();
    let bytes = fs
        .read(&file)
        .with_context(|| format!("reading {path}"))?
        .ok_or_else(|| anyhow!("reading {path}: there is no such file"))?;
    let text = Text::decode(bytes.clone()).ok_or_else(|| anyhow!("{path} is not UTF-8"))?;
    let doc = text
        .body
        .parse()
        .with_context(|| format!("parsing {path}"))?;
    Ok((doc, text, bytes, path))
}

fn version_item(doc: &mut DocumentMut) -> Option<&mut Item> {
    doc.get_mut("workspace")?
        .get_mut("package")?
        .get_mut("version")
        // `get_mut` hands back a placeholder for a missing key; that must not count as found.
        .filter(|item| !item.is_none())
}

/// The version in `<dir>/Cargo.toml`'s `[workspace.package]`.
///
/// # Errors
/// If the file, the table or the key is missing, or the value is not a version.
pub fn read_version(dir: &Path) -> Result<Version> {
    let (mut doc, _, _, path) = manifest(&DISK, dir)?;
    let item = version_item(&mut doc).ok_or_else(|| anyhow!("{path}: no {KEY}"))?;
    let text = item
        .as_str()
        .ok_or_else(|| anyhow!("{path}: {KEY} is not a string"))?;
    // Not `parse`: cargo rejects a leading `v`, so the manifest must too.
    Version::parse(text).with_context(|| format!("{path}: {KEY} {text:?} is not a version"))
}

/// Sets the version in `<dir>/Cargo.toml`'s `[workspace.package]`, keeping comments, layout and line
/// endings.
///
/// # Errors
/// If the file, the table or the key is missing, or the file cannot be written.
pub fn write_version(fs: &impl Fs, dir: &Path, version: &Version) -> Result<()> {
    let (mut doc, old, seen, path) = manifest(fs, dir)?;
    let item = version_item(&mut doc).ok_or_else(|| anyhow!("{path}: no {KEY}"))?;
    // Replacing the value would drop the comment after it, so carry its decor over.
    let decor = item
        .as_value()
        .map(|v| v.decor().clone())
        .unwrap_or_default();
    let mut new = Value::from(version.to_string());
    *new.decor_mut() = decor;
    *item = Item::Value(new);
    let new = old.encode(&doc.to_string());
    let done = fs
        .replace(
            &dir.join("Cargo.toml"),
            Some(&seen),
            Some(new.as_ref()),
            false,
        )
        .with_context(|| format!("writing {path}"))?;
    ensure!(
        done == Replaced::Done,
        "{path} changed while beals was writing; nothing written"
    );
    Ok(())
}

/// [`output`] without the space around it.
pub(crate) fn run(dir: &Path, program: &str, args: &[&str]) -> Result<String> {
    Ok(output(dir, program, args)?.trim().to_owned())
}

/// Runs `program args` in `dir`; a non-zero exit becomes an error carrying its stderr.
pub(crate) fn output(dir: &Path, program: &str, args: &[&str]) -> Result<String> {
    let mut command = Command::new(program);
    command.args(args).current_dir(dir);
    checked(&mut command, &format!("{program} {}", args.join(" ")))
}

/// Makes a command go by its folder alone. Git sets these for an alias or a `rebase -x` in a linked
/// worktree, and they would lead the git commands of another worktree back to that one.
fn ignore_git_env(command: &mut Command) -> &mut Command {
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_PREFIX",
    ] {
        command.env_remove(name);
    }
    command
}

/// Runs `command`, named `shown` in messages; a non-zero exit becomes an error carrying its stderr.
pub(crate) fn checked(command: &mut Command, shown: &str) -> Result<String> {
    let out = ignore_git_env(command)
        .output()
        .with_context(|| format!("running {}", command.get_program().to_string_lossy()))?;
    if !out.status.success() {
        bail!("{shown}: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

const LOCK: &str = "Cargo.lock";

/// Stages the manifest and, unless git ignores it, the lockfile: nothing else.
fn stage(dir: &Path) -> Result<()> {
    let mut add = vec!["add", "--", "Cargo.toml"];
    if dir.join(LOCK).exists() && !git::is_ignored(dir, LOCK)? {
        add.push(LOCK);
    }
    run(dir, "git", &add).map(drop)
}

/// Moves HEAD back to `start` and puts the manifest and lockfile back as it has them. The tree
/// was clean, with nothing untracked, when `release` started, so this loses only the release's own
/// edits to those two files; a file a hook rewrote is left as it is.
fn restore(dir: &Path, start: &str) -> Result<()> {
    run(dir, "git", &["reset", "-q", start])?;
    let mut checkout = vec!["checkout", "-q", "HEAD", "--", "Cargo.toml"];
    if git::is_tracked(dir, LOCK)? {
        checkout.push(LOCK);
    }
    run_unhooked(dir, &checkout)?;
    // An untracked lockfile that is not ignored can only be the one `cargo update` just made.
    run(dir, "git", &["clean", "-fq", "--", LOCK])?;
    Ok(())
}

/// `error`, with a note if putting the tree back failed too (so the user knows to look).
fn restored(dir: &Path, start: &str, error: anyhow::Error) -> anyhow::Error {
    match restore(dir, start) {
        Ok(()) => error,
        Err(e) => anyhow!("{error:#}; restoring the tree also failed: {e:#}"),
    }
}

/// Fails if `origin`'s `main` has commits that HEAD lacks. The push would be refused, and a tagged
/// release can't be rebased onto them without moving its tag. Changes nothing, so it fetches nothing.
///
/// # Errors
/// Also if git cannot reach `origin`.
pub fn ensure_not_behind(dir: &Path) -> Result<()> {
    let line = run(dir, "git", &["ls-remote", "origin", "refs/heads/main"])?;
    // An `origin` without a `main` is not ahead.
    let Some(theirs) = line.split_whitespace().next() else {
        return Ok(());
    };
    // This also fails for a commit that was never fetched.
    let contains = ["merge-base", "--is-ancestor", theirs, "HEAD"];
    ensure!(
        run(dir, "git", &contains).is_ok(),
        "origin's main has commits that yours lacks; run `git pull --rebase=merges`, then release again"
    );
    Ok(())
}

/// Pushes `main` and the tag `v{version}` to `origin`: both, or neither.
///
/// # Errors
/// If git cannot push (no `origin`, no network, a rejected push). The local commit and tag stay.
pub fn push(dir: &Path, version: &Version) -> Result<()> {
    run(
        dir,
        "git",
        &["push", "--atomic", "origin", "main", &format!("v{version}")],
    )
    .map(drop)
}

/// Bumps the workspace version, commits it with the refreshed `Cargo.lock` and tags `vX.Y.Z`,
/// all locally. Refuses, writing nothing, on a dirty tree (untracked files too), any branch but
/// `main`, or an existing tag.
///
/// # Errors
/// If a check fails, or a step after the version was written fails (the tree is then restored).
pub fn release(dir: &Path, part: Part) -> Result<Version> {
    let version = bump(&read_version(dir)?, part)?;
    ensure_ready(dir, &version)?;
    let start = git::head(dir)?;
    let done = commit_release(dir, dir, &version)
        .and_then(|()| run(dir, "git", &["tag", &format!("v{version}")]));
    match done {
        Ok(_) => Ok(version),
        Err(e) => Err(restored(dir, &start, e)),
    }
}

/// Fails if anything is uncommitted.
pub(crate) fn ensure_clean(dir: &Path) -> Result<()> {
    if !git::is_clean(dir)? {
        bail!("uncommitted changes (untracked files count); commit or remove them first");
    }
    Ok(())
}

/// Fails unless the tree is clean, on `main`, and without the tag of `version`.
fn ensure_ready(dir: &Path, version: &Version) -> Result<()> {
    let tag = format!("v{version}");
    ensure_clean(dir)?;
    let branch = git::branch(dir)?.unwrap_or_default();
    let branch = branch.strip_prefix("refs/heads/").unwrap_or(&branch);
    if branch != "main" {
        bail!("on branch {branch:?}, not main");
    }
    if git::has_tag(dir, &tag)? {
        bail!("tag {tag} already exists");
    }
    Ok(())
}

/// Writes `version` in the work tree at `tree`, refreshes its `Cargo.lock` and commits both.
fn commit_release(dir: &Path, tree: &Path, version: &Version) -> Result<()> {
    write_version(&DISK, tree, version)?;
    let manifest = std::path::absolute(tree.join("Cargo.toml"))?;
    // Run from `dir` also for another tree, so the toolchain and cargo settings are the project's.
    // `--offline`: refreshing the workspace crates' own entries needs no registry.
    let update = ["update", "--workspace", "--offline", "--manifest-path"];
    run(dir, "cargo", &[&update[..], &[utf8(&manifest)?]].concat()).context(
        "if cargo's cache of the dependencies is empty, run `cargo fetch` once, then release again",
    )?;
    stage(tree)?;
    let message = format!("chore(release): v{version}");
    run(tree, "git", &["commit", "-q", "-m", &message]).map(drop)
}

fn utf8(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("{} is not valid Unicode", path.display()))
}

/// Git, for commands whose hooks a release does not run otherwise. hk's hooks are in git's config, where
/// `core.hooksPath` does not reach them.
fn unhooked() -> Command {
    let mut git = Command::new("git");
    git.args(["-c", "core.hooksPath=/dev/null"]).env("HK", "0");
    git
}

/// Runs `git args` in `dir` without hooks, as [`run`] does.
pub(crate) fn run_unhooked(dir: &Path, args: &[&str]) -> Result<String> {
    let shown = format!("git {}", args.join(" "));
    let out = checked(unhooked().args(args).current_dir(dir), &shown)?;
    Ok(out.trim().to_owned())
}

/// A release made in a throwaway worktree. Its commit is in the repository, but on no branch and
/// without a tag, so git drops it in time unless [`land`] uses it.
#[derive(Debug)]
pub struct Rehearsal {
    pub version: Version,
    /// What the commit changes, as a patch.
    pub diff: String,
    /// The files it changes.
    pub files: Vec<String>,
    start: String,
    commit: String,
}

/// A detached worktree of the repository at `dir` in a temporary folder, removed when dropped.
pub(crate) struct Worktree<'a> {
    dir: &'a Path,
    temp: TempDir,
}

impl Worktree<'_> {
    pub(crate) fn add(dir: &Path) -> Result<Worktree<'_>> {
        let temp = tempfile::tempdir().context("making a temporary folder")?;
        // Made first, so a half-made worktree is removed too.
        let tree = Worktree { dir, temp };
        let path = utf8(tree.temp.path())?;
        run_unhooked(dir, &["worktree", "add", "-q", "--detach", path, "HEAD"])?;
        Ok(tree)
    }

    pub(crate) fn path(&self) -> &Path {
        self.temp.path()
    }
}

impl Drop for Worktree<'_> {
    fn drop(&mut self) {
        // If this fails, the folder still goes, and `git worktree prune` clears the entry.
        if let Some(path) = self.temp.path().to_str() {
            let _ = run(self.dir, "git", &["worktree", "remove", "--force", path]);
        }
    }
}

/// Makes the release [`release`] would, commit hooks and signing included, in a throwaway worktree:
/// no file, branch or tag of the project changes.
///
/// # Errors
/// If `release` would fail. Also if a crate depends on a path outside the repository, which the
/// temporary folder does not have.
pub fn rehearse(dir: &Path, part: Part) -> Result<Rehearsal> {
    let version = bump(&read_version(dir)?, part)?;
    ensure_ready(dir, &version)?;
    let start = git::head(dir)?;
    let worktree = Worktree::add(dir)?;
    // `dir` can be a folder inside the repository.
    let prefix = git::prefix(dir)?;
    let tree = worktree.path().join(prefix);
    // An ignored lockfile is not checked out; without it cargo would pick every version anew.
    if dir.join(LOCK).exists() && !tree.join(LOCK).exists() {
        std::fs::copy(dir.join(LOCK), tree.join(LOCK)).context("copying Cargo.lock")?;
    }
    commit_release(dir, &tree, &version)?;
    let commit = git::head(&tree)?;
    try_tag(dir, &version, &commit)?;
    let plain = ["diff", "--no-color", "--no-ext-diff"];
    let sides = ["--src-prefix=a/", "--dst-prefix=b/"];
    let range = [start.as_str(), commit.as_str()];
    Ok(Rehearsal {
        diff: output(dir, "git", &[&plain[..], &sides, &range].concat())?,
        files: git::changed_files(dir, &start, &commit)?,
        version,
        start,
        commit,
    })
}

/// Checks that the release tag can be made, by preparing it and then calling it off. Worktrees share
/// their tags, so really making it, even for a moment, would show in the project.
fn try_tag(dir: &Path, version: &Version, commit: &str) -> Result<()> {
    let mut update = ignore_git_env(&mut unhooked())
        .args(["update-ref", "--stdin"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("running git")?;
    if let Some(mut stdin) = update.stdin.take() {
        // A git that stopped early says why below.
        let _ = write!(
            stdin,
            "start\ncreate refs/tags/v{version} {commit}\nprepare\nabort\n"
        );
    }
    let out = update.wait_with_output().context("running git")?;
    ensure!(
        out.status.success(),
        "git tag v{version}: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

/// Makes a rehearsed release real: moves `main` to its commit and tags it.
///
/// # Errors
/// If the project changed since the rehearsal, or git fails (the tree is then restored).
pub fn land(dir: &Path, rehearsal: &Rehearsal) -> Result<()> {
    let Rehearsal {
        version,
        start,
        commit,
        ..
    } = rehearsal;
    ensure_ready(dir, version)?;
    ensure!(
        git::head(dir)? == *start,
        "main moved since the release was shown; run it again"
    );
    // Its commit hooks ran in the rehearsal.
    let merge = ["merge", "-q", "--ff-only", commit];
    run_unhooked(dir, &merge)?;
    run(dir, "git", &["tag", &format!("v{version}")])
        .map(drop)
        .map_err(|e| restored(dir, start, e))
}

/// The workspace version and the newest release tag disagree, or there is no tag: the answer of
/// [`check_tag`] is no, as opposed to git or the manifest failing.
#[derive(Debug)]
pub struct TagDrift(String);

impl std::fmt::Display for TagDrift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TagDrift {}

/// Checks that the newest `vX.Y.Z` tag reachable from HEAD is the workspace version.
///
/// # Errors
/// [`TagDrift`] if there is no such tag or it differs from the manifest's version; otherwise if
/// the manifest cannot be read or git fails.
pub fn check_tag(dir: &Path) -> Result<Version> {
    let version = read_version(dir)?;
    let mut tags: Vec<_> = git::tags(dir)?
        .into_iter()
        .filter(|(name, _)| name.starts_with('v'))
        .filter_map(|(name, commit)| Some((parse(&name).ok()?, commit)))
        .filter(|(v, _)| v.pre.is_empty() && v.build.is_empty())
        .collect();
    // Newest first, so the history is read for as few tags as possible.
    tags.sort_by(|(a, _), (b, _)| compare(b, a));
    let mut newest = None;
    for (tag, commit) in tags {
        if git::head_contains(dir, &commit)? {
            newest = Some(tag);
            break;
        }
    }
    let Some(newest) = newest else {
        return Err(TagDrift("no vX.Y.Z tag is reachable from HEAD".to_owned()).into());
    };
    if compare(&version, &newest) != Ordering::Equal {
        let drift = format!(
            "Cargo.toml says {version} but the newest tag reachable from HEAD is v{newest}"
        );
        return Err(TagDrift(drift).into());
    }
    Ok(version)
}
