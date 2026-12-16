//! Writes what is pending and stops recording, within one deadline.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::pipeline::{PROVIDERS, Providers};
use crate::readable::GUARDS;

/// What [`flush`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushReport {
    /// Everything pending was written.
    Flushed,
    /// The limit passed first. What wasn't exported yet may be lost; the shutdown goes on in the
    /// background.
    TimedOut,
    /// Telemetry wasn't started (or is off): only the readable log's off-thread writers were
    /// drained.
    NotStarted,
    /// An earlier call flushed, or is flushing.
    AlreadyFlushed,
}

/// Whether `flush` has run, so later calls return at once.
static FLUSHED: AtomicBool = AtomicBool::new(false);

/// Writes what's pending and stops recording: spans, logs, then the readable log's off-thread
/// writers, then metrics (whose shutdown can stall, so nothing waits behind it). Returns within
/// `limit` whatever they do. Only the first call after [`start`](crate::start) does anything;
/// telemetry records nothing after it. Before `start` (or with telemetry off), it only drains the
/// off-thread writers.
pub fn flush(limit: Duration) -> FlushReport {
    let providers = PROVIDERS.get();
    // Not set before `start`, so a later flush still shuts the providers down.
    if providers.is_some() && FLUSHED.swap(true, Ordering::SeqCst) {
        return FlushReport::AlreadyFlushed;
    }
    // Measured from the start rather than as an `Instant` deadline, which `Duration::MAX` overflows.
    let started = Instant::now();
    let (done, finished) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("telemetry-flush".into())
        .spawn(move || {
            shut_down(providers, started, limit);
            let _ = done.send(());
        });
    let in_time = if spawned.is_err() {
        shut_down(providers, started, limit);
        started.elapsed() <= limit
    } else {
        // On a timeout the thread is left running: it can't be stopped, and it may still finish.
        finished
            .recv_timeout(limit.saturating_sub(started.elapsed()))
            .is_ok()
    };
    match (providers, in_time) {
        (None, _) => FlushReport::NotStarted,
        (Some(_), true) => FlushReport::Flushed,
        (Some(_), false) => FlushReport::TimedOut,
    }
}

fn shut_down(providers: Option<&Providers>, started: Instant, limit: Duration) {
    let remaining = || limit.saturating_sub(started.elapsed());
    if let Some(providers) = providers {
        let _ = providers.tracer.shutdown_with_timeout(remaining());
        let _ = providers.logger.shutdown_with_timeout(remaining());
    }
    // Before the meters: their shutdown can stall, and the readable lines must not wait behind it.
    // Dropped outside the lock: each guard can wait about a second for its writer.
    let guards = std::mem::take(&mut *GUARDS.lock().unwrap_or_else(PoisonError::into_inner));
    drop(guards);
    if let Some(providers) = providers {
        // The guards are gone by now, so anything logged during this shutdown (the SDK's own
        // warnings, the drain's) no longer reaches the readable file.
        // SDK 0.33.1 ignores the timeout here, which is why this runs on a helper thread.
        let _ = providers.meters.shutdown();
    }
}

#[cfg(test)]
mod tests {
    // `flush` and the pipeline are process-wide, so each test relies on nextest running it in a
    // process of its own.
    use std::path::Path;

    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::registry;

    use super::*;
    use crate::pipeline::{Telemetry, slow::SLOW_METRICS, start_with};
    use crate::{Options, Readable, init_logging};

    fn start(dir: &Path) -> Telemetry {
        let options = Options::new("appd", "app", "APP", "1.2.3", dir, dir.join("data"));
        start_with(options, |_| None).unwrap()
    }

    #[test]
    fn flush_returns_within_its_limit_when_metrics_block() {
        let dir = tempfile::tempdir().unwrap();
        SLOW_METRICS.store(true, Ordering::SeqCst);
        start(dir.path());
        let started = Instant::now();
        assert_eq!(flush(Duration::from_millis(500)), FlushReport::TimedOut);
        let took = started.elapsed();
        assert!(took < Duration::from_secs(1), "took {took:?}");
    }

    #[test]
    fn readable_lines_do_not_wait_for_a_stalled_metrics_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        SLOW_METRICS.store(true, Ordering::SeqCst);
        let telemetry = start(dir.path());
        let readable = Readable {
            off_thread: true,
            ..Readable::new("app.log")
        };
        init_logging(&telemetry, readable).unwrap();
        for n in 0..100 {
            tracing::info!(target: "app::x", "line {n}");
        }
        assert_eq!(flush(Duration::from_millis(500)), FlushReport::TimedOut);
        let file = dir
            .path()
            .read_dir()
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains("app.log"))
            .unwrap();
        let text = std::fs::read_to_string(file).unwrap();
        assert_eq!(text.lines().count(), 100, "{text}");
        // The writers were already stopped, though the metrics shutdown is still stalled.
        assert!(GUARDS.lock().unwrap().is_empty());
    }

    #[test]
    fn second_flush_returns_at_once() {
        let dir = tempfile::tempdir().unwrap();
        start(dir.path());
        flush(Duration::from_secs(2));
        let started = Instant::now();
        assert_eq!(flush(Duration::from_secs(2)), FlushReport::AlreadyFlushed);
        let took = started.elapsed();
        assert!(took < Duration::from_millis(250), "took {took:?}");
    }

    #[test]
    fn flush_before_start_is_not_started() {
        assert_eq!(flush(Duration::from_secs(1)), FlushReport::NotStarted);
        // And it doesn't use up the one flush.
        let dir = tempfile::tempdir().unwrap();
        start(dir.path());
        assert_eq!(flush(Duration::from_secs(2)), FlushReport::Flushed);
    }

    #[test]
    fn flush_before_start_drains_the_off_thread_log() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = Telemetry::off(dir.path().to_owned(), "app", vec![]);
        let readable = Readable {
            off_thread: true,
            ..Readable::new("app.log")
        };
        init_logging(&telemetry, readable).unwrap();
        for n in 0..100 {
            tracing::info!(target: "app::x", "line {n}");
        }
        assert_eq!(flush(Duration::from_secs(2)), FlushReport::NotStarted);
        assert!(GUARDS.lock().unwrap().is_empty());
        let file = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let text = std::fs::read_to_string(file).unwrap();
        assert_eq!(text.lines().count(), 100, "{text}");
    }

    #[test]
    fn flush_writes_pending_spans() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = start(dir.path());
        tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
            tracing::info_span!(target: "app::x", "pending-span").in_scope(|| {});
        });
        assert_eq!(flush(Duration::from_secs(2)), FlushReport::Flushed);
        let today = jiff::ZonedDateTime::now().date();
        let traces = std::fs::read_to_string(dir.path().join(format!("appd-traces-{today}.jsonl")));
        let traces = traces.unwrap();
        assert!(traces.contains("pending-span"), "{traces}");
    }
}
