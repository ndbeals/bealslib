//! Backups of config files, in the backup folder.
//!
//! Two kinds, both named after the config file they came from (its path inside the config
//! folder, for example `profiles/f0e1d2c3b4a5.toml`) and the UTC time:
//!
//! - **rolling** (`profiles-f0e1d2c3b4a5-20261130-142501.toml`): made before a change, at most one
//!   per file per ten minutes, not again when the newest one already holds the same bytes (a save
//!   that keeps failing), and only the newest ten per file are kept;
//! - **kept** (`profiles-f0e1d2c3b4a5-20261130-142501.unsaved.toml`): migration backups and
//!   copies set aside, which are never removed and never counted.
//!
//! The caller passes in the time, so nothing here reads the clock. The `backup` feature.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use jiff::fmt::strtime;
use jiff::tz::TimeZone;
use tracing::warn;

use crate::fs::{EntryKind, Fs};

/// The default of [`Backups::interval`].
const BACKUP_INTERVAL: Duration = Duration::from_mins(10);
/// The default of [`Backups::keep`].
const KEEP_ROLLING: usize = 10;
/// Names tried (`-2`, `-3`, …) when several backups of a file share a second.
const MAX_NAMES: u32 = 1000;
/// Whether two names that differ only in case are one file, as they normally are on Windows and
/// macOS. On Linux they are two files, and neither may count as the other's backup.
const IGNORE_CASE: bool = cfg!(any(windows, target_vendor = "apple"));
/// The length of `YYYYMMDD-HHMMSS`.
const STAMP_LEN: usize = 15;

/// One folder of config files whose backups get its name as a part of theirs, and the check for
/// the file names inside it.
#[derive(Debug, Clone)]
pub struct BackupFolder {
    /// The folder's name in the config folder, such as `profiles`.
    pub name: String,
    /// Whether a file name inside the folder (decoded, without `.toml`) is one the app can
    /// have made. It must reject the empty name and anything with a path separator or a dot, so
    /// that a made-up backup name can't point outside the folder.
    pub valid: fn(&str) -> bool,
}

/// What the app tells [`Backups`] about its files.
#[derive(Debug, Clone, Default)]
pub struct BackupRules {
    /// Files at the top of the config folder, such as `settings.toml`. Their backups are named
    /// `<stem>-<time>.toml`. Each entry must end in `.toml`: any other file is still backed up
    /// when asked, but [`Backups::list`] and [`Backups::parse_name`] never show it.
    pub files: Vec<String>,
    /// Folders whose files are backed up as `<folder>-<stem>-<time>.toml`.
    pub folders: Vec<BackupFolder>,
    /// File names (the last part of the path) that are never backed up, such as `secrets.toml`:
    /// asking is an error. Matched without regard to case, inside folders too.
    pub never: Vec<String>,
}

/// Makes backups in one folder. Remembers when each file was last backed up.
pub struct Backups {
    dir: PathBuf,
    rules: BackupRules,
    last: HashMap<String, SystemTime>,
    /// A file isn't backed up again for this long (unless forced).
    pub interval: Duration,
    /// Rolling backups kept per file. 0 behaves as 1: the newest backup always stays.
    pub keep: usize,
}

impl Backups {
    /// Backups go in `dir`, which is created (private) when the first one is made.
    #[must_use]
    pub fn new(dir: PathBuf, rules: BackupRules) -> Self {
        Backups {
            dir,
            rules,
            last: HashMap::new(),
            interval: BACKUP_INTERVAL,
            keep: KEEP_ROLLING,
        }
    }

    /// The backups in the folder, newest first (by time, then number), with their sizes. Only
    /// names [`Backups::parse_name`] reads are listed, so a folder or a stray file never is. A file whose
    /// size can't be read is left out.
    ///
    /// # Errors
    ///
    /// Returns the error from listing the backup folder; a folder that doesn't exist is an empty
    /// list, not an error.
    pub fn list(&self, fs: &impl Fs) -> io::Result<Vec<(String, BackupName, u64)>> {
        let Some(names) = fs.list(&self.dir)? else {
            return Ok(Vec::new());
        };
        let mut found: Vec<_> = names
            .into_iter()
            .filter_map(|name| {
                let parsed = self.parse_name(&name)?;
                let meta = fs.metadata(&self.dir.join(&name)).ok()??;
                (meta.kind == EntryKind::File).then_some((name, parsed, meta.len))
            })
            .collect();
        found.sort_by_key(|(_, parsed, _)| std::cmp::Reverse((parsed.at, parsed.n)));
        Ok(found)
    }

    /// Where the backup called `name` is. `name` must come from [`Backups::list`].
    #[must_use]
    pub fn path_of(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Backs up `bytes`, the content of `file` before a change, unless `file` was backed up in
    /// the last ten minutes (`force` ignores that, for deletions), then removes the oldest
    /// rolling backups of `file` beyond ten. A name that's taken gets a number added.
    ///
    /// Without `force`, nothing is backed up either if the newest rolling backup of `file` that
    /// isn't dated after `now` already holds exactly `bytes`: a change that keeps failing asks
    /// again and again for the same file, and its copies mustn't push out the older versions. The
    /// copy on disk is read for this, and if it can't be listed or read, the backup is made. The
    /// ten minutes start over, as if it was made.
    ///
    /// Says whether one was made.
    ///
    /// Fails if the backup can't be made: the change must then be refused. A failed backup
    /// doesn't count as made. Failing to remove old ones isn't an error.
    ///
    /// If `now` is earlier than the last backup (the clock moved back), the backup is still made
    /// and counts as the latest, and cleanup never removes it. Backups dated after `now` count as
    /// older than the rest.
    ///
    /// # Errors
    ///
    /// Fails if `file` is on the never-back-up list or has no usable name, or if the backup
    /// can't be written.
    pub fn rolling(
        &mut self,
        fs: &impl Fs,
        file: &str,
        bytes: &[u8],
        now: SystemTime,
        force: bool,
    ) -> io::Result<bool> {
        self.refuse_never(file)?;
        let naming = Naming::of(file)?;
        let key = naming.key();
        let recent = self.last.get(&key).is_some_and(|last| {
            now.duration_since(*last)
                .is_ok_and(|age| age < self.interval)
        });
        if recent && !force {
            return Ok(false);
        }
        let stamp = stamp(now);
        if !force && self.newest_holds(fs, &naming, &stamp, bytes) {
            self.last.insert(key, now);
            return Ok(false);
        }
        let written = self.write_unique(fs, |n| naming.name(&stamp, n, None), bytes)?;
        self.last.insert(key, now);
        self.prune(fs, &naming, &written, &stamp);
        Ok(true)
    }

    /// Saves `bytes`, a copy of `file`, under a name that says why (`label`), and returns where.
    /// Never replaces or removes anything.
    ///
    /// # Errors
    ///
    /// Fails if `file` is on the never-back-up list or has no usable name, or if the copy can't
    /// be written.
    pub fn keep(
        &self,
        fs: &impl Fs,
        file: &str,
        label: &str,
        bytes: &[u8],
        now: SystemTime,
    ) -> io::Result<PathBuf> {
        self.refuse_never(file)?;
        let naming = Naming::of(file)?;
        let label = if label.is_empty() {
            "kept".to_owned()
        } else {
            encode(label)
        };
        let stamp = stamp(now);
        self.write_unique(fs, |n| naming.name(&stamp, n, Some(&label)), bytes)
    }

    /// Whether `file` is on the never-back-up list.
    fn is_never(&self, file: &str) -> bool {
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        self.rules
            .never
            .iter()
            .any(|n| n.eq_ignore_ascii_case(name))
    }

    fn refuse_never(&self, file: &str) -> io::Result<()> {
        if self.is_never(file) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{file} is never backed up"),
            ));
        }
        Ok(())
    }

    /// Whether the newest rolling backup of the file that isn't dated after `now` (a stamp) holds
    /// exactly `bytes`. Reads the copy on disk, and is `false` if it can't be listed or read, or
    /// there's none, so a failed check never means there's no backup.
    fn newest_holds(&self, fs: &impl Fs, naming: &Naming, now: &str, bytes: &[u8]) -> bool {
        let names = match fs.list(&self.dir) {
            Ok(Some(names)) => names,
            Ok(None) => return false,
            Err(e) => {
                warn!(error = %e, "could not list the backups to see if the newest is the same");
                return false;
            }
        };
        let newest = names
            .into_iter()
            .filter_map(|name| {
                let (stamp, n) = naming.rank(&name)?;
                (stamp.as_str() <= now).then_some((stamp, n, name))
            })
            .max();
        let Some((.., name)) = newest else {
            return false;
        };
        match fs.read(&self.dir.join(&name)) {
            Ok(Some(held)) => held == bytes,
            Ok(None) => false,
            Err(e) => {
                warn!(error = %e, backup = %name, "could not read the newest backup to see if it is the same");
                false
            }
        }
    }

    /// Writes a new private file in the backup folder under the first free name.
    fn write_unique(
        &self,
        fs: &impl Fs,
        name: impl Fn(u32) -> String,
        bytes: &[u8],
    ) -> io::Result<PathBuf> {
        fs.create_dir(&self.dir, true)?;
        for n in 1..=MAX_NAMES {
            let path = self.dir.join(name(n));
            match fs.write_new(&path, bytes, true) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                other => return other.map(|()| path),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{MAX_NAMES} backups of this file already share one second"),
        ))
    }

    /// Removes rolling backups of the file beyond the newest `KEEP_ROLLING`. `written` is the one
    /// just made, at `now` (a stamp): it always stays, and takes one of the places.
    ///
    /// A backup dated after `now` was made before the clock moved back, so it counts as older than
    /// all the others. Then the backups made since the move are the ones that stay, however often
    /// the clock has to catch up.
    fn prune(&self, fs: &impl Fs, naming: &Naming, written: &Path, now: &str) {
        let Some(written) = written.file_name().and_then(|name| name.to_str()) else {
            return;
        };
        let names = match fs.list(&self.dir) {
            Ok(Some(names)) => names,
            Ok(None) => return,
            Err(e) => {
                warn!(error = %e, "could not list the backups to remove old ones");
                return;
            }
        };
        let mut others: Vec<(bool, String, u32, String)> = names
            .into_iter()
            .filter(|name| name != written)
            .filter_map(|name| {
                let (stamp, n) = naming.rank(&name)?;
                Some((stamp.as_str() <= now, stamp, n, name))
            })
            .collect();
        others.sort_by(|a, b| b.cmp(a)); // newest first, dated after `now` last
        for (.., name) in others.into_iter().skip(self.keep.saturating_sub(1)) {
            if let Err(e) = fs.remove(&self.dir.join(&name)) {
                warn!(error = %e, backup = %name, "could not remove an old backup");
            }
        }
    }
}

/// The parts of a backup's name that come from the config file.
struct Naming {
    stem: String,
    ext: Option<String>,
}

impl Naming {
    /// `file` is the path inside the config folder, with `/` or `\`. Folders become part of the
    /// stem (`profiles/f0e1.toml` gives `profiles-f0e1`). Everything but `A-Z a-z 0-9 _ -` is
    /// percent-encoded, `%` and `.` included, so different files can't get the same name and a
    /// name can't climb out of the folder.
    fn of(file: &str) -> io::Result<Naming> {
        let mut parts: Vec<&str> = file.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        let Some(last) = parts.pop() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the config file has no name",
            ));
        };
        let (base, ext) = match last.rsplit_once('.') {
            Some((base, ext)) if !base.is_empty() && !ext.is_empty() => (base, Some(ext)),
            _ => (last, None),
        };
        let mut stem = String::new();
        for part in parts {
            stem.push_str(&encode(part));
            stem.push('-');
        }
        stem.push_str(&encode(base));
        Ok(Naming {
            stem,
            ext: ext.map(encode),
        })
    }

    /// What the in-memory record of the last backup is filed under (see [`IGNORE_CASE`]).
    fn key(&self) -> String {
        let mut key = format!("{}.{}", self.stem, self.ext.as_deref().unwrap_or(""));
        if IGNORE_CASE {
            key.make_ascii_lowercase();
        }
        key
    }

    /// `<stem>-<stamp>[-<n>][.<label>][.<ext>]`; `n` is 1 for the first name tried. A kept
    /// copy's label sits between the time and the extension, which no rolling name has.
    fn name(&self, stamp: &str, n: u32, label: Option<&str>) -> String {
        let mut name = format!("{}-{stamp}", self.stem);
        if n > 1 {
            let _ = write!(name, "-{n}");
        }
        if let Some(label) = label {
            let _ = write!(name, ".{label}");
        }
        if let Some(ext) = &self.ext {
            let _ = write!(name, ".{ext}");
        }
        name
    }

    /// If `name` is a rolling backup of exactly this file, its time and number. The name must be
    /// `<stem>-YYYYMMDD-HHMMSS[-<n>][.<ext>]` and nothing more: another file whose name merely
    /// starts with this one's (`AB` and `AB-1`), a kept copy and anything else don't match.
    fn rank(&self, name: &str) -> Option<(String, u32)> {
        let rest = strip_file_prefix(name, &format!("{}-", self.stem))?;
        let rest = match &self.ext {
            Some(ext) => strip_file_suffix(rest, &format!(".{ext}"))?,
            None => rest,
        };
        let bytes = rest.as_bytes();
        if bytes.len() == STAMP_LEN && is_stamp(bytes) {
            return Some((rest.to_owned(), 1));
        }
        let numbered = bytes.len() > STAMP_LEN + 1
            && is_stamp(&bytes[..STAMP_LEN])
            && bytes[STAMP_LEN] == b'-'
            && bytes[STAMP_LEN + 1..].iter().all(u8::is_ascii_digit);
        if !numbered {
            return None;
        }
        let n = rest[STAMP_LEN + 1..].parse().ok()?;
        Some((rest[..STAMP_LEN].to_owned(), n))
    }
}

/// `text` with everything outside `A-Z a-z 0-9 _ -` as `%XX` per UTF-8 byte.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Whether `bytes` (15 of them) look like `YYYYMMDD-HHMMSS`.
fn is_stamp(bytes: &[u8]) -> bool {
    bytes.len() == STAMP_LEN
        && bytes.iter().enumerate().all(|(i, b)| {
            if i == 8 {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// Whether two names are the same file's (see [`IGNORE_CASE`]).
fn same_name(a: &str, b: &str) -> bool {
    a == b || (IGNORE_CASE && a.eq_ignore_ascii_case(b))
}

fn strip_file_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, rest) = text.split_at_checked(prefix.len())?;
    same_name(head, prefix).then_some(rest)
}

fn strip_file_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let (rest, tail) = text.split_at_checked(text.len().checked_sub(suffix.len())?)?;
    same_name(tail, suffix).then_some(rest)
}

/// `t` in UTC as `YYYYMMDD-HHMMSS`. A time before 1970 counts as 1970.
fn stamp(t: SystemTime) -> String {
    let t = if t < UNIX_EPOCH { UNIX_EPOCH } else { t };
    let at = Timestamp::try_from(t).unwrap_or(Timestamp::UNIX_EPOCH);
    TimeZone::UTC
        .to_datetime(at)
        .strftime("%Y%m%d-%H%M%S")
        .to_string()
}

/// The time of a `YYYYMMDD-HHMMSS` stamp, in UTC.
fn unstamp(stamp: &str) -> Option<SystemTime> {
    let time = strtime::parse("%Y%m%d-%H%M%S", stamp).ok()?;
    let at = TimeZone::UTC.to_timestamp(time.to_datetime().ok()?).ok()?;
    SystemTime::try_from(at).ok()
}

/// What a backup's name says. See [`Backups::parse_name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupName {
    /// The config file it is a copy of, as the rules name it: `settings.toml` or
    /// `<folder>/<file>.toml`.
    pub file: String,
    pub at: SystemTime,
    /// 1 unless several backups of the file share a second.
    pub n: u32,
    /// Why a kept copy was set aside (decoded); `None` for a rolling backup.
    pub label: Option<String>,
}

/// Splits `s` into the text before a trailing `-<stamp>` and the stamp.
fn ends_in_stamp(s: &str) -> Option<(&str, &str)> {
    let at = s.len().checked_sub(STAMP_LEN)?;
    let tail = s.get(at..)?;
    let stem = s[..at].strip_suffix('-')?;
    is_stamp(tail.as_bytes()).then_some((stem, tail))
}

impl Backups {
    /// Reads a name [`Naming`] made, using the rules: `settings-…toml` gives `settings.toml` and
    /// `profiles-<enc>-…toml` gives `profiles/<decoded>.toml` if `settings.toml` is a file and
    /// `profiles` a folder whose check accepts the name. Anything else, and anything on the
    /// never-back-up list, gives `None`.
    #[must_use]
    pub fn parse_name(&self, name: &str) -> Option<BackupName> {
        // The stem, the label and the extension never hold a dot (they're percent-encoded).
        let parts: Vec<&str> = name.split('.').collect();
        let (head, label) = match parts[..] {
            [head, ext] if ext.eq_ignore_ascii_case("toml") => (head, None),
            [head, label, ext] if ext.eq_ignore_ascii_case("toml") => (head, Some(decode(label)?)),
            _ => return None,
        };
        let (stem, stamp, n) = if let Some((stem, stamp)) = ends_in_stamp(head) {
            (stem, stamp, 1)
        } else {
            let (rest, n) = head.rsplit_once('-')?;
            let (stem, stamp) = ends_in_stamp(rest)?;
            (stem, stamp, n.parse::<u32>().ok().filter(|n| *n > 1)?)
        };
        let file = self.file_of(stem)?;
        if self.is_never(&file) {
            return None;
        }
        Some(BackupName {
            file,
            at: unstamp(stamp)?,
            n,
            label,
        })
    }

    /// The config file whose backups have this stem.
    fn file_of(&self, stem: &str) -> Option<String> {
        let top = self.rules.files.iter().find(|file| {
            file.strip_suffix(".toml")
                .is_some_and(|base| encode(base) == stem)
        });
        if let Some(file) = top {
            return Some(file.clone());
        }
        self.rules.folders.iter().find_map(|folder| {
            let rest = stem.strip_prefix(&format!("{}-", encode(&folder.name)))?;
            let name = decode(rest)?;
            (folder.valid)(&name).then(|| format!("{}/{name}.toml", folder.name))
        })
    }
}

/// The reverse of [`encode`]. `None` for a bad escape or text that isn't UTF-8.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::RealFs;
    #[cfg(feature = "testing")]
    use crate::testing::{Op, TestFs};

    const FS: RealFs = RealFs::new("test");

    /// A profile's file name, as lghub-rs checks it: not empty, no separators, no dots.
    fn plain_name(name: &str) -> bool {
        !name.is_empty() && !name.contains(['/', '\\', '.'])
    }

    /// lghub-rs's parameters.
    fn lghub_rules() -> BackupRules {
        BackupRules {
            files: vec!["settings.toml".to_owned()],
            folders: vec![BackupFolder {
                name: "profiles".to_owned(),
                valid: plain_name,
            }],
            never: Vec::new(),
        }
    }

    /// PCPanel-rs's parameters.
    fn pcpanel_rules() -> BackupRules {
        BackupRules {
            files: vec!["settings.toml".to_owned()],
            folders: vec![BackupFolder {
                name: "devices".to_owned(),
                valid: plain_name,
            }],
            never: vec!["secrets.toml".to_owned()],
        }
    }

    fn parser() -> Backups {
        Backups::new(PathBuf::new(), lghub_rules())
    }

    /// 2026-11-30 14:25:01 UTC.
    const T0: u64 = 1_796_048_701;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn names(dir: &Path) -> Vec<String> {
        FS.list(dir).unwrap().unwrap_or_default()
    }

    fn rolling_of(dir: &Path, file: &str) -> Vec<String> {
        let naming = Naming::of(file).unwrap();
        names(dir)
            .into_iter()
            .filter(|name| naming.rank(name).is_some())
            .collect()
    }

    #[test]
    fn names_follow_the_spec_and_use_only_safe_characters() {
        assert_eq!(stamp(at(T0)), "20261130-142501");
        assert_eq!(stamp(UNIX_EPOCH), "19700101-000000");
        // 2024-02-29 23:59:59, a leap day.
        assert_eq!(stamp(at(1_709_251_199)), "20240229-235959");
        assert_eq!(
            stamp(UNIX_EPOCH - Duration::from_secs(5)),
            "19700101-000000"
        );

        let profiles = Naming::of("profiles/f0e1d2c3b4a5.toml").unwrap();
        assert_eq!(
            profiles.name("20261130-142501", 1, None),
            "profiles-f0e1d2c3b4a5-20261130-142501.toml"
        );
        assert_eq!(
            profiles.name("20261130-142501", 2, Some("unsaved")),
            "profiles-f0e1d2c3b4a5-20261130-142501-2.unsaved.toml"
        );
        assert_eq!(
            Naming::of(r"profiles\f0e1d2c3b4a5.toml").unwrap().stem,
            profiles.stem
        );

        // A percent-encoded name keeps its `%`, itself encoded, so it can't be mistaken for a
        // file whose name has a space in it.
        let encoded = Naming::of("profiles/a%20b.toml").unwrap();
        let spaced = Naming::of("profiles/a b.toml").unwrap();
        assert_ne!(encoded.stem, spaced.stem);
        let name = encoded.name("20261130-142501", 1, None);
        assert_eq!(name, "profiles-a%2520b-20261130-142501.toml");
        assert!(
            name.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"%-_.".contains(&b))
        );
        // Odd names can't climb out of the folder.
        let odd = Naming::of("../x y.toml")
            .unwrap()
            .name("20261130-142501", 1, None);
        assert_eq!(odd, "%2E%2E-x%20y-20261130-142501.toml");
        assert!(Naming::of("").is_err());
    }

    /// Two files on Linux, one on Windows and macOS: the second must not go without a backup because
    /// the first has one.
    #[test]
    fn names_that_differ_in_case_are_one_file_only_where_the_os_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let mut backups = Backups::new(tmp.path().join("b"), lghub_rules());
        let mut roll = |file, bytes: &[u8]| backups.rolling(&FS, file, bytes, at(T0), false);
        assert!(roll("profiles/AB.toml", b"1").unwrap());
        assert_eq!(roll("profiles/ab.toml", b"2").unwrap(), !IGNORE_CASE);
        let naming = Naming::of("profiles/AB.toml").unwrap();
        for name in [
            "profiles-ab-20261130-142501.toml",
            "profiles-AB-20261130-142501.TOML",
        ] {
            assert_eq!(naming.rank(name).is_some(), IGNORE_CASE, "{name}");
        }
    }

    #[test]
    fn a_file_is_backed_up_once_in_ten_minutes_unless_forced() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let mut backups = Backups::new(dir.clone(), lghub_rules());
        let file = "profiles/f0e1d2c3b4a5.toml";

        backups.rolling(&FS, file, b"one", at(T0), false).unwrap();
        let first = "profiles-f0e1d2c3b4a5-20261130-142501.toml";
        assert_eq!(names(&dir), [first]);
        assert_eq!(std::fs::read(dir.join(first)).unwrap(), b"one");

        // Under ten minutes later: nothing. Another file has its own ten minutes.
        backups
            .rolling(&FS, file, b"two", at(T0 + 599), false)
            .unwrap();
        assert_eq!(names(&dir), [first]);
        backups
            .rolling(&FS, "settings.toml", b"s", at(T0 + 1), false)
            .unwrap();
        assert_eq!(names(&dir), [first, "settings-20261130-142502.toml"]);

        // Ten minutes: made. Forced inside the window (a deletion), in the same second: a
        // number is added, and the earlier one isn't overwritten.
        backups
            .rolling(&FS, file, b"three", at(T0 + 600), false)
            .unwrap();
        backups
            .rolling(&FS, file, b"four", at(T0 + 601), true)
            .unwrap();
        backups
            .rolling(&FS, file, b"five", at(T0 + 601), true)
            .unwrap();
        assert_eq!(
            names(&dir),
            [
                first,
                "profiles-f0e1d2c3b4a5-20261130-143501.toml",
                "profiles-f0e1d2c3b4a5-20261130-143502-2.toml",
                "profiles-f0e1d2c3b4a5-20261130-143502.toml",
                "settings-20261130-142502.toml",
            ]
        );
        let read = |name: &str| std::fs::read(dir.join(name)).unwrap();
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-143501.toml"), b"three");
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-143502.toml"), b"four");
        assert_eq!(
            read("profiles-f0e1d2c3b4a5-20261130-143502-2.toml"),
            b"five"
        );

        // A save that keeps failing asks again and again with the same file. The newest backup
        // already holds it, so when the wait is over nothing is written, and the wait starts
        // over, as if a backup was made. The same bytes in a forced backup are still made.
        let before = names(&dir);
        backups
            .rolling(&FS, file, b"five", at(T0 + 1201), false)
            .unwrap();
        assert_eq!(names(&dir), before);
        backups
            .rolling(&FS, file, b"six", at(T0 + 1800), false)
            .unwrap();
        assert_eq!(names(&dir), before);
        backups
            .rolling(&FS, file, b"six", at(T0 + 1801), false)
            .unwrap();
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-145502.toml"), b"six");
        backups
            .rolling(&FS, file, b"six", at(T0 + 1802), true)
            .unwrap();
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-145503.toml"), b"six");

        // Only the newest backup counts: older bytes come back as a backup of their own.
        backups
            .rolling(&FS, file, b"five", at(T0 + 2402), false)
            .unwrap();
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-150503.toml"), b"five");

        // It's the copy on disk that's compared, not a record in memory: once the newest is
        // deleted, the one before it is, and that holds other bytes.
        let newest = dir.join("profiles-f0e1d2c3b4a5-20261130-150503.toml");
        std::fs::remove_file(&newest).unwrap();
        backups
            .rolling(&FS, file, b"five", at(T0 + 3003), false)
            .unwrap();
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-151504.toml"), b"five");

        // A copy kept aside, and the backup of a file with a similar name, never count.
        backups
            .keep(&FS, file, "unsaved", b"seven", at(T0 + 3004))
            .unwrap();
        backups
            .rolling(
                &FS,
                "profiles/f0e1d2c3b4a5-1.toml",
                b"seven",
                at(T0 + 3004),
                false,
            )
            .unwrap();
        backups
            .rolling(&FS, file, b"seven", at(T0 + 3603), false)
            .unwrap();
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-152504.toml"), b"seven");

        // The clock moved back: backups dated after `now` are ignored, so only the one made at the
        // start counts. It holds these bytes, so nothing is made; other bytes are, as before.
        backups
            .rolling(&FS, file, b"one", at(T0 + 300), false)
            .unwrap();
        assert!(!names(&dir).contains(&"profiles-f0e1d2c3b4a5-20261130-143001.toml".to_owned()));
        backups
            .rolling(&FS, file, b"back", at(T0 + 900), false)
            .unwrap();
        assert_eq!(read("profiles-f0e1d2c3b4a5-20261130-144001.toml"), b"back");
    }

    #[test]
    fn parse_name_reads_every_name_naming_makes() {
        let label = encode("before migration");
        for file in ["settings.toml", "profiles/f0e1-d2.toml"] {
            let naming = Naming::of(file).unwrap();
            for n in [1, 3] {
                for label in [None, Some("unsaved"), Some(label.as_str())] {
                    let name = naming.name(&stamp(at(T0)), n, label);
                    let parsed = parser()
                        .parse_name(&name)
                        .unwrap_or_else(|| panic!("{name}"));
                    assert_eq!(parsed.file, file, "{name}");
                    assert_eq!(parsed.at, at(T0), "{name}");
                    assert_eq!(parsed.n, n, "{name}");
                    assert_eq!(parsed.label.as_deref().map(encode).as_deref(), label);
                }
            }
        }
    }

    #[test]
    fn parse_name_rejects_other_files() {
        for name in [
            "notes.txt",
            "settings-2026113-142501.toml",
            "other-20261130-142501.toml",
            "settings-20261130-142501-1.toml",
            "settings-20261331-142501.toml",
            "profiles--20261130-142501.toml",
            "profiles-%2E%2E%5Cx-20261130-142501.toml",
        ] {
            assert_eq!(parser().parse_name(name), None, "{name}");
        }
    }

    #[test]
    fn list_is_newest_first_and_skips_what_isnt_a_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let mut backups = Backups::new(dir.clone(), lghub_rules());
        backups
            .rolling(&FS, "settings.toml", b"a", at(T0), false)
            .unwrap();
        backups
            .rolling(&FS, "settings.toml", b"bb", at(T0 + 700), false)
            .unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::create_dir(dir.join("settings-20261130-142501-9.toml")).unwrap();
        let listed = backups.list(&FS).unwrap();
        let got: Vec<_> = listed
            .iter()
            .map(|(n, _, size)| (n.as_str(), *size))
            .collect();
        assert_eq!(
            got,
            [
                ("settings-20261130-143641.toml", 2),
                ("settings-20261130-142501.toml", 1)
            ]
        );
    }

    #[test]
    fn only_the_newest_ten_rolling_backups_of_that_file_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let mut backups = Backups::new(dir.clone(), lghub_rules());
        let file = "profiles/ab.toml";

        // Things that must survive: a file whose name starts with this one's, a kept copy of
        // this file, and something that isn't a backup.
        backups
            .rolling(&FS, "profiles/ab-1.toml", b"x", at(T0), false)
            .unwrap();
        let kept = backups
            .keep(&FS, file, "before migration", b"k", at(T0))
            .unwrap();
        std::fs::write(dir.join("notes.txt"), b"mine").unwrap();

        // Each one holds other bytes, or it wouldn't be made (see the spacing test).
        for i in 0..13 {
            backups
                .rolling(
                    &FS,
                    file,
                    format!("v{i}").as_bytes(),
                    at(T0 + i * 600),
                    false,
                )
                .unwrap();
        }
        let rolling = rolling_of(&dir, file);
        assert_eq!(rolling.len(), 10, "{rolling:?}");
        // The oldest three are gone; the newest remains.
        let stamps: Vec<String> = (3..13).map(|i| stamp(at(T0 + i * 600))).collect();
        let want: Vec<String> = stamps
            .iter()
            .map(|s| format!("profiles-ab-{s}.toml"))
            .collect();
        assert_eq!(rolling, want);

        assert!(kept.exists());
        assert!(dir.join("notes.txt").exists());
        assert_eq!(rolling_of(&dir, "profiles/ab-1.toml").len(), 1);
        assert_eq!(names(&dir).len(), 10 + 1 + 1 + 1);
    }

    #[test]
    fn a_clock_that_moves_back_still_makes_backups_and_keeps_them() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let mut backups = Backups::new(dir.clone(), lghub_rules());
        // Each one holds other bytes, or it wouldn't be made (see the spacing test).
        for i in 0..10 {
            let bytes = format!("x{i}");
            backups
                .rolling(
                    &FS,
                    "settings.toml",
                    bytes.as_bytes(),
                    at(T0 + i * 600),
                    false,
                )
                .unwrap();
        }
        assert_eq!(rolling_of(&dir, "settings.toml").len(), 10);

        // A day back: it looks older than every backup, but it's the newest we made.
        let back = at(T0 - 86_400);
        backups
            .rolling(&FS, "settings.toml", b"new", back, false)
            .unwrap();
        let name = format!("settings-{}.toml", stamp(back));
        assert_eq!(std::fs::read(dir.join(&name)).unwrap(), b"new");
        let rolling = rolling_of(&dir, "settings.toml");
        assert_eq!(rolling.len(), 10, "{rolling:?}");
        assert!(rolling.contains(&name));
        // The oldest of the others went instead.
        assert!(!rolling.contains(&format!("settings-{}.toml", stamp(at(T0)))));

        // The window now counts from the new clock.
        backups
            .rolling(&FS, "settings.toml", b"y", at(T0 - 86_400 + 60), false)
            .unwrap();
        assert_eq!(rolling_of(&dir, "settings.toml"), rolling);

        // More backups made after the move: each one stays, and the backups dated in the
        // future go, oldest first, however many are made.
        for k in 1..=4 {
            let bytes = format!("back{k}");
            backups
                .rolling(
                    &FS,
                    "settings.toml",
                    bytes.as_bytes(),
                    at(T0 - 86_400 + k * 600),
                    false,
                )
                .unwrap();
            let rolling = rolling_of(&dir, "settings.toml");
            assert_eq!(rolling.len(), 10, "{rolling:?}");
            for made in 0..=k {
                let name = format!("settings-{}.toml", stamp(at(T0 - 86_400 + made * 600)));
                assert!(rolling.contains(&name), "{name} is gone: {rolling:?}");
            }
            for future in 0..10 {
                let name = format!("settings-{}.toml", stamp(at(T0 + future * 600)));
                assert_eq!(rolling.contains(&name), future > k, "{name}: {rolling:?}");
            }
        }
    }

    #[test]
    fn kept_copies_never_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let backups = Backups::new(dir.clone(), lghub_rules());
        let file = "profiles/f0e1.toml";

        let one = backups
            .keep(&FS, file, "deleted by user", b"a", at(T0))
            .unwrap();
        let two = backups
            .keep(&FS, file, "deleted by user", b"b", at(T0))
            .unwrap();
        assert_eq!(
            one,
            dir.join("profiles-f0e1-20261130-142501.deleted%20by%20user.toml")
        );
        assert_eq!(
            two,
            dir.join("profiles-f0e1-20261130-142501-2.deleted%20by%20user.toml")
        );
        assert_eq!(std::fs::read(&one).unwrap(), b"a");
        assert_eq!(std::fs::read(&two).unwrap(), b"b");
        // Not mistaken for a rolling backup of a file called `f0e1-deleted…`.
        assert_eq!(rolling_of(&dir, file), [] as [std::string::String; 0]);

        assert_eq!(names(&dir).len(), 2);
    }

    #[cfg(feature = "testing")]
    #[test]
    fn a_failed_backup_is_retried_and_failed_cleanup_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let fs = TestFs::new();
        let mut backups = Backups::new(dir.clone(), lghub_rules());

        // The change must be refused, and the failure doesn't start a ten-minute wait.
        fs.fail(Op::WriteNew, &dir.join("settings-20261130-142501.toml"), 1);
        assert!(
            backups
                .rolling(&fs, "settings.toml", b"x0", at(T0), false)
                .is_err()
        );
        assert_eq!(names(&dir), [] as [std::string::String; 0]);
        backups
            .rolling(&fs, "settings.toml", b"x0", at(T0 + 1), false)
            .unwrap();
        assert_eq!(names(&dir), ["settings-20261130-142502.toml"]);

        // Removing the oldest fails: the backup was still made. (Each holds other bytes, or it
        // wouldn't be made.)
        for i in 1..10 {
            let bytes = format!("x{i}");
            let when = at(T0 + 1 + i * 600);
            backups
                .rolling(&fs, "settings.toml", bytes.as_bytes(), when, false)
                .unwrap();
        }
        fs.fail(Op::Remove, &dir.join("settings-20261130-142502.toml"), 1);
        backups
            .rolling(&fs, "settings.toml", b"x10", at(T0 + 1 + 10 * 600), false)
            .unwrap();
        assert_eq!(rolling_of(&dir, "settings.toml").len(), 11);

        // A check that can't be done never means there's no backup. The newest holds these bytes,
        // but it can't be read, or the folder can't be listed: the backup is made anyway.
        let made = |secs: u64| dir.join(format!("settings-{}.toml", stamp(at(T0 + secs))));
        let (first, second, third) = (T0 + 1 + 11 * 600, T0 + 1 + 12 * 600, T0 + 1 + 13 * 600);
        fs.fail(Op::Read, &made(1 + 10 * 600), 1);
        backups
            .rolling(&fs, "settings.toml", b"x10", at(first), false)
            .unwrap();
        assert!(made(first - T0).exists());
        fs.fail(Op::List, &dir, 1);
        backups
            .rolling(&fs, "settings.toml", b"x10", at(second), false)
            .unwrap();
        assert!(made(second - T0).exists());
        // Without the failure, the same call makes nothing.
        backups
            .rolling(&fs, "settings.toml", b"x10", at(third), false)
            .unwrap();
        assert!(!made(third - T0).exists());
    }

    #[test]
    fn lghub_rules_make_the_names_lghub_rs_expects() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let mut backups = Backups::new(dir.clone(), lghub_rules());

        let made = backups
            .rolling(&FS, "profiles/f0e1d2c3b4a5.toml", b"x", at(T0), false)
            .unwrap();
        assert!(made);
        assert_eq!(names(&dir), ["profiles-f0e1d2c3b4a5-20261130-142501.toml"]);
        let kept = backups
            .keep(&FS, "settings.toml", "unsaved", b"y", at(T0))
            .unwrap();
        assert_eq!(kept, dir.join("settings-20261130-142501.unsaved.toml"));

        let listed = backups.list(&FS).unwrap();
        let files: Vec<_> = listed
            .iter()
            .map(|(_, parsed, _)| parsed.file.as_str())
            .collect();
        assert_eq!(files, ["profiles/f0e1d2c3b4a5.toml", "settings.toml"]);
    }

    #[test]
    fn pcpanel_rules_make_the_names_pcpanel_rs_expects() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let mut backups = Backups::new(dir.clone(), pcpanel_rules());

        let made = backups
            .rolling(&FS, "devices/F0E1D2C3B4A5.toml", b"x", at(T0), false)
            .unwrap();
        assert!(made);
        // Again inside ten minutes: nothing is made, and it says so.
        let again = backups
            .rolling(&FS, "devices/F0E1D2C3B4A5.toml", b"z", at(T0 + 1), false)
            .unwrap();
        assert!(!again);
        assert_eq!(names(&dir), ["devices-F0E1D2C3B4A5-20261130-142501.toml"]);

        let parsed = backups
            .parse_name("devices-F0E1D2C3B4A5-20261130-142501.toml")
            .unwrap();
        assert_eq!(parsed.file, "devices/F0E1D2C3B4A5.toml");
        // lghub-rs's folder isn't this app's.
        assert_eq!(
            backups.parse_name("profiles-f0e1d2c3b4a5-20261130-142501.toml"),
            None
        );
    }

    #[test]
    fn never_list_is_case_insensitive() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("backups");
        let mut backups = Backups::new(dir.clone(), pcpanel_rules());

        for file in [
            "Secrets.TOML",
            "secrets.toml",
            "devices/Secrets.toml",
            "x\\SECRETS.toml",
        ] {
            let rolled = backups.rolling(&FS, file, b"s", at(T0), true);
            assert_eq!(
                rolled.unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{file}"
            );
            let kept = backups.keep(&FS, file, "unsaved", b"s", at(T0));
            assert_eq!(
                kept.unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{file}"
            );
        }
        assert_eq!(names(&dir), [] as [std::string::String; 0]);
        // Nor does one listed in the folder count as a backup.
        assert_eq!(backups.parse_name("secrets-20261130-142501.toml"), None);
    }
}
