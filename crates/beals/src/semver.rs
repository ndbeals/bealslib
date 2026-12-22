//! Version math for `beals semver`.

use std::cmp::Ordering;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail, ensure};
use beals_files::{Fs, Replaced};
use semver::{BuildMetadata, Prerelease, Version};
use toml_edit::{DocumentMut, Item, Value};
use usage_rs::ValueEnum;

use crate::dry_run::DryRun;
use crate::engine::{DISK, Text};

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

/// Runs `program args` in `dir`; a non-zero exit becomes an error carrying its stderr.
fn run(dir: &Path, program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .with_context(|| format!("running {program}"))?;
    if !out.status.success() {
        bail!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

const LOCK: &str = "Cargo.lock";

/// Stages the manifest and, unless git ignores it, the lockfile: nothing else.
fn stage(dir: &Path) -> Result<()> {
    run(dir, "git", &["add", "--", "Cargo.toml"])?;
    let check = Command::new("git")
        .args(["check-ignore", "-q", LOCK])
        .current_dir(dir)
        .output()
        .context("running git")?;
    let ignored = is_ignored(check.status.code(), &String::from_utf8_lossy(&check.stderr))?;
    if dir.join(LOCK).exists() && !ignored {
        run(dir, "git", &["add", "--", LOCK])?;
    }
    Ok(())
}

/// Reads the exit of `git check-ignore -q`: 0 is ignored, 1 is not, and anything else (128 for an
/// error) is git failing, which must not pass as "not ignored".
fn is_ignored(code: Option<i32>, stderr: &str) -> Result<bool> {
    match code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => bail!(
            "git check-ignore {LOCK} failed ({code:?}): {}",
            stderr.trim()
        ),
    }
}

/// Moves HEAD back to `start` and puts the manifest and lockfile back as it has them. The tree
/// was clean, with nothing untracked, when `release` started, so this loses only the release's own
/// edits to those two files; a file a hook rewrote is left as it is.
fn restore(dir: &Path, start: &str) -> Result<()> {
    run(dir, "git", &["reset", "-q", start])?;
    run(dir, "git", &["checkout", "-q", "HEAD", "--", "Cargo.toml"])?;
    if !run(dir, "git", &["ls-files", "--", LOCK])?.is_empty() {
        run(dir, "git", &["checkout", "-q", "HEAD", "--", LOCK])?;
    }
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

/// Pushes `main` and the tag `v{version}` to `origin`.
///
/// # Errors
/// If git cannot push (no `origin`, no network, a rejected push). The local commit and tag stay.
pub fn push(dir: &Path, version: &Version) -> Result<()> {
    run(
        dir,
        "git",
        &["push", "origin", "main", &format!("v{version}")],
    )
    .map(drop)
}

/// Bumps the workspace version, commits it with the refreshed `Cargo.lock` and tags `vX.Y.Z`,
/// all locally. Refuses, writing nothing, on a dirty tree (untracked files too), any branch but
/// `main`, or an existing tag. With `dry` it writes the new version there
/// and stops: cargo, git and its hooks only see real files, so the lock file, commit and tag are
/// not tried.
///
/// # Errors
/// If a check fails, or a step after the version was written fails (the tree is then restored).
pub fn release(dir: &Path, part: Part, dry: Option<&DryRun>) -> Result<Version> {
    let version = bump(&read_version(dir)?, part)?;
    let tag = format!("v{version}");
    if !run(dir, "git", &["status", "--porcelain", "-uall"])?.is_empty() {
        bail!("uncommitted changes (untracked files count); commit or remove them first");
    }
    let branch = run(dir, "git", &["branch", "--show-current"])?;
    if branch != "main" {
        bail!("on branch {branch:?}, not main");
    }
    if run(dir, "git", &["tag", "--list", &tag])? == tag {
        bail!("tag {tag} already exists");
    }
    if let Some(dry) = dry {
        write_version(dry, dir, &version)?;
        return Ok(version);
    }
    let start = run(dir, "git", &["rev-parse", "HEAD"])?;
    write_version(&DISK, dir, &version)?;
    // `--offline`: refreshing the workspace crates' own entries needs no registry.
    let updated = run(dir, "cargo", &["update", "--workspace", "--offline"]).context(
        "if cargo's cache of the dependencies is empty, run `cargo fetch` once, then release again",
    );
    let commit = updated.and_then(|_| {
        stage(dir)?;
        run(
            dir,
            "git",
            &["commit", "-q", "-m", &format!("release {tag}")],
        )
    });
    if let Err(e) = commit {
        return Err(restored(dir, &start, e));
    }
    if let Err(e) = run(dir, "git", &["tag", &tag]) {
        return Err(restored(dir, &start, e));
    }
    Ok(version)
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
    let tags = run(
        dir,
        "git",
        &["tag", "--no-column", "--merged", "HEAD", "--list", "v*"],
    )?;
    let newest = tags
        .lines()
        .filter_map(|tag| parse(tag).ok())
        .filter(|v| v.pre.is_empty() && v.build.is_empty())
        .max_by(compare);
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

#[cfg(test)]
mod tests {
    use super::is_ignored;

    #[test]
    fn check_ignore_exit_codes() {
        assert!(is_ignored(Some(0), "").unwrap());
        assert!(!is_ignored(Some(1), "").unwrap());
        // 128 is git failing; it must not read as "not ignored".
        let e = is_ignored(Some(128), "fatal: bad config\n").unwrap_err();
        assert!(e.to_string().contains("fatal: bad config"), "{e}");
        assert!(is_ignored(None, "").is_err());
    }
}
