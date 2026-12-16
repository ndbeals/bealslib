//! Sends panics to the log, then flushes.

use std::panic::PanicHookInfo;
use std::time::Duration;

use crate::flush::flush;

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

/// Replaces the panic hook: each panic is logged at `error`, with its thread, then [`flush`]es
/// within `flush_limit`, because a panic can end the process right after. Telemetry records
/// nothing after the first panic, even one that is caught. Delivery goes on: the spool's drain
/// outlives `flush`.
pub fn install_panic_hook(messages: PanicMessages, flush_limit: Duration) {
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        tracing::error!(target: PANIC_TARGET, thread = ?thread.name(), "panic: {}", describe(info, messages));
        flush(flush_limit);
    }));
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

/// A source path from its last `src` folder on (`src/foo.rs`), or else just the file name: an
/// absolute path can hold the user's name. Splits on `/` and `\`, and joins with `/`.
fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    let last = parts.len() - 1;
    let from = parts
        .iter()
        .rposition(|p| *p == "src")
        .filter(|&i| i < last);
    parts[from.unwrap_or(last)..].join("/")
}

#[cfg(test)]
mod tests {
    // The panic hook and the global subscriber are process-wide, so each test relies on nextest
    // running it in a process of its own.
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;
    use crate::{Readable, Telemetry, init_logging};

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
            text.contains(&format!(" at src/panic.rs:{line}:")),
            "{text}"
        );
        assert!(!text.contains("secret-123"), "{text}");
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
