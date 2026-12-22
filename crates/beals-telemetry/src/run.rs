//! A folder for each run ([`Files::PerRun`](crate::Files::PerRun)): its name, the files in it, and
//! when old ones go.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;

use crate::daily::{Clock, Daily, local_date, oldest_kept, on_new_day, prune_files};

/// The start of a run folder's name. Names sort by time, and Windows forbids `:`.
const STAMP: &str = "%Y-%m-%d_%H-%M-%S";

/// This process's run folder, once it's made. A process has one.
static RUN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// This process's run folder, if it has one.
pub(crate) fn current() -> Option<PathBuf> {
    RUN.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// This process's run folder in `log_dir`, made on the first call, which also deletes the old ones.
pub(crate) fn folder(log_dir: &Path, keep_days: Option<u32>) -> io::Result<PathBuf> {
    let mut run = RUN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(dir) = &*run {
        return Ok(dir.clone());
    }
    let dir = create(
        log_dir,
        jiff::ZonedDateTime::now().datetime(),
        std::process::id(),
    )?;
    if let Some(days) = keep_days {
        prune(log_dir, &dir, local_date(), days);
    }
    *run = Some(dir.clone());
    Ok(dir)
}

/// Creates `<log_dir>/<start>_<pid>`. If there is one already (the clock went back, and the process
/// ID was used again), it takes the next free second: a run never writes into another's folder.
fn create(log_dir: &Path, start: DateTime, pid: u32) -> io::Result<PathBuf> {
    std::fs::create_dir_all(log_dir)?;
    let mut taken = io::Error::from(ErrorKind::AlreadyExists);
    for later in 0..60 {
        let start = start.saturating_add(jiff::Span::new().seconds(later));
        let dir = log_dir.join(format!("{}_{pid}", start.strftime(STAMP)));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => taken = e,
            Err(e) => return Err(e),
        }
    }
    Err(taken)
}

/// Appends to `<stem>-<day>.<ext>` in the run folder `dir`, in a new file each local day. When the day
/// changes, it deletes its own old files and the old runs.
pub(crate) fn writer(
    dir: &Path,
    stem: &str,
    ext: &'static str,
    keep_days: Option<u32>,
) -> io::Result<Daily> {
    writer_at(dir, stem, ext, keep_days, Box::new(local_date))
}

fn writer_at(
    dir: &Path,
    stem: &str,
    ext: &'static str,
    keep_days: Option<u32>,
    today: Clock,
) -> io::Result<Daily> {
    let (own, name) = (dir.to_owned(), stem.to_owned());
    let today = on_new_day(today, move |day| {
        let Some(days) = keep_days else { return };
        prune_files(&own, &name, ext, day, days);
        if let Some(log_dir) = own.parent() {
            prune(log_dir, &own, day, days);
        }
    });
    Daily::with_ext(dir, stem.to_owned(), ext, today)
}

/// Deletes the run folders in `log_dir` last written to more than `keep_days` (at least 1) before
/// `today`, except `own`. Nothing else there is touched, links included. One that can't be read stays.
fn prune(log_dir: &Path, own: &Path, today: Date, keep_days: u32) {
    // With 0, a live run last written just before midnight would be old just after it.
    let oldest = oldest_kept(today, keep_days.max(1));
    for entry in std::fs::read_dir(log_dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path == own || !entry.file_name().to_str().is_some_and(is_run) {
            continue;
        }
        // Not the folder's name: a process can run for weeks.
        let written = last_written(&path)
            .ok()
            .and_then(|time| jiff::Timestamp::try_from(time).ok())
            .map(|time| TimeZone::system().to_datetime(time).date());
        if written.is_some_and(|day| day < oldest) {
            // This doesn't follow links inside it either.
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Whether `name` is exactly what [`create`] makes.
fn is_run(name: &str) -> bool {
    let Some((stamp, pid)) = name.rsplit_once('_') else {
        return false;
    };
    // Written out again and compared: parsing alone takes other spellings too.
    pid.parse::<u32>().is_ok_and(|n| n.to_string() == pid)
        && DateTime::strptime(STAMP, stamp)
            .is_ok_and(|start| start.strftime(STAMP).to_string() == stamp)
}

/// When the newest file in the folder `dir` was written, or when `dir` itself was if it has none.
/// An error if `dir` is a link or anything can't be read.
fn last_written(dir: &Path) -> io::Result<SystemTime> {
    // Not the entry's own metadata: on Windows that can be old for a file that is open.
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    let mut newest = None;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let inside = std::fs::symlink_metadata(&path)?;
        let written = if inside.is_dir() {
            last_written(&path)?
        } else {
            inside.modified()?
        };
        newest = newest.max(Some(written));
    }
    newest.map_or_else(|| meta.modified(), Ok)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write as _;
    use std::sync::Arc;
    use std::time::Duration;

    use jiff::civil::date;

    use super::*;

    const DAY: Duration = Duration::from_hours(24);

    /// A folder with a file written `days` ago.
    fn run_written(log_dir: &Path, name: &str, days: u32) -> PathBuf {
        let dir = log_dir.join(name);
        fs::create_dir_all(&dir).unwrap();
        written(&dir.join("logs-2020-01-01.jsonl"), days);
        dir
    }

    fn written(file: &Path, days: u32) {
        let file = File::create(file).unwrap();
        file.set_modified(SystemTime::now() - DAY * days).unwrap();
    }

    #[test]
    fn a_run_never_shares_a_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let log_dir = tmp.path().join("logs");
        let start = date(2026, 12, 2).at(23, 59, 59, 0);
        let first = create(&log_dir, start, 49448).unwrap();
        assert_eq!(first, log_dir.join("2026-12-02_23-59-59_49448"));
        let second = create(&log_dir, start, 49448).unwrap();
        assert_eq!(second, log_dir.join("2026-12-03_00-00-00_49448"));
        assert!(is_run("2026-12-02_23-59-59_49448"));
    }

    #[test]
    fn only_exact_names_are_runs() {
        for name in [
            "2026-12-02_14-15-17",
            "2026-12-02_14-15-17_",
            "2026-12-02_14-15-17_x",
            "2026-12-02_14-15-17_+1",
            "2026-12-02_14-15-17_01",
            "2026-12-02_14-15-17_1_2",
            "2026-12-02_14-15-17_99999999999",
            "2026-12-02_14-15_1",
            "2026-12-2_14-15-17_1",
            "2026-13-02_14-15-17_1",
            "2026-12-02_25-15-17_1",
            "2026-12-02 14-15-17_1",
            "x2026-12-02_14-15-17_1",
            "2026-12-02_14-15-17_1.bak",
            "",
        ] {
            assert!(!is_run(name), "{name}");
        }
    }

    #[test]
    fn old_runs_go_by_their_newest_file() {
        let tmp = tempfile::tempdir().unwrap();
        let logs = tmp.path();
        let own = run_written(logs, "2020-01-01_00-00-00_1", 100);
        let old = run_written(logs, "2020-01-01_00-00-00_2", 100);
        // Started long ago and still written to, here in a folder below it.
        let running = run_written(logs, "2020-01-01_00-00-00_3", 100);
        fs::create_dir(running.join("more")).unwrap();
        written(&running.join("more").join("x"), 1);
        let recent = run_written(logs, "2020-01-01_00-00-00_4", 10);
        // Just made, with nothing in it yet.
        let empty = logs.join("2020-01-01_00-00-00_5");
        fs::create_dir(&empty).unwrap();
        let other = run_written(logs, "2020-01-01_00-00-00_6.bak", 100);
        let file = logs.join("2020-01-01_00-00-00_7");
        written(&file, 100);
        let daily = logs.join("appd-logs-2020-01-01.jsonl");
        written(&daily, 100);

        prune(logs, &own, local_date(), 14);
        assert!(!old.exists());
        for kept in [&own, &running, &recent, &empty, &other, &file, &daily] {
            assert!(kept.exists(), "{}", kept.display());
        }
        prune(logs, &own, local_date(), 5);
        assert!(!recent.exists() && running.exists());
        // More days than the calendar has.
        prune(logs, &own, local_date(), u32::MAX);
        assert!(running.exists());
    }

    /// On Windows a junction, which takes no special rights to make.
    fn link_folder(to: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, link).unwrap();
        #[cfg(windows)]
        {
            let mut cmd = std::process::Command::new("cmd");
            let made = cmd.args(["/C", "mklink", "/J"]).arg(link).arg(to).output();
            assert!(made.unwrap().status.success());
        }
    }

    #[test]
    fn links_are_never_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let logs = tmp.path().join("logs");
        fs::create_dir(&logs).unwrap();
        let away = run_written(tmp.path(), "away", 100);
        let link = logs.join("2020-01-01_00-00-00_1");
        link_folder(&away, &link);
        prune(&logs, Path::new("own"), local_date(), 1);
        assert!(link.is_symlink() && away.join("logs-2020-01-01.jsonl").exists());

        // An old run that holds a link goes, and what the link points to stays.
        let old = run_written(&logs, "2020-01-01_00-00-00_2", 100);
        link_folder(&away, &old.join("link"));
        let today = local_date().tomorrow().unwrap().tomorrow().unwrap();
        prune(&logs, Path::new("own"), today, 1);
        assert!(!old.exists());
        assert!(away.join("logs-2020-01-01.jsonl").exists());
    }

    #[test]
    fn a_new_day_starts_a_new_file_and_deletes_old_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let old = run_written(tmp.path(), "2020-01-01_00-00-00_2", 100);
        let dir = tmp.path().join("2026-12-01_10-00-00_1");
        fs::create_dir(&dir).unwrap();
        let day = Arc::new(Mutex::new(date(2026, 12, 1)));
        let clock = Arc::clone(&day);
        let today = Box::new(move || *clock.lock().unwrap());
        let mut file = writer_at(&dir, "app", "log", Some(2), today).unwrap();
        fs::write(dir.join("other-2026-12-01.log"), "").unwrap();
        for n in 1..=5 {
            *day.lock().unwrap() = date(2026, 12, n);
            file.write_all(format!("{n}\n").as_bytes()).unwrap();
        }
        let mut names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let days = [
            "app-2026-12-03.log",
            "app-2026-12-04.log",
            "app-2026-12-05.log",
        ];
        assert_eq!(names, [&days[..], &["other-2026-12-01.log"]].concat());
        assert_eq!(fs::read_to_string(dir.join(days[2])).unwrap(), "5\n");
        assert!(!old.exists());
    }

    #[test]
    fn a_run_written_just_before_midnight_is_not_old_just_after() {
        let tmp = tempfile::tempdir().unwrap();
        let running = run_written(tmp.path(), "2026-12-01_10-00-00_2", 0);
        let last = date(2026, 12, 1).at(23, 59, 58, 0);
        let last = TimeZone::system().to_timestamp(last).unwrap().as_second();
        let last = SystemTime::UNIX_EPOCH + Duration::from_secs(last.unsigned_abs());
        let file = running.join("logs-2020-01-01.jsonl");
        let file = File::options().write(true).open(file).unwrap();
        file.set_modified(last).unwrap();

        let own = tmp.path().join("2026-12-01_10-00-00_1");
        fs::create_dir(&own).unwrap();
        // Opening, setting up the day change, then a line on each of two days.
        let mut days = [1, 1, 2].into_iter();
        let today = Box::new(move || date(2026, 12, days.next().unwrap_or(3)));
        let mut file = writer_at(&own, "app", "log", Some(0), today).unwrap();
        file.write_all(b"2\n").unwrap();
        assert!(running.exists());
        // The limit for its own files is still 0 days.
        assert!(!own.join("app-2026-12-01.log").exists());
        file.write_all(b"3\n").unwrap();
        assert!(!running.exists());
    }

    #[test]
    fn no_limit_deletes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let old = run_written(tmp.path(), "2020-01-01_00-00-00_2", 100);
        let own = folder(tmp.path(), None).unwrap();
        let mut days = [date(2020, 1, 1), date(2020, 1, 1)].into_iter();
        let today = Box::new(move || days.next().unwrap_or(date(2026, 12, 1)));
        let mut file = writer_at(&own, "logs", "jsonl", None, today).unwrap();
        file.write_all(b"1\n").unwrap();
        file.write_all(b"2\n").unwrap();
        assert!(old.exists() && own.join("logs-2020-01-01.jsonl").exists());
        assert_eq!(folder(tmp.path(), Some(1)).unwrap(), own);
        assert_eq!(current(), Some(own));
    }
}
