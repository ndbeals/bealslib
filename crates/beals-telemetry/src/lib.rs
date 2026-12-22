//! Traces, metrics and logs as OTLP JSON files: what the owner's apps share.
//!
#![cfg_attr(feature = "delivery", doc = include_str!("../README.md"))]

mod daily;
#[cfg(feature = "delivery")]
mod delivery;
mod flush;
mod options;
mod panic;
mod parent;
mod pipeline;
#[cfg(windows)]
mod process_win;
mod propagate;
mod readable;
mod run;
mod tee;

pub use daily::KEEP_DAYS;
#[cfg(feature = "delivery")]
pub use delivery::{Delivery, install_id, mark_notice_seen, notice_pending};
pub use flush::{FlushReport, flush};
pub use options::{Files, Options};
pub use panic::{PanicMessages, install_panic_hook, withhold_panic_messages};
pub use parent::{__take_parent, Parent, TRACEPARENT};
pub use pipeline::{METRICS, Telemetry, TelemetryError, meter, not_metrics, start};
#[cfg(any(test, feature = "testing"))]
pub use pipeline::{Recorded, in_memory};
pub use propagate::{current_traceparent, pass_trace, set_parent, span_event};
pub use readable::{LogError, Readable, SetLevel, Stderr, init_logging};
