//! Gauges of this process's memory, handles, threads and CPU time, read when metrics are collected.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use beals_platform::{ProcessStats, process_stats};
use opentelemetry::KeyValue;
use opentelemetry::metrics::Meter;

/// Adds the instruments to `meter`. What can't be read isn't recorded: a 0 would look like a reading.
pub(crate) fn register(meter: &Meter) {
    let gauge = |name: &'static str, unit: &'static str, read: fn(ProcessStats) -> Option<u64>| {
        meter
            .u64_observable_gauge(name)
            .with_unit(unit)
            .with_callback(move |o| {
                if let Some(value) = read(stats()) {
                    o.observe(value, &[]);
                }
            })
            .build();
    };
    gauge("process.memory.working_set", "By", |s| s.memory);
    gauge("process.memory.peak_working_set", "By", |s| s.peak_memory);
    gauge("process.memory.private", "By", |s| s.private_memory);
    gauge("process.handles", "{handle}", |s| s.handles);
    gauge("process.gdi_objects", "{object}", |s| s.gdi_objects);
    gauge("process.user_objects", "{object}", |s| s.user_objects);
    gauge("process.threads", "{thread}", |s| s.threads);
    meter
        .u64_observable_counter("process.cpu.time")
        .with_unit("ms")
        .with_callback(|o| {
            let s = stats();
            for (time, mode) in [(s.cpu_user, "user"), (s.cpu_kernel, "kernel")] {
                if let Some(ms) = time.and_then(millis) {
                    o.observe(ms, &[KeyValue::new("mode", mode)]);
                }
            }
        })
        .build();
}

/// Read once for all the instruments of a collection, which ask right after each other: on Windows a read
/// lists every process. Nothing on an OS without a backend.
fn stats() -> ProcessStats {
    static LAST: Mutex<Option<(Instant, ProcessStats)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    match *last {
        Some((at, stats)) if at.elapsed() < Duration::from_secs(1) => stats,
        _ => {
            let stats = process_stats().unwrap_or_default();
            *last = Some((Instant::now(), stats));
            stats
        }
    }
}

fn millis(time: Duration) -> Option<u64> {
    time.as_millis().try_into().ok()
}
