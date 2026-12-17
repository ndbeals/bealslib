//! Version math for `beals semver`.

use std::cmp::Ordering;

use anyhow::{Context, Result};
use semver::{BuildMetadata, Prerelease, Version};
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
