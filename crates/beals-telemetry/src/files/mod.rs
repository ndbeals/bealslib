//! The files a run writes in its log folder: where they are, what they are called, by which clock a
//! new one starts each day, and which old ones go.

mod daily;
mod run;

use std::io;
use std::path::PathBuf;

pub use daily::KEEP_DAYS;
use daily::{Clock, Name};
pub(crate) use daily::{Daily, local_date};

use crate::options::{Files, Options};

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

    /// Opens `<stem>-<day>.<ext>` in the run's folder.
    pub(crate) fn in_run(&self, stem: &str, ext: &str) -> io::Result<Daily> {
        let run = run::folder(&self.dir, self.keep_days)?;
        run::writer_at(&run, stem, ext, self.keep_days, Box::new(local_date))
    }
}
