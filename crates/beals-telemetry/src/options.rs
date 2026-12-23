//! What a process records and where.

use std::path::PathBuf;

/// How the files in [`Options::log_dir`] are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Files {
    /// Every run writes to the same files, one set per day: `<service>-traces-<day>.jsonl`,
    /// `-metrics-` and `-logs-`, by local date, and the readable log `<file_prefix>.<day>`, by UTC
    /// date.
    Daily,
    /// Each process makes a folder of its own, `<YYYY-MM-DD>_<HH-MM-SS>_<pid>` (local time), and
    /// never writes to another's. In it are `traces-<day>.jsonl`, `metrics-<day>.jsonl`,
    /// `logs-<day>.jsonl` and the readable log `<stem>-<day>.log`, where the stem is
    /// `file_prefix` without a `.log` at its end. All of them start a new file at local midnight.
    /// The folder is made when the first file needs it: see
    /// [`Telemetry::run_dir`](crate::Telemetry::run_dir).
    PerRun,
}

/// What a process records and where.
pub struct Options {
    /// `service.name`, and the start of the file names.
    pub service: &'static str,
    /// The prefix of this app's `tracing` targets (`my_app`, ...). A raw string prefix, not a path:
    /// `app` also matches `apple::x`; `app::` matches only app's modules, not events logged under
    /// the crate-root target `app`.
    pub target_prefix: &'static str,
    /// More prefixes of `tracing` targets that telemetry takes, as `target_prefix` does: `beals_` for what
    /// the shared crates log about their files and IPC, say. Their messages can hold paths, which are then
    /// written and sent too. This crate's own lines are never taken. [`Readable::file_own_only`](crate::Readable::file_own_only) doesn't look at these.
    pub extra_targets: Vec<&'static str>,
    /// The prefix of this app's environment variables (`MY_APP`, ...).
    pub env_prefix: &'static str,
    /// `service.version`.
    pub version: &'static str,
    /// Where the readable log and the OTLP files go. Reached by plain path, as `data_dir` is,
    /// so a root process on Unix uses either only if nobody else can change it or a folder on the way
    /// (with `sudo`, it can be the user's own): it would follow symlinks they planted. For a log
    /// folder it refuses, [`start`](crate::start) fails or goes on without the files, and there is no
    /// readable log file; for a data folder, nothing is sent or deleted. A folder its group can write
    /// to is refused too, and on macOS one with any ACL entry that allows something. What was in a
    /// folder before it became root's alone isn't checked.
    pub log_dir: PathBuf,
    /// Where the app keeps its data. An empty path means that it has no data folder: then no spool is
    /// opened, purged or sent, and no install ID is written. (It is never the current folder.)
    pub data_dir: PathBuf,
    /// Resource attributes added to every signal.
    pub attributes: Vec<opentelemetry::KeyValue>,
    /// Targets whose events are kept out of the readable log's shared copies. A target is private
    /// if it equals an entry or is a child of one: with `app::console` listed, `app::console::x` is
    /// private and `app::consolex` is not.
    pub private_targets: Vec<&'static str>,
    /// Whether to write metrics: a process that ends before a collection doesn't.
    pub metrics: bool,
    /// Whether to record this process's memory, handles, threads and CPU time. A number
    /// the OS doesn't give isn't recorded; only Windows and Linux give any so far (`beals_platform::process_stats`).
    pub process_gauges: bool,
    /// Whether to write the OTLP `.jsonl` files to `log_dir`. The readable log is set up by
    /// [`init_logging`](crate::init_logging) and is not covered. If `log_dir` can't be written to,
    /// telemetry is still sent: see [`Telemetry::lost_files`](crate::Telemetry::lost_files).
    pub local_files: bool,
    /// One set of files a day, or a folder for each run. Holds for the readable log too.
    pub files: Files,
    /// How many days of files to keep besides today's, or `None` to keep them all. Holds for the
    /// readable log too. With [`Files::PerRun`] a run's folder goes once its newest file is older
    /// than that, and than 1 day if this is 0. Only folders directly in `log_dir` whose names are
    /// exactly a run's are deleted, never a link or this process's own.
    pub keep_days: Option<u32>,
    /// Where to send telemetry, or `None` to send none.
    #[cfg(feature = "delivery")]
    pub delivery: Option<crate::Delivery>,
}

impl Options {
    /// Options with metrics and local files on, one set of files a day kept for
    /// [`KEEP_DAYS`](crate::KEEP_DAYS), and no extra targets, attributes or process
    /// gauges.
    pub fn new(
        service: &'static str,
        target_prefix: &'static str,
        env_prefix: &'static str,
        version: &'static str,
        log_dir: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
    ) -> Options {
        Options {
            service,
            target_prefix,
            extra_targets: Vec::new(),
            env_prefix,
            version,
            log_dir: log_dir.into(),
            data_dir: data_dir.into(),
            attributes: Vec::new(),
            private_targets: Vec::new(),
            metrics: true,
            process_gauges: false,
            local_files: true,
            files: Files::Daily,
            keep_days: Some(crate::KEEP_DAYS.unsigned_abs()),
            #[cfg(feature = "delivery")]
            delivery: None,
        }
    }
}
