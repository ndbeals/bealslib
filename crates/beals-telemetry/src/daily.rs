//! The OTLP files, and a run folder's readable log: one per day, written a whole line at a time.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write};
use std::path::{Path, PathBuf};

use jiff::civil::Date;

/// Days of every telemetry and readable log file that are kept, besides today's, unless
/// [`Options::keep_days`](crate::Options::keep_days) says otherwise.
pub const KEEP_DAYS: i32 = 14;

pub(crate) type Clock = Box<dyn FnMut() -> Date + Send>;

pub(crate) fn local_date() -> Date {
    jiff::ZonedDateTime::now().date()
}

/// `today`, which also calls `act` each time the day has changed.
pub(crate) fn on_new_day(mut today: Clock, mut act: impl FnMut(Date) + Send + 'static) -> Clock {
    let mut last = today();
    Box::new(move || {
        let day = today();
        if day != last {
            last = day;
            act(day);
        }
        day
    })
}

/// The first day that is kept with `keep_days` before `today`.
pub(crate) fn oldest_kept(today: Date, keep_days: impl Into<i64>) -> Date {
    // More days than a span can hold: everything is kept.
    jiff::Span::new()
        .try_days(keep_days)
        .map_or(Date::MIN, |days| today.saturating_sub(days))
}

/// Appends lines to `<stem>-<day>.<ext>`, in a new file each local day.
///
/// Each line goes to the file in one write on an append handle, so lines from several processes
/// writing the same file don't interleave. A line belongs to the day it was started on.
pub(crate) struct Daily {
    dir: PathBuf,
    stem: String,
    ext: &'static str,
    today: Clock,
    /// The day of the line being buffered, or of the last one.
    day: Date,
    /// `None` after a failed write, so the next one reopens and ends the partial line.
    file: Option<(Date, File)>,
    line: Vec<u8>,
}

impl Daily {
    /// Opens today's file in `dir`, which is made if missing.
    #[cfg(test)]
    pub(crate) fn new(dir: &Path, stem: String) -> io::Result<Daily> {
        Self::with_clock(dir, stem, Box::new(|| jiff::ZonedDateTime::now().date()))
    }

    /// As `Daily::new`, with the local date read from `today`.
    pub(crate) fn with_clock(dir: &Path, stem: String, today: Clock) -> io::Result<Daily> {
        Self::with_ext(dir, stem, "jsonl", today)
    }

    pub(crate) fn with_ext(
        dir: &Path,
        stem: String,
        ext: &'static str,
        mut today: Clock,
    ) -> io::Result<Daily> {
        let day = today();
        let file = open(dir, &stem, ext, day)?;
        Ok(Daily {
            dir: dir.to_owned(),
            stem,
            ext,
            today,
            day,
            file: Some((day, file)),
            line: Vec::new(),
        })
    }

    fn write_line(&mut self) -> io::Result<()> {
        let mut file = match self.file.take() {
            Some((day, file)) if day == self.day => file,
            _ => open(&self.dir, &self.stem, self.ext, self.day)?,
        };
        file.write_all(&self.line)?;
        self.file = Some((self.day, file));
        Ok(())
    }
}

impl Write for Daily {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut taken = 0;
        for piece in buf.split_inclusive(|&b| b == b'\n') {
            if self.line.is_empty() {
                self.day = (self.today)();
            }
            self.line.extend_from_slice(piece);
            if piece.ends_with(b"\n") {
                let written = self.write_line();
                // A line that couldn't be written is dropped.
                self.line.clear();
                if let Err(e) = written {
                    // `Write`: an error means nothing of `buf` was taken.
                    return if taken == 0 {
                        Err(e)
                    } else {
                        Ok(taken + piece.len())
                    };
                }
            }
            taken += piece.len();
        }
        Ok(buf.len())
    }

    /// Complete lines are already with the OS.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The exporters drop their writer on shutdown but don't sync one they didn't open.
impl Drop for Daily {
    fn drop(&mut self) {
        if let Some((_, file)) = &self.file {
            let _ = file.sync_data();
        }
    }
}

/// Opens a day's file for appending, ending the partial line a killed process may have left. Two
/// processes doing that at once can leave an empty line, so readers skip those.
fn open(dir: &Path, stem: &str, ext: &str, day: Date) -> io::Result<File> {
    let path = dir.join(format!("{stem}-{day}.{ext}"));
    let append = || OpenOptions::new().create(true).append(true).open(&path);
    let mut file = append().or_else(|e| {
        // Another process may have deleted the folder of a run that was idle for long.
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e);
        }
        std::fs::create_dir_all(dir)?;
        append()
    })?;
    if file.metadata()?.len() > 0 {
        // An append handle can't read.
        let mut read = File::open(&path)?;
        read.seek(SeekFrom::End(-1))?;
        let mut last = [0];
        read.read_exact(&mut last)?;
        if last != *b"\n" {
            file.write_all(b"\n")?;
        }
    }
    Ok(file)
}

/// Deletes `service`'s telemetry files dated more than `keep_days` before `today`.
pub(crate) fn prune(dir: &Path, service: &str, today: Date, keep_days: impl Into<i64>) {
    let keep_days = keep_days.into();
    for signal in ["traces", "metrics", "logs"] {
        let stem = format!("{service}-{signal}");
        prune_files(dir, &stem, "jsonl", today, keep_days);
    }
}

/// Deletes the files `<stem>-<day>.<ext>` in `dir` dated more than `keep_days` before `today`.
/// Failures are ignored: the next prune tries again.
pub(crate) fn prune_files(
    dir: &Path,
    stem: &str,
    ext: &str,
    today: Date,
    keep_days: impl Into<i64>,
) {
    let oldest = oldest_kept(today, keep_days);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let day = name.to_str().and_then(|name| {
            let day = name.strip_prefix(stem)?.strip_prefix('-')?;
            let day = day.strip_suffix(ext)?.strip_suffix('.')?;
            day.parse::<Date>().ok()
        });
        if day.is_some_and(|day| day < oldest) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use jiff::civil::{Date, date};

    /// A `Daily` for `dir/x-<day>.jsonl` whose day is whatever the returned cell holds.
    fn daily(dir: &Path, first: Date) -> (Daily, Arc<Mutex<Date>>) {
        let day = Arc::new(Mutex::new(first));
        let clock = day.clone();
        let today = Box::new(move || *clock.lock().unwrap());
        (Daily::with_clock(dir, "x".into(), today).unwrap(), day)
    }

    fn read(dir: &Path, day: &str) -> String {
        std::fs::read_to_string(dir.join(format!("x-{day}.jsonl"))).unwrap()
    }

    #[test]
    fn a_line_never_spans_two_days() {
        let dir = tempfile::tempdir().unwrap();
        let (mut file, day) = daily(dir.path(), date(2026, 12, 1));
        file.write_all(b"{\"a\":").unwrap();
        *day.lock().unwrap() = date(2026, 12, 2);
        file.write_all(b"1}\n{\"b\":2}\n").unwrap();
        assert_eq!(read(dir.path(), "2026-12-01"), "{\"a\":1}\n");
        assert_eq!(read(dir.path(), "2026-12-02"), "{\"b\":2}\n");
    }

    #[test]
    fn a_partial_last_line_is_ended_before_appending() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x-2026-12-01.jsonl"), "{\"x\":").unwrap();
        let (mut file, _) = daily(dir.path(), date(2026, 12, 1));
        file.write_all(b"{\"y\":1}\n").unwrap();
        let text = read(dir.path(), "2026-12-01");
        assert_eq!(text, "{\"x\":\n{\"y\":1}\n");
        serde_json::from_str::<serde_json::Value>(text.lines().last().unwrap()).unwrap();
    }

    #[test]
    fn two_writers_never_interleave_lines() {
        const LINES: usize = 2000;
        let dir = tempfile::tempdir().unwrap();
        // Both opened before either writes, with a fixed day so midnight can't split them.
        let writers = ['a', 'b'].map(|c| (c, daily(dir.path(), date(2026, 12, 1)).0));
        std::thread::scope(|scope| {
            for (c, mut file) in writers {
                scope.spawn(move || {
                    let line = format!("{{\"w\":\"{}\"}}\n", c.to_string().repeat(2000));
                    // Split, as a caller may write a line in pieces.
                    let (head, tail) = line.as_bytes().split_at(700);
                    for _ in 0..LINES {
                        file.write_all(head).unwrap();
                        file.write_all(tail).unwrap();
                    }
                });
            }
        });
        let path = std::fs::read_dir(dir.path()).unwrap().next().unwrap();
        let text = std::fs::read_to_string(path.unwrap().path()).unwrap();
        assert_eq!(text.lines().count(), 2 * LINES);
        for line in text.lines() {
            let value: serde_json::Value = serde_json::from_str(line).unwrap();
            let w = value["w"].as_str().unwrap();
            assert!(w.len() == 2000 && w.chars().all(|c| w.starts_with(c)));
        }
    }

    /// A file that can't be opened: a folder where the day's file would be.
    fn block(dir: &Path, day: &str) {
        std::fs::create_dir(dir.join(format!("x-{day}.jsonl"))).unwrap();
    }

    #[test]
    fn a_line_that_cannot_be_written_is_dropped_and_the_next_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        block(dir.path(), "2026-12-02");
        let (mut file, day) = daily(dir.path(), date(2026, 12, 1));
        *day.lock().unwrap() = date(2026, 12, 2);
        assert!(file.write(b"lost\n").is_err());
        *day.lock().unwrap() = date(2026, 12, 1);
        file.write_all(b"kept\n").unwrap();
        assert_eq!(read(dir.path(), "2026-12-01"), "kept\n");
    }

    /// A failure after the first line of a buffer reports what was taken, as `Write` requires.
    #[test]
    fn a_failure_after_some_lines_reports_how_far_it_got() {
        let dir = tempfile::tempdir().unwrap();
        block(dir.path(), "2026-12-02");
        // Opening, then one line of day 1, then a line of day 2.
        let mut days = [1, 1, 2].into_iter();
        let today = Box::new(move || date(2026, 12, days.next().unwrap_or(1)));
        let mut file = Daily::with_clock(dir.path(), "x".into(), today).unwrap();
        assert_eq!(file.write(b"one\ntwo\nthree\n").unwrap(), 8);
        file.write_all(b"three\n").unwrap();
        assert_eq!(read(dir.path(), "2026-12-01"), "one\nthree\n");
    }

    #[test]
    fn a_day_going_back_moves_to_that_days_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x-2026-12-04.jsonl"), "old\n").unwrap();
        let (mut file, day) = daily(dir.path(), date(2026, 12, 5));
        file.write_all(b"five\n").unwrap();
        *day.lock().unwrap() = date(2026, 12, 4);
        file.write_all(b"four\n").unwrap();
        assert_eq!(read(dir.path(), "2026-12-05"), "five\n");
        assert_eq!(read(dir.path(), "2026-12-04"), "old\nfour\n");
    }

    #[test]
    fn a_deleted_folder_is_made_again() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("run");
        std::fs::create_dir(&dir).unwrap();
        let (mut file, day) = daily(&dir, date(2026, 12, 1));
        file.write_all(b"one\n").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        *day.lock().unwrap() = date(2026, 12, 20);
        file.write_all(b"two\n").unwrap();
        assert_eq!(read(&dir, "2026-12-20"), "two\n");
    }

    #[test]
    fn prune_keeps_14_days_of_this_service_only() {
        let dir = tempfile::tempdir().unwrap();
        let today = date(2026, 12, 20);
        let name = |service: &str, kind: &str, back: i32| {
            let day = today.checked_sub(jiff::Span::new().days(back)).unwrap();
            format!("{service}-{kind}-{day}.jsonl")
        };
        let mut kept = Vec::new();
        let mut gone = Vec::new();
        for kind in ["traces", "metrics", "logs"] {
            for back in 0..=15 {
                let list = if back > 14 { &mut gone } else { &mut kept };
                list.push(name("x", kind, back));
            }
        }
        // Another service whose name starts the same, a readable log, and a file of ours that
        // isn't one of the three signals.
        kept.push(name("x-gui", "traces", 30));
        kept.push("x.log.2020-01-01".into());
        kept.push(name("x", "other", 30));
        for file in kept.iter().chain(&gone) {
            std::fs::write(dir.path().join(file), "").unwrap();
        }
        prune(dir.path(), "x", today, KEEP_DAYS);
        for file in kept {
            assert!(dir.path().join(&file).exists(), "{file} was deleted");
        }
        for file in gone {
            assert!(!dir.path().join(&file).exists(), "{file} was kept");
        }
    }

    #[test]
    fn file_names_match_the_apps() {
        for service in ["pcpaneld", "appd", "alt-tab"] {
            let dir = tempfile::tempdir().unwrap();
            let stem = format!("{service}-traces");
            Daily::with_clock(dir.path(), stem, Box::new(|| date(2026, 12, 15))).unwrap();
            assert!(
                dir.path()
                    .join(format!("{service}-traces-2026-12-15.jsonl"))
                    .exists()
            );
        }
    }
}
