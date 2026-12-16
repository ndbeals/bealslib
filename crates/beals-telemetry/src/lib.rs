//! Traces, metrics and logs as OTLP JSON files: what the owner's apps share.

mod daily;
mod options;

pub use daily::KEEP_DAYS;
pub use options::Options;
