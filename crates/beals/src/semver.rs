//! Version math for `beals semver`.

use std::cmp::Ordering;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use semver::{BuildMetadata, Prerelease, Version};
use toml_edit::{DocumentMut, Item, Value};
use usage_rs::ValueEnum;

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

/// The text of `<dir>/Cargo.toml` and its parse.
fn manifest(dir: &Path) -> Result<(DocumentMut, String)> {
    let path = dir.join("Cargo.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let doc = text
        .parse()
        .with_context(|| format!("parsing {}", path.display()))?;
    Ok((doc, path.display().to_string()))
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
    let (mut doc, path) = manifest(dir)?;
    let item = version_item(&mut doc).ok_or_else(|| anyhow!("{path}: no {KEY}"))?;
    let text = item
        .as_str()
        .ok_or_else(|| anyhow!("{path}: {KEY} is not a string"))?;
    // Not `parse`: cargo rejects a leading `v`, so the manifest must too.
    Version::parse(text).with_context(|| format!("{path}: {KEY} {text:?} is not a version"))
}

/// Sets the version in `<dir>/Cargo.toml`'s `[workspace.package]`, keeping comments and layout.
///
/// # Errors
/// If the file, the table or the key is missing, or the file cannot be written.
pub fn write_version(dir: &Path, version: &Version) -> Result<()> {
    let (mut doc, path) = manifest(dir)?;
    let item = version_item(&mut doc).ok_or_else(|| anyhow!("{path}: no {KEY}"))?;
    // Replacing the value would drop the comment after it, so carry its decor over.
    let decor = item
        .as_value()
        .map(|v| v.decor().clone())
        .unwrap_or_default();
    let mut new = Value::from(version.to_string());
    *new.decor_mut() = decor;
    *item = Item::Value(new);
    std::fs::write(&path, doc.to_string()).with_context(|| format!("writing {path}"))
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
    let ignored = Command::new("git")
        .args(["check-ignore", "-q", LOCK])
        .current_dir(dir)
        .status()
        .is_ok_and(|status| status.success());
    if dir.join(LOCK).exists() && !ignored {
        run(dir, "git", &["add", "--", LOCK])?;
    }
    Ok(())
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
/// `main`, or an existing tag. With `dry_run` it stops after those checks.
///
/// # Errors
/// If a check fails, or a step after the version was written fails (the tree is then restored).
pub fn release(dir: &Path, part: Part, dry_run: bool) -> Result<Version> {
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
    if dry_run {
        return Ok(version);
    }
    let start = run(dir, "git", &["rev-parse", "HEAD"])?;
    write_version(dir, &version)?;
    // `--offline`: refreshing the workspace crates' own entries needs no registry.
    let commit = run(dir, "cargo", &["update", "--workspace", "--offline"]).and_then(|_| {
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
