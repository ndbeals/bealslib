//! Sends panics to the log, and gets them written.

use std::cell::Cell;
use std::panic::PanicHookInfo;
use std::time::Duration;

use crate::flush::export;

/// The panic hook's target. Telemetry takes it at `error`, whatever the app's target prefix.
pub(crate) const PANIC_TARGET: &str = "beals_telemetry::panic";

/// How much of a panic the log shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicMessages {
    /// The message and where it happened.
    Full,
    /// Where it happened only: a message can hold private data, such as config text.
    LocationOnly,
}

/// Replaces the panic hook: each panic is logged at `error`, with its thread, and then everything
/// pending is written, because a panic can end the process right after: telemetry, and the readable
/// log's lines that are waiting for its own thread
/// ([`Readable::off_thread`](crate::Readable::off_thread)). Nothing is shut down, so a process that
/// catches the panic goes on recording, and its [`flush`](crate::flush) at the end works as ever.
///
/// The hook waits for at most `flush_limit`, whatever the exporters do. What isn't written by then
/// still will be if the process goes on.
///
/// If the panic does end the process, this can be lost:
/// - what wasn't written within `flush_limit`;
/// - the last 10 s of metrics, if an earlier panic wrote them in that time: each write repeats them
///   all, so panics in a loop don't;
/// - what is recorded after the hook, such as by a `Drop` during the unwinding or by other threads,
///   and spans that are still open. Call [`flush`](crate::flush) after a `catch_unwind` around
///   `main`'s work to keep them.
///
/// A panic on one of the SDK's export threads (in the callback of an observable instrument, say)
/// only reaches the readable log, and that signal isn't exported again.
pub fn install_panic_hook(messages: PanicMessages, flush_limit: Duration) {
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let messages = if WITHHELD.get() {
            PanicMessages::LocationOnly
        } else {
            messages
        };
        tracing::error!(target: PANIC_TARGET, thread = ?thread.name(), "panic: {}", describe(info, messages));
        export(flush_limit);
    }));
}

thread_local! {
    /// Whether this thread is in [`withhold_panic_messages`].
    static WITHHELD: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f`, and logs a panic in it as [`PanicMessages::LocationOnly`] does, whatever
/// [`install_panic_hook`] was given: for code whose panic messages can hold private data, such as a
/// parser of settings with passwords in them. Calls can be nested, and a panic that leaves `f` ends
/// it too.
///
/// It covers this thread while `f` runs, so not a thread or task that `f` starts, and not a future
/// that `f` makes: that runs when it's polled, later. Call it inside those instead.
///
/// Only the hook's message is withheld. The panic's payload, which `catch_unwind` or a thread's
/// `join` gives, still has it.
///
/// ```
/// let parsed = beals_telemetry::withhold_panic_messages(|| "42".parse::<u32>());
/// assert_eq!(parsed, Ok(42));
/// ```
pub fn withhold_panic_messages<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            WITHHELD.set(self.0);
        }
    }
    let _restore = Restore(WITHHELD.replace(true));
    f()
}

/// What a panic says: its message (unless withheld) and where it happened.
fn describe(info: &PanicHookInfo<'_>, messages: PanicMessages) -> String {
    let message = match messages {
        PanicMessages::Full => info.payload_as_str().unwrap_or("no message"),
        PanicMessages::LocationOnly => "message withheld",
    };
    match info.location() {
        Some(at) => {
            let file = match messages {
                PanicMessages::Full => at.file().to_owned(),
                PanicMessages::LocationOnly => short_path(at.file()),
            };
            format!("{message} at {file}:{}:{}", at.line(), at.column())
        }
        None => message.to_owned(),
    }
}

/// A source path without what an absolute one starts with, which can hold the user's name. Kept is,
/// from the first of these that the path has:
///
/// - a dependency's own folder on: `foo-1.0/src/lib.rs` after `registry/src/<index>/`, and
///   `<repo>/<rev>/src/lib.rs` after `git/checkouts/`;
/// - the last `src` folder on (`src/foo.rs`), with the crate's folder if it is `crates/<name>/src`
///   (`foo/src/a.rs`);
/// - the file name.
///
/// Splits on `/` and `\`, and joins with `/`.
fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let last = parts.len() - 1;
    let marker = |marker: [&str; 2]| parts.windows(2).rposition(|pair| pair == marker);
    let registry = marker(["registry", "src"])
        .map(|i| i + 3)
        .filter(|&from| from <= last);
    // The repo's folder, a revision's in it, and a file.
    let git = marker(["git", "checkouts"])
        .map(|i| i + 2)
        .filter(|&from| from + 2 <= last);
    let src = || {
        let src = parts.iter().rposition(|p| *p == "src");
        let src = src.filter(|&i| i < last)?;
        let in_crates = src >= 2 && parts[src - 2] == "crates";
        Some(if in_crates { src - 1 } else { src })
    };
    let from = registry.max(git).or_else(src).unwrap_or(last);
    parts[from..].join("/")
}

#[cfg(test)]
mod tests {
    // The panic hook and the global subscriber are process-wide, so each test relies on nextest
    // running it in a process of its own.
    use std::path::Path;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;
    use crate::pipeline::{slow::SLOW_METRICS, start_with};
    use crate::{FlushReport, METRICS, Options, Readable, Telemetry, flush, init_logging};

    #[test]
    fn location_only_panic_hides_the_message() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = Telemetry::off(dir.path().to_owned(), "app", vec![]);
        init_logging(&telemetry, Readable::new("app.log")).unwrap();
        install_panic_hook(PanicMessages::LocationOnly, Duration::from_secs(1));
        let line = line!() + 1;
        let _ = std::panic::catch_unwind(|| panic!("secret-123"));
        let _ = std::panic::take_hook();
        let file = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let text = std::fs::read_to_string(file).unwrap();
        assert!(
            text.contains(&format!(" at beals-telemetry/src/panic.rs:{line}:")),
            "{text}"
        );
        assert!(!text.contains("secret-123"), "{text}");
    }

    /// A pipeline and a readable log with a thread of its own, both in `dir`, and the hook.
    fn start_all(dir: &Path, limit: Duration) {
        let options = Options::new("appd", "app", "APP", "1.2.3", dir, dir.join("data"));
        let telemetry = start_with(options, |_| None).unwrap();
        let readable = Readable {
            off_thread: true,
            ..Readable::new("app.log")
        };
        init_logging(&telemetry, readable).unwrap();
        install_panic_hook(PanicMessages::Full, limit);
    }

    /// What the file in `dir` with `part` in its name holds.
    fn text_of(dir: &Path, part: &str) -> String {
        let mut files = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
        let file = files.find(|p| p.file_name().unwrap().to_string_lossy().contains(part));
        std::fs::read_to_string(file.unwrap()).unwrap()
    }

    fn caught(message: &'static str) {
        assert!(std::panic::catch_unwind(|| panic!("{message}")).is_err());
    }

    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn everything_is_still_recorded_after_a_caught_panic() {
        let dir = tempfile::tempdir().unwrap();
        start_all(dir.path(), LONG);
        for n in 0..100 {
            tracing::info!(target: "app::x", "before-{n}");
        }
        caught("boom-1");
        // Written by the time the hook returns, with no final flush.
        for (file, first) in [("-logs-", "before-0"), ("app.log", "before-0")] {
            let text = text_of(dir.path(), file);
            assert!(text.contains(first) && text.contains("before-99"), "{text}");
            assert!(text.contains("panic: boom-1"), "{file}: {text}");
        }
        caught("boom-2");
        tracing::info_span!(target: "app::x", "later-span").in_scope(|| {});
        tracing::info!(target: "app::x", "later-log");
        tracing::event!(target: METRICS, tracing::Level::INFO, monotonic_counter.later = 1_u64);
        assert_eq!(flush(LONG), FlushReport::Flushed);
        for (file, expected) in [
            ("-traces-", "later-span"),
            ("-logs-", "boom-2"),
            ("-logs-", "later-log"),
            ("-metrics-", "\"later\""),
            ("app.log", "boom-2"),
            ("app.log", "later-log"),
        ] {
            let text = text_of(dir.path(), file);
            assert!(text.contains(expected), "{file}, {expected}: {text}");
        }
        // Nothing can be exported or drained now, so there's nothing to wait for.
        let started = Instant::now();
        caught("boom-3");
        assert!(started.elapsed() < LONG / 2);
        assert_eq!(flush(LONG), FlushReport::AlreadyFlushed);
    }

    #[test]
    fn the_hook_returns_within_its_limit_when_an_exporter_blocks() {
        let dir = tempfile::tempdir().unwrap();
        SLOW_METRICS.store(true, Ordering::SeqCst);
        start_all(dir.path(), Duration::from_millis(300));
        for message in ["boom-1", "boom-2"] {
            let started = Instant::now();
            caught(message);
            let took = started.elapsed();
            assert!(took < Duration::from_secs(2), "took {took:?}");
            // What doesn't block was written.
            for file in ["-logs-", "app.log"] {
                let text = text_of(dir.path(), file);
                assert!(text.contains(message), "{file}: {text}");
            }
        }
    }

    /// However many panics found the metrics stuck, the next one may be the one that ends the process.
    #[test]
    fn stuck_metrics_do_not_cost_a_later_panic_its_record() {
        let dir = tempfile::tempdir().unwrap();
        SLOW_METRICS.store(true, Ordering::SeqCst);
        start_all(dir.path(), Duration::from_millis(20));
        for _ in 0..20 {
            caught("early");
        }
        install_panic_hook(PanicMessages::Full, Duration::from_secs(3));
        caught("the-last");
        for file in ["-logs-", "app.log"] {
            assert!(text_of(dir.path(), file).contains("the-last"), "{file}");
        }
    }

    /// The metrics are totals, so each write of them repeats them all.
    #[test]
    fn a_run_of_panics_writes_the_metrics_once() {
        let dir = tempfile::tempdir().unwrap();
        start_all(dir.path(), LONG);
        crate::meter().u64_counter("some").build().add(1, &[]);
        for _ in 0..20 {
            caught("again");
        }
        assert_eq!(text_of(dir.path(), "-metrics-").lines().count(), 1);
        assert_eq!(text_of(dir.path(), "-logs-").matches("again").count(), 20);
    }

    #[test]
    fn panics_on_several_threads_at_once_are_all_recorded() {
        let dir = tempfile::tempdir().unwrap();
        start_all(dir.path(), LONG);
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for message in ["boom-1", "boom-2", "boom-3", "boom-4"] {
                let (barrier, dir) = (&barrier, dir.path());
                s.spawn(move || {
                    barrier.wait();
                    caught(message);
                    // Its own record, whatever the others did meanwhile.
                    for file in ["-logs-", "app.log"] {
                        let text = text_of(dir, file);
                        assert!(text.contains(message), "{file}: {text}");
                    }
                });
            }
        });
        assert_eq!(flush(LONG), FlushReport::Flushed);
    }

    /// A gauge's callback runs on the SDK's own thread, which the hook then can't wait for.
    #[test]
    fn a_panic_on_an_export_thread_ends_neither_hook_late() {
        let dir = tempfile::tempdir().unwrap();
        start_all(dir.path(), LONG);
        crate::meter()
            .u64_observable_gauge("bad")
            .with_callback(|_| panic!("boom-callback"))
            .build();
        let started = Instant::now();
        caught("boom-1");
        assert!(started.elapsed() < LONG / 2);
        let text = text_of(dir.path(), "app.log");
        assert!(text.contains("boom-1"), "{text}");
        assert!(text.contains("boom-callback"), "{text}");
        flush(LONG);
        assert!(started.elapsed() < LONG / 2);
    }

    /// Before `start` and with telemetry off there are no exporters, but the log may have a thread.
    #[test]
    fn a_panic_without_telemetry_reaches_the_log() {
        install_panic_hook(PanicMessages::Full, LONG);
        let started = Instant::now();
        caught("boom-0");
        let dir = tempfile::tempdir().unwrap();
        let telemetry = Telemetry::off(dir.path().to_owned(), "app", vec![]);
        let readable = Readable {
            off_thread: true,
            ..Readable::new("app.log")
        };
        init_logging(&telemetry, readable).unwrap();
        for message in ["boom-1", "boom-2"] {
            caught(message);
            let text = text_of(dir.path(), "app.log");
            assert!(text.contains(message), "{text}");
        }
        assert!(started.elapsed() < LONG / 2);
    }

    #[test]
    fn a_withheld_message_is_in_no_output() {
        let dir = tempfile::tempdir().unwrap();
        start_all(dir.path(), LONG);
        let quiet = |message: &'static str| withhold_panic_messages(|| caught(message));
        quiet("secret-1");
        withhold_panic_messages(|| {
            quiet("secret-2");
            // Still withheld after the inner one ends.
            caught("secret-3");
        });
        // The state comes back when the closure itself panics.
        let escaped = std::panic::catch_unwind(|| withhold_panic_messages(|| panic!("secret-4")));
        assert!(escaped.is_err());
        // Only this thread's messages are withheld.
        withhold_panic_messages(|| std::thread::scope(|s| s.spawn(|| caught("shown-1")).join()))
            .unwrap();
        caught("shown-2");
        assert_eq!(withhold_panic_messages(|| 7), 7);
        assert_eq!(flush(LONG), FlushReport::Flushed);
        for file in ["-logs-", "app.log"] {
            let text = text_of(dir.path(), file);
            assert!(!text.contains("secret"), "{file}: {text}");
            assert!(
                text.contains("message withheld at beals-telemetry/src/panic.rs:"),
                "{text}"
            );
            assert!(
                text.contains("shown-1") && text.contains("shown-2"),
                "{text}"
            );
        }
    }

    #[test]
    fn short_path_keeps_from_the_last_src() {
        for (path, short) in [
            (r"C:\Users\bob\proj\src\foo.rs", "src/foo.rs"), // path-ok
            ("/home/bob/proj/src/foo.rs", "src/foo.rs"),     // path-ok
            ("/home/bob/.cargo/src/x/crate-1.0/src/de.rs", "src/de.rs"), // path-ok
            ("src/foo.rs", "src/foo.rs"),
            ("/home/bob/build.rs", "build.rs"),       // path-ok
            (r"C:\Users\bob\mysrc\foo.rs", "foo.rs"), // path-ok
            ("lib.rs", "lib.rs"),
            // A dependency, from its crate's folder on.
            (
                "/home/bob/.cargo/registry/src/index.crates.io-1949cf8c/foo-1.0/src/lib.rs", // path-ok
                "foo-1.0/src/lib.rs",
            ),
            (
                r"C:\Users\bob\.cargo\registry\src\index.crates.io-1949cf8c\foo-1.0\src\a\b.rs", // path-ok
                "foo-1.0/src/a/b.rs",
            ),
            (
                "/home/bob/.cargo/registry/src/index.crates.io-1949cf8c/foo-1.0/build.rs", // path-ok
                "foo-1.0/build.rs",
            ),
            (
                "/home/bob/.cargo/git/checkouts/foo-0123abcd/89ef012/crates/bar/src/lib.rs", // path-ok
                "foo-0123abcd/89ef012/crates/bar/src/lib.rs",
            ),
            (
                r"C:\Users\bob\.cargo\git\checkouts\foo-0123abcd\89ef012\src\lib.rs", // path-ok
                "foo-0123abcd/89ef012/src/lib.rs",
            ),
            // A workspace's own crate.
            ("/home/x/src/crates/foo/src/a.rs", "foo/src/a.rs"), // path-ok
            (
                r"C:\Users\bob\proj\crates\foo\src\ui\a.rs", // path-ok
                "foo/src/ui/a.rs",
            ),
            ("crates/foo/src/a.rs", "foo/src/a.rs"),
            // A dependency with a workspace of its own is still that dependency.
            (
                "/x/registry/src/index/foo-1.0/crates/bar/src/a.rs",
                "foo-1.0/crates/bar/src/a.rs",
            ),
            ("/home/crates/bob/src/proj/src/a.rs", "src/a.rs"), // path-ok
            // Parts of a marker only.
            ("/home/registry/src/bob/a.rs", "a.rs"), // path-ok
            ("/home/git/checkouts/bob/a.rs", "a.rs"), // path-ok
            ("/home/crates/bob/a.rs", "a.rs"),       // path-ok
            ("/home/bob/crates/foo/tests/a.rs", "a.rs"), // path-ok
            ("crates/foo/src", "src"),
            ("", ""),
        ] {
            assert_eq!(short_path(path), short, "{path}");
        }
    }

    #[test]
    fn a_panic_reaches_telemetry() {
        let (telemetry, recorded) = crate::in_memory("appd", "app", vec!["app::console"]);
        install_panic_hook(PanicMessages::Full, Duration::from_secs(1));
        let subscriber = tracing_subscriber::registry().with(telemetry.layer());
        tracing::subscriber::with_default(subscriber, || {
            let _ = std::panic::catch_unwind(|| panic!("boom-1"));
            // Only the hook's errors: the rest of beals_telemetry stays out.
            tracing::warn!(target: PANIC_TARGET, "warn-panic-target");
            tracing::error!(target: "beals_telemetry", "error-own-crate");
        });
        let _ = std::panic::take_hook();
        let logs = recorded.logs();
        let bodies: Vec<_> = logs
            .iter()
            .map(|l| format!("{:?}", l.record.body()))
            .collect();
        assert_eq!(bodies.len(), 1, "{bodies:?}");
        assert!(bodies[0].contains("panic: boom-1"), "{bodies:?}");
    }
}
