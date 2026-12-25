//! The files a run writes in its log folder: where they are, what they are called, by which clock a
//! new one starts each day, and which old ones go.

mod daily;
mod run;

use std::io;
use std::path::PathBuf;

pub use daily::KEEP_DAYS;
use daily::{Clock, Name};
pub(crate) use daily::{Daily, Events, local_date};

use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::options::{Files, Options};

fn utc_date() -> Date {
    TimeZone::UTC.to_datetime(jiff::Timestamp::now()).date()
}

/// The readable log in a folder that several runs share.
fn readable(prefix: &str) -> Name {
    Name::new(format!("{prefix}."), "")
}

/// Where a run's files go, and for how long they stay.
#[derive(Clone)]
pub(crate) struct LogFiles {
    pub(crate) dir: PathBuf,
    pub(crate) layout: Files,
    /// Besides today's. `None` keeps them all.
    pub(crate) keep_days: Option<u32>,
}

impl LogFiles {
    pub(crate) fn of(options: &Options) -> LogFiles {
        LogFiles {
            dir: options.log_dir.clone(),
            layout: options.files,
            keep_days: options.keep_days,
        }
    }

    /// The run's own folder, once a file has needed it.
    pub(crate) fn run_dir(&self) -> Option<PathBuf> {
        match self.layout {
            Files::Daily => None,
            Files::PerRun => run::current(),
        }
    }

    /// Deletes `service`'s old OTLP files, those of a signal that this run doesn't write too. Old run
    /// folders are deleted as this run's is made.
    pub(crate) fn prune_otlp(&self, service: &str) {
        // Opening a file in a refused folder is an error, so nothing is said here.
        if let (Files::Daily, Some(days)) = (self.layout, self.keep_days)
            && crate::folder::check(&self.dir).is_ok()
        {
            daily::prune(&self.dir, service, local_date(), days);
        }
    }

    /// Opens the OTLP file of `signal` (`traces`, `metrics` or `logs`).
    pub(crate) fn otlp(&self, service: &str, signal: &str) -> io::Result<Daily> {
        match self.layout {
            Files::Daily => self.daily(daily::otlp(service, signal), Box::new(local_date)),
            Files::PerRun => self.in_run(signal, "jsonl"),
        }
    }

    fn daily(&self, name: Name, today: Clock) -> io::Result<Daily> {
        crate::folder::create(&self.dir)?;
        Daily::open(&self.dir, name, self.keep_days, today)
    }

    /// Opens the readable log. In the shared folder its day is UTC's, as it always was: with other
    /// names the files that are there would never be deleted.
    pub(crate) fn readable(&self, prefix: &str) -> io::Result<Events> {
        let file = match self.layout {
            Files::Daily => self.daily(readable(prefix), Box::new(utc_date)),
            Files::PerRun => self.in_run(prefix.strip_suffix(".log").unwrap_or(prefix), "log"),
        };
        file.map(Events)
    }

    /// Opens `<stem>-<day>.<ext>` in the run's folder.
    fn in_run(&self, stem: &str, ext: &str) -> io::Result<Daily> {
        let run = run::folder(&self.dir, self.keep_days)?;
        run::writer_at(&run, stem, ext, self.keep_days, Box::new(local_date))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write as _;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use jiff::civil::date;

    use super::*;

    /// Writes one event to the shared readable log on each of these days of December 2026.
    fn run(dir: &Path, prefix: &str, keep_days: Option<u32>, days: &[i8]) {
        let files = LogFiles {
            dir: dir.to_owned(),
            layout: Files::Daily,
            keep_days,
        };
        let day = Arc::new(Mutex::new(days[0]));
        let clock = Arc::clone(&day);
        let today = Box::new(move || date(2026, 12, *clock.lock().unwrap()));
        let mut log = Events(files.daily(readable(prefix), today).unwrap());
        for n in days {
            *day.lock().unwrap() = *n;
            log.write_all(format!("day {n}\n").as_bytes()).unwrap();
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn old_readable_files_go_at_the_start_and_at_each_new_day() {
        let dir = tempfile::tempdir().unwrap();
        // Few, and just written: neither the number nor the file's own time counts.
        for day in ["2020-01-01", "2026-12-07", "2026-12-08"] {
            fs::write(dir.path().join(format!("app.log.{day}")), "").unwrap();
        }
        run(dir.path(), "app.log", Some(2), &[10]);
        assert_eq!(
            names(dir.path()),
            ["app.log.2026-12-08", "app.log.2026-12-10"]
        );
        run(dir.path(), "app.log", Some(2), &[10, 11, 12]);
        let left = [
            "app.log.2026-12-10",
            "app.log.2026-12-11",
            "app.log.2026-12-12",
        ];
        assert_eq!(names(dir.path()), left);
    }

    #[test]
    fn a_second_run_on_the_same_day_adds_to_the_readable_file() {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            run(dir.path(), "app.log", Some(0), &[10]);
        }
        let text = fs::read_to_string(dir.path().join("app.log.2026-12-10")).unwrap();
        assert_eq!(text, "day 10\nday 10\n");
    }

    #[test]
    fn a_file_whose_name_is_not_exactly_a_logs_stays() {
        let dir = tempfile::tempdir().unwrap();
        let foreign = [
            "app-notes.txt",
            "app-traces-2020-01-01.jsonl",
            "app.2020-01-01.gz",
            "app.2020-01-01T10",
            "app.20200101",
            "app.log.2020-01-01",
            "app.notes",
            "appd.2020-01-01",
        ];
        for name in foreign {
            fs::write(dir.path().join(name), "").unwrap();
        }
        fs::write(dir.path().join("app.2020-01-01"), "").unwrap();
        run(dir.path(), "app", Some(0), &[10]);
        let left = names(dir.path());
        assert!(!left.contains(&"app.2020-01-01".to_owned()));
        for name in foreign {
            assert!(left.contains(&name.to_owned()), "{name} was deleted");
        }
    }
}
