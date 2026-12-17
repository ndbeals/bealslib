//! Version math for `beals semver`.

use std::cmp::Ordering;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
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
    Version::parse(bare).with_context(|| format!("{text:?} is not a version (want major.minor.patch)"))
}

/// The next version: the chosen part goes up, the lower parts, pre-release and build clear.
#[must_use]
pub fn bump(version: &Version, part: Part) -> Version {
    let (major, minor, patch) = (version.major, version.minor, version.patch);
    let (major, minor, patch) = match part {
        Part::Major => (major + 1, 0, 0),
        Part::Minor => (major, minor + 1, 0),
        Part::Patch => (major, minor, patch + 1),
    };
    Version {
        major,
        minor,
        patch,
        pre: Prerelease::EMPTY,
        build: BuildMetadata::EMPTY,
    }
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
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let doc = text.parse().with_context(|| format!("parsing {}", path.display()))?;
    Ok((doc, path.display().to_string()))
}

fn version_item(doc: &mut DocumentMut) -> Option<&mut Item> {
    doc.get_mut("workspace")?.get_mut("package")?.get_mut("version")
}

/// The version in `<dir>/Cargo.toml`'s `[workspace.package]`.
///
/// # Errors
/// If the file, the table or the key is missing, or the value is not a version.
pub fn read_version(dir: &Path) -> Result<Version> {
    let (mut doc, path) = manifest(dir)?;
    let text = version_item(&mut doc)
        .and_then(|item| item.as_str())
        .ok_or_else(|| anyhow!("{path}: no {KEY}"))?;
    parse(text).with_context(|| format!("{path}: {KEY}"))
}

/// Sets the version in `<dir>/Cargo.toml`'s `[workspace.package]`, keeping comments and layout.
///
/// # Errors
/// If the file, the table or the key is missing, or the file cannot be written.
pub fn write_version(dir: &Path, version: &Version) -> Result<()> {
    let (mut doc, path) = manifest(dir)?;
    let item = version_item(&mut doc).ok_or_else(|| anyhow!("{path}: no {KEY}"))?;
    // Replacing the value would drop the comment after it, so carry its decor over.
    let decor = item.as_value().map(|v| v.decor().clone()).unwrap_or_default();
    let mut new = Value::from(version.to_string());
    *new.decor_mut() = decor;
    *item = Item::Value(new);
    std::fs::write(&path, doc.to_string()).with_context(|| format!("writing {path}"))
}
