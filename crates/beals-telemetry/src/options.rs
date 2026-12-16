//! What a process records and where.

use std::path::PathBuf;

/// What a process records and where.
pub struct Options {
    /// `service.name`, and the start of the file names.
    pub service: &'static str,
    /// The prefix of this app's `tracing` targets (`pcpanel`, `alt_tab`, ...).
    pub target_prefix: &'static str,
    /// The prefix of this app's environment variables (`PCPANEL`, ...).
    pub env_prefix: &'static str,
    /// `service.version`.
    pub version: &'static str,
    /// Where the readable log and the OTLP files go.
    pub log_dir: PathBuf,
    /// Where the app keeps its data.
    pub data_dir: PathBuf,
    /// Resource attributes added to every signal.
    pub attributes: Vec<opentelemetry::KeyValue>,
    /// Targets whose events are kept out of the readable log's shared copies.
    pub private_targets: Vec<&'static str>,
    /// Whether to write metrics: a process that ends before a collection doesn't.
    pub metrics: bool,
    /// Whether to record this process's memory, handles, threads and CPU time.
    pub process_gauges: bool,
    /// Whether to write the OTLP `.jsonl` files to `log_dir`. The readable log is set up by
    /// [`init_logging`](crate::init_logging) and is not covered.
    pub local_files: bool,
    /// Where to send telemetry, or `None` to send none.
    #[cfg(feature = "delivery")]
    pub delivery: Option<crate::Delivery>,
}

impl Options {
    /// Options with metrics and local files on, and no extra attributes or process gauges.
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
            env_prefix,
            version,
            log_dir: log_dir.into(),
            data_dir: data_dir.into(),
            attributes: Vec::new(),
            private_targets: Vec::new(),
            metrics: true,
            process_gauges: false,
            local_files: true,
            #[cfg(feature = "delivery")]
            delivery: None,
        }
    }
}
