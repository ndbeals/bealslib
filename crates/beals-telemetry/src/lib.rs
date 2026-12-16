//! Traces, metrics and logs as OTLP JSON files: what the owner's apps share.

mod daily;
mod flush;
mod options;
mod panic;
mod pipeline;
mod readable;
mod tee;

pub use daily::KEEP_DAYS;
pub use flush::{FlushReport, flush};
pub use options::Options;
pub use panic::{PanicMessages, install_panic_hook};
#[cfg(any(test, feature = "testing"))]
pub use pipeline::{Recorded, in_memory};
pub use pipeline::{METRICS, Telemetry, TelemetryError, meter, not_metrics, start};
pub use readable::{LogError, Readable, SetLevel, Stderr, init_logging};
