//! Writes what is pending, within one deadline: at the end, which also stops recording, or after a
//! panic, which doesn't.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::pipeline::{PROVIDERS, Providers};
use crate::readable::{GUARDS, write_queued_lines};

/// What [`flush`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushReport {
    /// Everything pending was written.
    Flushed,
    /// The limit passed first. What wasn't exported yet, or was still waiting for the readable log's own
    /// thread, may be lost; the shutdown goes on in the background.
    TimedOut,
    /// Telemetry wasn't started (or is off): only the readable log's off-thread writers were
    /// drained.
    NotStarted,
    /// An earlier call flushed, or is flushing.
    AlreadyFlushed,
}

/// Whether `flush` has run, so later calls return at once.
static FLUSHED: AtomicBool = AtomicBool::new(false);

/// Writes what's pending and stops recording: spans, logs, then the metrics and the readable log's
/// off-thread writers at the same time, as either can hang. Returns within `limit` whatever they do. Only the first call after [`start`](crate::start) does anything;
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
    let shutdown = move || shut_down(providers, started, limit);
    let in_time = match on_a_thread("telemetry-flush", shutdown) {
        None => shutdown() && started.elapsed() <= limit,
        // On a timeout the thread is left running: it can't be stopped, and it may still finish.
        Some(finished) => finished
            .recv_timeout(limit.saturating_sub(started.elapsed()))
            .unwrap_or(false),
    };
    match (providers, in_time) {
        (None, _) => FlushReport::NotStarted,
        (Some(_), true) => FlushReport::Flushed,
        (Some(_), false) => FlushReport::TimedOut,
    }
}

/// Runs `work` on a thread of its own, and gives where its result arrives. `None` without a thread to
/// spare: then `work` doesn't run.
fn on_a_thread<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<mpsc::Receiver<T>> {
    let (done, finished) = mpsc::channel();
    let run = move || {
        EXPORTING.set(true);
        let _ = done.send(work());
    };
    let spawned = thread::Builder::new().name(name.into()).spawn(run);
    spawned.is_ok().then_some(finished)
}

/// Whether the readable log's lines and the metrics were all written in time.
fn shut_down(providers: Option<&'static Providers>, started: Instant, limit: Duration) -> bool {
    let remaining = || limit.saturating_sub(started.elapsed());
    if let Some(providers) = providers {
        let _ = providers.tracer.shutdown_with_timeout(remaining());
        let _ = providers.logger.shutdown_with_timeout(remaining());
    }
    // Beside the readable log: a console can hang, and so can this. SDK 0.33.1 ignores a timeout here.
    let meters = providers.map(|providers| {
        let shutdown = move || drop(providers.meters.shutdown());
        (shutdown, on_a_thread("telemetry-meter", shutdown))
    });
    let logged = write_queued_lines(remaining());
    // Dropped outside the lock: a guard waits for its writer, but gives up after about a second.
    let guards = std::mem::take(&mut *GUARDS.lock().unwrap_or_else(PoisonError::into_inner));
    drop(guards);
    let exported = match meters {
        None => true,
        Some((_, Some(exported))) => exported.recv_timeout(remaining()).is_ok(),
        // Without a thread to spare, after the log: waiting for that ends at the limit.
        Some((shutdown, None)) => {
            shutdown();
            true
        }
    };
    logged && exported
}

thread_local! {
    /// Whether this thread is one that [`flush`] or [`export`] started, so that a panic on it
    /// doesn't start another.
    static EXPORTING: Cell<bool> = const { Cell::new(false) };
}

/// How many [`export`]s can be under way. More than that many panics at once means that the
/// exporters are stuck, and another thread waiting for them would do nothing.
const MOST_EXPORTS: usize = 16;

/// How long after one panic wrote the metrics the next one does. They are totals, so each write
/// repeats them all.
const METRICS_EVERY: Duration = Duration::from_secs(10);

/// When a panic last wrote the metrics. Locked while one does.
static METRICS_WRITTEN: Mutex<Option<Instant>> = Mutex::new(None);

/// Counts an [`export`] until it's dropped.
struct Export;

impl Export {
    fn start() -> Option<Export> {
        let export = UNDER_WAY.fetch_add(1, Ordering::SeqCst);
        // Made even when it's refused, so that its drop takes the count back.
        let started = Export;
        (export < MOST_EXPORTS).then_some(started)
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        UNDER_WAY.fetch_sub(1, Ordering::SeqCst);
    }
}

static UNDER_WAY: AtomicUsize = AtomicUsize::new(0);

/// Writes what's pending, and goes on recording: the readable log's off-thread writers, logs, spans,
/// and the metrics unless a panic just did. Returns within `limit` whatever they do. For the panic
/// hook: what it can't write stays pending, and nothing it does can panic on this thread or wait for
/// this thread.
pub(crate) fn export(limit: Duration) {
    if EXPORTING.get() {
        return;
    }
    let started = Instant::now();
    let remaining = || limit.saturating_sub(started.elapsed());
    let exported = start_export();
    // On this thread, so that the readable log is written even when the exporters are stuck.
    write_queued_lines(remaining());
    if let Some(exported) = exported {
        // On a timeout the thread is left running, as in `flush`.
        let _ = exported.recv_timeout(remaining());
    }
}

/// Starts a thread that flushes the providers, and says when it's done: SDK 0.33.1 gives a flush of
/// spans or logs 5 s, and one of metrics no limit. `None` if there's nothing to wait for. Without a
/// thread, everything stays pending: calling the SDK here could wait for ever.
fn start_export() -> Option<mpsc::Receiver<()>> {
    // The SDK's export threads are the ones that suppress telemetry. They can't answer a flush
    // while they wait here.
    if opentelemetry::Context::is_current_telemetry_suppressed() {
        return None;
    }
    let providers = PROVIDERS.get()?;
    let under_way = Export::start()?;
    on_a_thread("telemetry-export", move || {
        let _under_way = under_way;
        let _ = providers.logger.force_flush();
        let _ = providers.tracer.force_flush();
        // Not while another one waits for them: a stuck metrics exporter would keep every thread.
        if let Ok(mut written) = METRICS_WRITTEN.try_lock()
            && written.is_none_or(|at| at.elapsed() >= METRICS_EVERY)
        {
            let _ = providers.meters.force_flush();
            *written = Some(Instant::now());
        }
    })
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

    /// Makes a flush of the metrics call their exporter, which it doesn't without any.
    fn start_with_a_metric(dir: &Path) {
        start(dir);
        crate::meter().u64_counter("some").build().add(1, &[]);
    }

    /// A panic on a thread that exports must not start another, and so on for ever.
    #[test]
    fn an_exporting_thread_starts_no_export() {
        let dir = tempfile::tempdir().unwrap();
        SLOW_METRICS.store(true, Ordering::SeqCst);
        start_with_a_metric(dir.path());
        EXPORTING.set(true);
        let started = Instant::now();
        export(Duration::from_secs(5));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// Stuck metrics keep one thread, however many panics there are.
    #[test]
    fn stuck_metrics_keep_one_thread() {
        let dir = tempfile::tempdir().unwrap();
        SLOW_METRICS.store(true, Ordering::SeqCst);
        start_with_a_metric(dir.path());
        for _ in 0..MOST_EXPORTS + 4 {
            export(Duration::from_millis(50));
        }
        let started = Instant::now();
        while UNDER_WAY.load(Ordering::SeqCst) > 1 {
            assert!(started.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_readable_log_is_written_without_an_export() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = start(dir.path());
        let readable = Readable {
            off_thread: true,
            ..Readable::new("app.log")
        };
        init_logging(&telemetry, readable).unwrap();
        UNDER_WAY.store(MOST_EXPORTS, Ordering::SeqCst);
        tracing::info!(target: "app::x", "a line");
        export(Duration::from_secs(5));
        assert_eq!(UNDER_WAY.load(Ordering::SeqCst), MOST_EXPORTS);
        let files = dir.path().read_dir().unwrap().map(|e| e.unwrap().path());
        let mut logs = files.filter(|p| p.to_string_lossy().contains("app.log"));
        let text = std::fs::read_to_string(logs.next().unwrap()).unwrap();
        assert!(text.contains("a line"), "{text}");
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
