//! Reads from repositories, in process (no `git` binary needed). What writes to one runs `git`, for its
//! hooks and signing.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use gix::bstr::{BStr, BString, ByteSlice, ByteVec};
use gix::diff::blob::unified_diff::{ConsumeHunk, ContextSize, DiffLineKind, HunkHeader};
use gix::diff::blob::{Algorithm, InternedInput, UnifiedDiff, diff_with_slider_heuristics};
use gix::index::entry::{Flags, Mode, Stage};

fn open(dir: &Path) -> Result<gix::Repository> {
    gix::discover(dir).with_context(|| format!("{}: opening the git repository", dir.display()))
}

/// The id of the commit checked out in `dir`.
pub(crate) fn head(dir: &Path) -> Result<String> {
    let repo = open(dir)?;
    let id = repo.head_id().context("reading HEAD")?;
    Ok(id.to_string())
}

/// The full name of the branch checked out in `dir`, or None for a detached HEAD.
pub(crate) fn branch(dir: &Path) -> Result<Option<String>> {
    let name = open(dir)?.head_name().context("reading HEAD")?;
    Ok(name.map(|name| name.as_bstr().to_string()))
}

/// The folder `dir` inside its work tree, as git names it: empty for the root, else ending in '/'.
pub(crate) fn prefix(dir: &Path) -> Result<String> {
    let repo = open(dir)?;
    Ok(relative_to(work_tree(&repo)?, dir, "")?.to_string())
}

fn work_tree(repo: &gix::Repository) -> Result<&Path> {
    repo.workdir().context("the repository has no work tree")
}

/// True if nothing is uncommitted in the work tree `dir` is in; untracked files count.
pub(crate) fn is_clean(dir: &Path) -> Result<bool> {
    let repo = open(dir)?;
    work_tree(&repo)?;
    let mut changes = repo
        .status(gix::progress::Discard)
        .context("preparing git status")?
        .untracked_files(gix::status::UntrackedFiles::Files)
        .into_iter(None)
        .context("starting git status")?;
    match changes.next() {
        None => Ok(true),
        Some(change) => change.map(|_| false).context("reading git status"),
    }
}

pub(crate) fn has_tag(dir: &Path, tag: &str) -> Result<bool> {
    let repo = open(dir)?;
    let found = repo
        .try_find_reference(format!("refs/tags/{tag}").as_str())
        .with_context(|| format!("looking for the tag {tag}"))?;
    Ok(found.is_some())
}

/// The names of the tags, with the commit each leads to; a tag of anything else is left out.
pub(crate) fn tags(dir: &Path) -> Result<Vec<(String, String)>> {
    let repo = open(dir)?;
    let refs = repo.references().context("reading the tags")?;
    let mut tags = Vec::new();
    for tag in refs.tags().context("reading the tags")? {
        let mut tag = tag.context("reading a tag")?;
        let name = tag.name().shorten().to_string();
        if let Ok(commit) = tag.peel_to_commit() {
            tags.push((name, commit.id.to_string()));
        }
    }
    Ok(tags)
}

/// True if HEAD is the commit `id` or comes after it.
pub(crate) fn head_contains(dir: &Path, id: &str) -> Result<bool> {
    let repo = open(dir)?;
    let head = repo.head_id().context("reading HEAD")?;
    repo.is_ancestor(object_id(id)?, head)
        .context("reading the history")
}

fn object_id(id: &str) -> Result<gix::ObjectId> {
    gix::ObjectId::from_hex(id.as_bytes()).with_context(|| format!("{id} is not a git id"))
}

/// True if git tracks the file `name` in `dir`.
pub(crate) fn is_tracked(dir: &Path, name: &str) -> Result<bool> {
    let repo = open(dir)?;
    let rel = relative_to(work_tree(&repo)?, dir, name)?;
    let index = repo.index_or_empty().context("reading the git index")?;
    Ok(index.entry_by_path(rel.as_ref()).is_some())
}

/// True if git ignores the file `name` in `dir`; it never ignores a tracked one.
pub(crate) fn is_ignored(dir: &Path, name: &str) -> Result<bool> {
    if is_tracked(dir, name)? {
        return Ok(false);
    }
    let repo = open(dir)?;
    let rel = relative_to(work_tree(&repo)?, dir, name)?;
    let index = repo.index_or_empty().context("reading the git index")?;
    let mut rules = repo
        .excludes(&index, None, Default::default())
        .context("reading the ignore rules")?;
    let at = rules
        .at_entry(rel.as_bstr(), Some(Mode::FILE))
        .with_context(|| format!("{name}: checking the ignore rules"))?;
    Ok(at.is_excluded())
}

/// The files that differ between two commits, sorted; a renamed one under its new name.
pub(crate) fn changed_files(dir: &Path, from: &str, to: &str) -> Result<Vec<String>> {
    let repo = open(dir)?;
    let tree = |id: &str| -> Result<gix::Tree<'_>> {
        let commit = repo
            .find_commit(object_id(id)?)
            .with_context(|| format!("reading the commit {id}"))?;
        commit.tree().context("reading a commit's files")
    };
    let mut files: Vec<String> = repo
        .diff_tree_to_tree(&tree(from)?, &tree(to)?, None)
        .context("comparing two commits")?
        .iter()
        .filter(|change| !change.entry_mode().is_tree())
        .map(|change| change.location().to_string())
        .collect();
    files.sort();
    Ok(files)
}

/// True if `dir` is inside a git work tree (not inside its `.git` folder).
#[must_use]
pub fn is_work_tree(dir: &Path) -> bool {
    let Ok(repo) = gix::discover(dir) else {
        return false;
    };
    let (Some(work), Ok(dir)) = (repo.workdir(), std::fs::canonicalize(dir)) else {
        return false;
    };
    let git_dir = std::fs::canonicalize(repo.git_dir()).ok();
    std::fs::canonicalize(work).is_ok_and(|work| dir.starts_with(work))
        && !git_dir.is_some_and(|git_dir| dir.starts_with(git_dir))
}

/// `user.name` from git's config as seen from `dir` (or from the global files only, if `dir` is not
/// in a repository or does not exist yet); empty if unset.
#[must_use]
pub fn user_name(dir: &Path) -> String {
    let from_repo = dir
        .is_dir()
        .then(|| gix::discover(dir).ok())
        .flatten()
        .and_then(|repo| {
            repo.config_snapshot()
                .string("user.name")
                .map(|v| v.to_string())
        });
    // As git does, this follows a plain [include] outside a repository, but no includeIf "gitdir:".
    from_repo
        .or_else(|| {
            gix::config::File::from_globals()
                .ok()
                .and_then(|file| file.string("user.name").map(|v| v.to_string()))
        })
        .map_or_default(|name| name.trim().to_owned())
}

/// True only if git can bring back the file at `path` (relative to `dir`) exactly as it is now.
///
/// # Errors
///
/// Fails if the repository cannot be opened or its status cannot be read.
pub fn can_restore(dir: &Path, path: &str) -> Result<bool> {
    let repo = gix::discover(dir).with_context(|| format!("{path}: opening the git repository"))?;
    let Some(work) = repo.workdir() else {
        return Ok(false);
    };
    let rel = relative_to(work, dir, path)?;
    // Empty status is not proof: it also covers assume-unchanged and skip-worktree files, submodule
    // contents and another spelling of the name. So the index must hold this exact path as a plain
    // file at stage 0, and nothing else under that name.
    let index = repo
        .index_or_empty()
        .with_context(|| format!("{path}: reading the git index"))?;
    let name: &BStr = rel.as_ref();
    let Some(entry) = index.entry_by_path_and_stage(name, Stage::Unconflicted) else {
        return Ok(false);
    };
    let mut under = rel.clone();
    under.push(b'/');
    let tracked = matches!(entry.mode, Mode::FILE | Mode::FILE_EXECUTABLE)
        && !entry
            .flags
            .intersects(Flags::ASSUME_VALID | Flags::SKIP_WORKTREE | Flags::INTENT_TO_ADD)
        && [Stage::Base, Stage::Ours, Stage::Theirs]
            .iter()
            .all(|stage| index.entry_by_path_and_stage(name, *stage).is_none())
        && index
            .prefixed_entries(under.as_ref())
            .is_none_or(<[_]>::is_empty);
    if !tracked {
        return Ok(false);
    }
    // Any change against HEAD, the index or the work tree makes the path show up here.
    let mut literal = BString::from(":(literal)");
    literal.push_str(&rel);
    let mut status = repo
        .status(gix::progress::Discard)
        .with_context(|| format!("{path}: preparing git status"))?
        .into_iter([literal])
        .with_context(|| format!("{path}: starting git status"))?;
    match status.next() {
        None => Ok(true),
        Some(Ok(_)) => Ok(false),
        Some(Err(err)) => Err(err).with_context(|| format!("{path}: reading git status")),
    }
}

/// The spelling the index tracks `path` (relative to `dir`) under, if it differs from `path` only in
/// case: on a case-insensitive disk that is the same file, which [`can_restore`] does not see.
///
/// # Errors
///
/// Fails if the repository cannot be opened or its index cannot be read.
pub fn tracked_as(dir: &Path, path: &str) -> Result<Option<String>> {
    let repo = gix::discover(dir).with_context(|| format!("{path}: opening the git repository"))?;
    let Some(work) = repo.workdir() else {
        return Ok(None);
    };
    let rel = relative_to(work, dir, path)?;
    let index = repo
        .index_or_empty()
        .with_context(|| format!("{path}: reading the git index"))?;
    let mut other = None;
    for entry in index.entries() {
        let name = entry.path(&index);
        if !name.eq_ignore_ascii_case(&rel) {
            continue;
        }
        // Tracked in this exact spelling too (a repository made on Linux): not a respelling.
        if name == rel {
            return Ok(None);
        }
        other.get_or_insert_with(|| name.to_string());
    }
    Ok(other)
}

/// `path` as git names it: relative to the work tree, '/' separated, given `dir` inside it.
fn relative_to(work: &Path, dir: &Path, path: &str) -> Result<BString> {
    // Both sides canonical, so a verbatim (\\?\) or short-name spelling of one cannot hide the other.
    let work = std::fs::canonicalize(work)?;
    let dir = std::fs::canonicalize(dir)?;
    let sub: PathBuf = dir
        .strip_prefix(&work)
        .with_context(|| format!("{} is not inside {}", dir.display(), work.display()))?
        .to_owned();
    let sub = gix::path::into_bstr(sub).context("the folder's name is not valid Unicode")?;
    let mut rel = gix::path::to_unix_separators_on_windows(sub).into_owned();
    if !rel.is_empty() {
        rel.push(b'/');
    }
    rel.push_str(path);
    Ok(rel)
}

/// Unified diff of `path` from `old` to `new` (None: no file), in git's `diff` format with the two
/// names in `sides` as the prefixes, where git has `a` and `b`.
///
/// # Errors
///
/// Fails if the diff cannot be rendered.
pub fn diff(
    path: &str,
    sides: (&str, &str),
    old: Option<&[u8]>,
    new: Option<&[u8]>,
) -> Result<String> {
    let short = |data: Option<&[u8]>| -> Result<String> {
        let Some(data) = data else {
            return Ok("0000000".to_owned());
        };
        let id = gix::objs::compute_hash(gix::hash::Kind::Sha1, gix::objs::Kind::Blob, data)
            .context("hashing a file")?;
        Ok(id.to_hex_with_len(7).to_string())
    };
    let name = |side: &str, data: Option<&[u8]>| match data {
        Some(_) => format!("{side}/{path}"),
        None => "/dev/null".to_owned(),
    };
    let mut out = format!("diff --git {}/{path} {}/{path}\n", sides.0, sides.1);
    let index = format!("index {}..{}", short(old)?, short(new)?);
    let _ = match (old, new) {
        (None, _) => writeln!(out, "new file mode 100644\n{index}"),
        (_, None) => writeln!(out, "deleted file mode 100644\n{index}"),
        _ => writeln!(out, "{index} 100644"),
    };
    let (from, to) = (name(sides.0, old), name(sides.1, new));
    let (old, new) = (old.unwrap_or_default(), new.unwrap_or_default());
    if old.contains(&0) || new.contains(&0) {
        let _ = writeln!(out, "Binary files {from} and {to} differ");
        return Ok(out);
    }
    // An empty file that comes or goes has no lines to show; git then leaves the names out too.
    if old != new {
        let _ = writeln!(out, "--- {from}\n+++ {to}");
        out += &hunks(old, new)?;
    }
    Ok(out)
}

fn hunks(old: &[u8], new: &[u8]) -> Result<String> {
    let input = InternedInput::new(old, new);
    let diff = diff_with_slider_heuristics(Algorithm::Myers, &input);
    let hunks = UnifiedDiff::new(
        &diff,
        &input,
        Hunks(String::new()),
        ContextSize::symmetrical(3),
    )
    .consume()
    .context("rendering the diff")?;
    Ok(hunks)
}

/// Renders hunks the way `git diff` does, including the missing-final-newline marker.
struct Hunks(String);

impl ConsumeHunk for Hunks {
    type Out = String;

    fn consume_hunk(
        &mut self,
        header: HunkHeader,
        lines: &[(DiffLineKind, &[u8])],
    ) -> io::Result<()> {
        // A range of one line is written without its length; an empty one points at the line before.
        let range = |start: u32, len: u32| match len {
            1 => start.to_string(),
            0 => format!("{},0", start.saturating_sub(1)),
            _ => format!("{start},{len}"),
        };
        let _ = writeln!(
            self.0,
            "@@ -{} +{} @@",
            range(header.before_hunk_start, header.before_hunk_len),
            range(header.after_hunk_start, header.after_hunk_len)
        );
        for (kind, line) in lines {
            self.0.push(match kind {
                DiffLineKind::Context => ' ',
                DiffLineKind::Add => '+',
                DiffLineKind::Remove => '-',
            });
            self.0.push_str(&line.to_str_lossy());
            if !line.ends_with(b"\n") {
                self.0.push_str("\n\\ No newline at end of file\n");
            }
        }
        Ok(())
    }

    fn finish(self) -> String {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(["-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn answers_as_git_does() {
        let temp = tempfile::tempdir().unwrap();
        let top = temp.path();
        let sub = top.join("sub");
        std::fs::create_dir(&sub).unwrap();
        let write = |name: &str, text: &str| std::fs::write(top.join(name), text).unwrap();
        git(top, &["init", "-q"]);
        write(".gitignore", "*.lock\n!keep.lock\n");
        write("sub/tracked.lock", "1\n");
        write("old.txt", "one\ntwo\nthree\nfour\n");
        git(top, &["add", "-A"]);
        git(top, &["add", "-f", "sub/tracked.lock"]);
        git(top, &["commit", "-q", "-m", "one"]);
        git(top, &["tag", "-a", "v1.0.0", "-m", "annotated"]);
        let first = git(top, &["rev-parse", "HEAD"]);

        assert_eq!(head(&sub).unwrap(), first);
        assert_eq!(
            branch(&sub).unwrap().unwrap(),
            git(top, &["symbolic-ref", "HEAD"])
        );
        assert_eq!(prefix(&sub).unwrap(), "sub/");
        assert_eq!(prefix(top).unwrap(), "");
        assert_eq!(
            tags(top).unwrap(),
            [("v1.0.0".to_owned(), first.clone())],
            "an annotated tag leads to its commit"
        );
        assert!(has_tag(top, "v1.0.0").unwrap());
        assert!(!has_tag(top, "v1.0").unwrap());

        // The rules match a tracked file too, but git does not ignore it.
        assert!(is_tracked(&sub, "tracked.lock").unwrap());
        assert!(!is_ignored(&sub, "tracked.lock").unwrap());
        assert!(is_ignored(&sub, "new.lock").unwrap());
        assert!(!is_ignored(&sub, "keep.lock").unwrap());

        assert!(is_clean(&sub).unwrap());
        write("sub/new.lock", "");
        assert!(is_clean(top).unwrap(), "ignored");
        write("sub/new.txt", "");
        assert!(!is_clean(top).unwrap(), "untracked");
        git(top, &["add", "sub/new.txt"]);
        assert!(!is_clean(top).unwrap(), "staged");

        git(top, &["mv", "old.txt", "sub/moved.txt"]);
        git(top, &["commit", "-q", "-m", "two"]);
        let second = head(top).unwrap();
        assert_eq!(
            changed_files(top, &first, &second).unwrap(),
            ["sub/moved.txt", "sub/new.txt"]
        );
        assert!(head_contains(top, &first).unwrap());
        git(top, &["checkout", "-q", &first]);
        assert!(!head_contains(top, &second).unwrap());
        assert_eq!(branch(top).unwrap(), None, "detached");
        write("old.txt", "changed\n");
        assert!(!is_clean(top).unwrap(), "modified");
    }
}
