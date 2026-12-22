//! Repository helpers, in process (no `git` binary needed).

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use gix::bstr::{BStr, BString, ByteSlice, ByteVec};
use gix::diff::blob::unified_diff::{ConsumeHunk, ContextSize, DiffLineKind, HunkHeader};
use gix::diff::blob::{Algorithm, InternedInput, UnifiedDiff, diff_with_slider_heuristics};
use gix::index::entry::{Flags, Mode, Stage};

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

/// Says whether git ignores a file, given its path from the top of the repository at `root`. Only the
/// rules on disk now count, and a file whose rules cannot be read counts as ignored.
///
/// # Errors
///
/// Fails if the repository, its index or its global rules cannot be read.
pub fn ignores(root: &Path) -> Result<impl FnMut(&str) -> bool + Send + 'static> {
    let repo = gix::open(root).context("opening the git repository")?;
    let index = repo.index_or_empty().context("reading the git index")?;
    let rules = gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped;
    let mut stack = repo
        .excludes(&index, None, rules)
        .context("reading git's ignore rules")?
        .detach();
    Ok(move |path: &str| {
        let found = stack.at_path(Path::new(path), None, &repo.objects);
        found.map_or(true, |found| found.is_excluded())
    })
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
