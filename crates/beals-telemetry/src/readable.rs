//! The readable log: a daily file and, if asked, stderr, each with its own filter. Telemetry gets
//! its events through [`Telemetry::layer`], so the readable filters never decide what it records.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tracing::{Metadata, Subscriber};
use tracing_appender::non_blocking::{ErrorCounter, NonBlocking, NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::InitError;
use tracing_subscriber::filter::{Directive, EnvFilter, FilterExt as _, ParseError, filter_fn};
use tracing_subscriber::fmt::{self, writer::BoxMakeWriter};
use tracing_subscriber::layer::{Filter as LayerFilter, Identity, Layer, SubscriberExt as _};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::reload;
use tracing_subscriber::util::{SubscriberInitExt as _, TryInitError};

use crate::files::LogFiles;
use crate::pipeline::{Telemetry, is_private, meter, not_metrics};

/// What a process writes to its readable log, and how.
#[derive(Debug, Clone)]
pub struct Readable {
    /// The file is `<file_prefix>.<date>` (`appd.log.2026-12-15`), in the log folder. With
    /// [`Files::PerRun`](crate::Files::PerRun) it is `<stem>-<date>.log` (`appd-2026-12-15.log`) in
    /// the run's folder, the stem being this without a `.log` at its end.
    pub file_prefix: String,
    /// Whether there is a file. Without one the log folder isn't made for it, and `stderr` and
    /// telemetry go on as before.
    pub file: bool,
    /// The level, as `level_var` would say it. `None`: `level_var`, else `default_level`.
    pub level: Option<String>,
    /// The environment variable that gives the level, in `RUST_LOG` syntax. An empty value counts
    /// as not set. Only this one is read: with another name here, `RUST_LOG` does nothing. Directives
    /// that aren't valid are left out, and named once on stderr.
    pub level_var: &'static str,
    /// Used when neither `level` nor `level_var` is given, or `level_var` has no valid directive.
    pub default_level: &'static str,
    /// Whether the directives in `level_var` are added to `default_level` instead of replacing it: with
    /// `info` as the default, `app=debug` then keeps `info` for everything else. A bare level such as
    /// `warn` takes the place of the default's bare level either way.
    pub level_adds: bool,
    /// The file takes only targets that start with the app's target prefix. Other crates' messages
    /// can include paths.
    pub file_own_only: bool,
    pub stderr: Stderr,
    /// Writes on another thread, so the caller never waits on a console or a disk. When its queue is
    /// full, lines are dropped and counted (the `log.dropped` metric).
    pub off_thread: bool,
    /// Drops what it says yes to from every output, telemetry included: for lines that print
    /// whole requests, which can carry passwords.
    pub hide: Option<fn(&Metadata<'_>) -> bool>,
}

impl Readable {
    /// A file only, at `info`, written on the calling thread.
    pub fn new(file_prefix: impl Into<String>) -> Readable {
        Readable {
            file_prefix: file_prefix.into(),
            file: true,
            level: None,
            level_var: EnvFilter::DEFAULT_ENV,
            default_level: "info",
            level_adds: false,
            file_own_only: false,
            stderr: Stderr::Off,
            off_thread: false,
            hide: None,
        }
    }
}

/// Whether the readable log also goes to stderr. Its private targets (see
/// [`Options::private_targets`](crate::Options::private_targets)) show only here.
#[derive(Debug, Clone)]
pub enum Stderr {
    Off,
    /// The file's level (but not its own-targets-only rule).
    SameAsFile,
    /// Its own filter, in `RUST_LOG` syntax.
    Directives(String),
}

/// Changes what the file (and a `SameAsFile` stderr) logs, to a level such as `debug`.
pub type SetLevel = Box<dyn Fn(&str) + Send + Sync>;

/// Why logging could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum LogError {
    #[error("invalid log filter: {0}")]
    Filter(#[from] ParseError),
    /// Not returned yet: [`init_logging`] reports a log folder it can't create, or can't open the file
    /// in, on stderr and goes on without the file.
    #[error("could not create the log directory {}: {source}", dir.display())]
    Dir { dir: PathBuf, source: io::Error },
    /// Never returned: a log file that can't be opened is a `Dir` too.
    #[error("could not open the log file: {0}")]
    File(#[from] InitError),
    #[error(transparent)]
    Init(#[from] TryInitError),
}

/// The off-thread writers. Dropping them writes what is queued and stops them.
pub(crate) static GUARDS: Mutex<Vec<OffThread>> = Mutex::new(Vec::new());

/// A writer on a thread of its own.
pub(crate) struct OffThread {
    _guard: WorkerGuard,
    queue: NonBlocking,
    answered: Arc<Answered>,
}

/// The start of a queued line that asks for an answer instead of being written; its number
/// follows. No log line is like it: those end with a line break.
const MARK: &[u8] = b"\0beals-telemetry drain ";

/// The highest mark a writer's thread has reached.
#[derive(Default)]
struct Answered(Mutex<u64>, Condvar);

/// A mark sent by [`OffThread::mark`].
struct Mark {
    number: u64,
    queue: NonBlocking,
    answered: Arc<Answered>,
}

/// How long a mark waits for its answer before it is sent again.
const RESEND: Duration = Duration::from_millis(50);

impl OffThread {
    /// Puts a mark behind what is queued. `tracing-appender` can only drain by dropping the guard,
    /// which ends the log, so the writer it calls answers these (see [`Answering`]).
    fn mark(&self) -> Mark {
        // A higher number is only taken after the lines before a lower one were queued, so an answer
        // to it holds for the lower one too.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let number = NEXT.fetch_add(1, Ordering::SeqCst);
        let mark = Mark {
            number,
            queue: self.queue.clone(),
            answered: Arc::clone(&self.answered),
        };
        mark.send();
        mark
    }
}

impl Mark {
    /// A full queue drops it, as it does a line (and counts it as one).
    fn send(&self) {
        let _ = (self.queue.clone()).write_all(&[MARK, &self.number.to_le_bytes()].concat());
    }

    /// Waits until everything queued before the mark is written, or `limit` has passed. Says whether
    /// it is written.
    fn wait(&self, limit: Duration) -> bool {
        let start = Instant::now();
        loop {
            let left = limit.saturating_sub(start.elapsed());
            let reached = (self.answered.0.lock()).unwrap_or_else(PoisonError::into_inner);
            let (reached, _) = (self.answered.1)
                .wait_timeout_while(reached, left.min(RESEND), |reached| *reached < self.number)
                .unwrap_or_else(PoisonError::into_inner);
            if *reached >= self.number {
                return true;
            }
            if left <= RESEND {
                return false;
            }
            drop(reached);
            // The queue may have been full. A second answer to the same mark does no harm.
            self.send();
        }
    }
}

/// Waits until every off-thread writer has written what was queued before the call, or `limit` has
/// passed. Says whether they have. The writers go on.
pub(crate) fn write_queued_lines(limit: Duration) -> bool {
    let started = Instant::now();
    // All sent before the first wait, and waited for outside the lock.
    let marks: Vec<Mark> = GUARDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(OffThread::mark)
        .collect();
    marks
        .iter()
        .all(|mark| mark.wait(limit.saturating_sub(started.elapsed())))
}

/// Passes lines on to `writer`, and answers marks. The thread gives it each queued line whole.
struct Answering<W> {
    writer: W,
    answered: Arc<Answered>,
}

impl<W: Write> Write for Answering<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let number = buf.strip_prefix(MARK).and_then(|n| n.try_into().ok());
        let Some(number) = number.map(u64::from_le_bytes) else {
            return self.writer.write(buf);
        };
        let flushed = self.writer.flush();
        let mut reached = (self.answered.0.lock()).unwrap_or_else(PoisonError::into_inner);
        *reached = number.max(*reached);
        self.answered.1.notify_all();
        flushed.map(|()| buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

/// Installs the global subscriber: the readable file in the telemetry's log folder, or its run's
/// folder (created if missing), stderr if asked, and `telemetry`. A folder that can't be written only loses the file:
/// the rest goes on, and the loss is a warning on stderr. Returns how to change the level later,
/// but only when `level` and `level_var`'s variable were both absent. For a root process on Unix, a
/// folder that someone else can change counts as one that can't be written: see
/// [`Options::log_dir`](crate::Options::log_dir).
///
/// # Errors
///
/// Fails if the filter directives in `readable` don't parse, or a global subscriber is already set.
pub fn init_logging(
    telemetry: &Telemetry,
    readable: Readable,
) -> Result<Option<SetLevel>, LogError> {
    let (subscriber, parts) = subscriber(telemetry, readable, &telemetry.files().dir, io::stderr)?;
    subscriber.try_init()?;
    if let Some(lost) = &parts.lost {
        tracing::warn!(target: "beals_telemetry::readable", "no readable log file: {lost}");
    }
    Ok(parts.keep())
}

/// What the subscriber needs kept alive or reported once it is installed.
pub(crate) struct Parts {
    set_level: Option<SetLevel>,
    guards: Vec<OffThread>,
    dropped: Vec<ErrorCounter>,
    /// Why there is no file.
    lost: Option<LogError>,
}

impl Parts {
    /// Keeps the guards in [`GUARDS`], reports the dropped lines as `log.dropped`.
    fn keep(self) -> Option<SetLevel> {
        let counters = self.dropped;
        if !counters.is_empty() {
            meter()
                .u64_observable_counter("log.dropped")
                .with_description("Readable log lines dropped because the writer's queue was full")
                .with_callback(move |observer| {
                    let total = counters.iter().map(|c| c.dropped_lines() as u64).sum();
                    observer.observe(total, &[]);
                })
                .build();
        }
        GUARDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(self.guards);
        self.set_level
    }
}

type Boxed<S> = Box<dyn Layer<S> + Send + Sync>;
type Level<S> = Box<dyn LayerFilter<S> + Send + Sync>;

/// Whether the level's variable `name` says anything: an empty one counts as not set. An invalid one
/// is set.
fn is_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

/// The directives in `value` that are valid, and those that aren't.
fn directives(value: &str) -> (Vec<&str>, Vec<&str>) {
    value
        .split(',')
        .map(str::trim)
        .filter(|directive| !directive.is_empty())
        .partition(|directive| directive.parse::<Directive>().is_ok())
}

/// The filter that the level's variable asks for, or `None` if it isn't set, `level` is given or
/// nothing in it is valid. Names what isn't on `stderr`.
fn from_variable<W: Write>(readable: &Readable, stderr: impl Fn() -> W) -> Option<String> {
    let name = readable.level_var;
    if readable.level.is_some() || !is_set(name) {
        return None;
    }
    let value = std::env::var_os(name)?.to_string_lossy().into_owned();
    let (valid, invalid) = directives(&value);
    if !invalid.is_empty() {
        let invalid = invalid.join("`, `");
        // Not eprintln!, which panics when stderr is closed.
        let _ = writeln!(
            stderr(),
            "log filter: {name}: not valid, left out: `{invalid}`"
        );
    }
    if valid.is_empty() {
        return None;
    }
    let valid = valid.join(",");
    Some(if readable.level_adds {
        // Of two directives for the same thing, the last one counts.
        format!("{},{valid}", readable.default_level)
    } else {
        valid
    })
}

/// Makes the level filters, and the reload handles when the level may change later.
struct Levels {
    readable: Readable,
    /// See [`from_variable`].
    from_variable: Option<String>,
    reloadable: bool,
    resets: Vec<SetLevel>,
}

impl Levels {
    fn filter<S>(&mut self) -> Result<Level<S>, ParseError>
    where
        S: Subscriber + for<'a> LookupSpan<'a>,
    {
        let env = match (&self.readable.level, &self.from_variable) {
            (Some(level), _) => EnvFilter::try_new(level)?,
            (None, Some(directives)) => EnvFilter::new(directives),
            (None, None) => EnvFilter::new(self.readable.default_level),
        };
        if !self.reloadable {
            return Ok(Box::new(env));
        }
        // Only when needed: a reloadable filter can't cache which callsites are off.
        let (filter, handle) = reload::Layer::<EnvFilter, S>::new(env);
        self.resets.push(Box::new(move |level| {
            // Fails only once the subscriber is gone.
            let _ = handle.reload(EnvFilter::new(level));
        }));
        Ok(Box::new(filter))
    }
}

/// One output's layer, or none when it has no writer. `directives` give it a level of its own;
/// otherwise it takes the file's.
fn text_layer<S>(
    levels: &mut Levels,
    directives: Option<&str>,
    writer: Option<BoxMakeWriter>,
    ansi: bool,
    keep: impl Fn(&Metadata<'_>) -> bool + Send + Sync + 'static,
) -> Result<Boxed<S>, ParseError>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let Some(writer) = writer else {
        // Not an Option layer: a None one would say every level is off.
        return Ok(Box::new(Identity::new()));
    };
    let level: Level<S> = match directives {
        Some(directives) => Box::new(EnvFilter::try_new(directives)?),
        None => levels.filter()?,
    };
    let layer = fmt::layer().with_writer(writer);
    // Without tracing-subscriber's ansi feature, asking for colour prints a warning.
    let layer = if ansi { layer } else { layer.with_ansi(false) };
    Ok(Box::new(layer.with_filter(level.and(filter_fn(keep)))))
}

/// A writer on a thread of its own, counting what it drops.
fn off_thread(writer: impl Write + Send + 'static, parts: &mut Parts) -> BoxMakeWriter {
    let answered = Arc::new(Answered::default());
    let writer = Answering {
        writer,
        answered: Arc::clone(&answered),
    };
    let (queue, guard) = NonBlockingBuilder::default().lossy(true).finish(writer);
    parts.dropped.push(queue.error_counter());
    parts.guards.push(OffThread {
        _guard: guard,
        queue: queue.clone(),
        answered,
    });
    BoxMakeWriter::new(queue)
}

/// The readable file in `dir`, or in the run's folder there, on a thread of its own if asked.
fn open(
    telemetry: &Telemetry,
    readable: &Readable,
    dir: &Path,
    parts: &mut Parts,
) -> Result<BoxMakeWriter, LogError> {
    let files = LogFiles {
        dir: dir.to_owned(),
        ..telemetry.files().clone()
    };
    let file = files.readable(&readable.file_prefix).map_err(|source| {
        let dir = files.run_dir().unwrap_or(files.dir);
        LogError::Dir { dir, source }
    })?;
    Ok(if readable.off_thread {
        off_thread(file, parts)
    } else {
        BoxMakeWriter::new(Mutex::new(file))
    })
}

/// The subscriber `init_logging` installs, with `stderr` as the stderr writer.
pub(crate) fn subscriber<W, E>(
    telemetry: &Telemetry,
    readable: Readable,
    dir: &Path,
    stderr: E,
) -> Result<(impl Subscriber + Send + Sync + use<W, E>, Parts), LogError>
where
    E: Fn() -> W + Send + Sync + 'static,
    W: Write + Send + 'static,
{
    let mut parts = Parts {
        set_level: None,
        guards: Vec::new(),
        dropped: Vec::new(),
        lost: None,
    };
    let file = readable
        .file
        .then(|| open(telemetry, &readable, dir, &mut parts))
        .transpose()
        .unwrap_or_else(|lost| {
            parts.lost = Some(lost);
            None
        });
    let from_variable = from_variable(&readable, &stderr);
    let console = match readable.stderr {
        Stderr::Off => None,
        _ if readable.off_thread => Some(off_thread(stderr(), &mut parts)),
        _ => Some(BoxMakeWriter::new(stderr)),
    };

    let (prefix, own_only) = (telemetry.target_prefix(), readable.file_own_only);
    let private = telemetry.private_targets().to_vec();
    // Telemetry takes its events from the registry, so this only decides what's readable.
    let file_keep = move |meta: &Metadata<'_>| {
        not_metrics(meta)
            && !is_private(meta.target(), &private)
            // The crate's own warnings and the panic hook's errors are the app's too.
            && (!own_only
                || meta.target().starts_with(prefix)
                || meta.target().starts_with("beals_telemetry"))
    };
    let hide = readable.hide;
    let not_hidden = filter_fn(move |meta: &Metadata<'_>| !hide.is_some_and(|hide| hide(meta)));
    let directives = match &readable.stderr {
        Stderr::Directives(directives) => Some(directives.clone()),
        _ => None,
    };

    let chosen = readable.level.is_some() || is_set(readable.level_var);
    let mut levels = Levels {
        from_variable,
        readable,
        reloadable: !chosen,
        resets: Vec::new(),
    };
    // Each layer is made where it's added, so it knows the subscriber under it.
    let subscriber = tracing_subscriber::registry()
        .with(not_hidden)
        .with(telemetry.layer())
        .with(text_layer(&mut levels, None, file, false, file_keep)?)
        .with(text_layer(
            &mut levels,
            directives.as_deref(),
            console,
            // No colour codes in a file, a pipe or the system journal.
            beals_platform::stderr_takes_colour(),
            not_metrics,
        )?);
    let resets = levels.resets;
    parts.set_level = (!chosen).then(|| -> SetLevel {
        Box::new(move |level| resets.iter().for_each(|reset| reset(level)))
    });
    Ok((subscriber, parts))
}

#[cfg(test)]
mod tests {
    use std::io::IsTerminal as _;

    use tracing::Level;

    use super::*;
    use crate::{Files, METRICS, Options, in_memory};

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Buffer {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    /// An app whose target prefix is `app` and whose private target is `app::console`, without telemetry.
    fn off(dir: &Path) -> Telemetry {
        Telemetry::off(dir.to_owned(), "app", vec!["app::console"])
    }

    fn file_text(dir: &Path, prefix: &str) -> String {
        let files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with(prefix))
            .collect();
        assert_eq!(files.len(), 1, "files starting with {prefix}: {files:?}");
        std::fs::read_to_string(&files[0]).unwrap()
    }

    /// Runs `log` under the subscriber `readable` makes, and returns the file's text and stderr's.
    fn run(
        telemetry: &Telemetry,
        dir: &Path,
        readable: Readable,
        log: impl FnOnce(),
    ) -> (String, String) {
        let prefix = readable.file_prefix.clone();
        let stderr = Buffer::default();
        let writer = stderr.clone();
        let (subscriber, parts) =
            subscriber(telemetry, readable, dir, move || writer.clone()).unwrap();
        tracing::subscriber::with_default(subscriber, log);
        drop(parts);
        let file = if dir.is_dir() {
            file_text(dir, &prefix)
        } else {
            String::new()
        };
        let stderr = stderr.text();
        if !io::stderr().is_terminal() {
            assert!(!stderr.contains('\x1b'), "{stderr}");
        }
        (file, stderr)
    }

    /// One event each: for the file, for telemetry, for stderr only, for another crate, and for metrics.
    fn events() {
        tracing::info!(target: "app::x", "from-x");
        tracing::info!(target: "app::console", "from-console");
        tracing::info!(target: "other::y", "from-y");
        tracing::event!(target: METRICS, Level::INFO, monotonic_counter.actions = 1_u64);
    }

    #[test]
    fn readable_file_name_is_prefix_and_utc_date() {
        // The file is named in UTC: take the date before and after, in case midnight passes.
        let utc_today = || {
            jiff::tz::TimeZone::UTC
                .to_datetime(jiff::Timestamp::now())
                .date()
        };
        for prefix in ["appd.log", "other.log"] {
            let dir = tempfile::tempdir().unwrap();
            let before = utc_today();
            run(&off(dir.path()), dir.path(), Readable::new(prefix), events);
            let after = utc_today();
            let names: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            let expected = [before, after].map(|day| vec![format!("{prefix}.{day}")]);
            assert!(expected.contains(&names), "{names:?}, not {expected:?}");
        }
    }

    #[test]
    fn children_of_a_private_target_are_private() {
        let dir = tempfile::tempdir().unwrap();
        let readable = Readable {
            stderr: Stderr::SameAsFile,
            ..Readable::new("app.log")
        };
        let (file, shown) = run(&off(dir.path()), dir.path(), readable, || {
            tracing::info!(target: "app::console::x", "from-child");
            tracing::info!(target: "app::consolex", "from-sibling");
        });
        assert!(!file.contains("from-child"), "{file}");
        assert!(file.contains("from-sibling"), "{file}");
        // Stderr shows private targets too.
        assert!(shown.contains("from-child"), "{shown}");
    }

    #[test]
    fn metrics_and_private_targets_never_reach_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (telemetry, recorded) = in_memory("appd", "app", vec!["app::console"]);
        let (file, _) = run(&telemetry, dir.path(), Readable::new("app.log"), events);
        assert!(file.contains("from-x"), "{file}");
        assert!(file.contains("from-y"), "{file}");
        assert!(!file.contains("from-console"), "{file}");
        assert!(!file.contains("monotonic_counter"), "{file}");
        // Telemetry gets only the app's own, and its metric.
        let logs = recorded.logs();
        assert_eq!(logs.len(), 1, "{logs:?}");
        assert_eq!(recorded.metric_names(), ["actions"]);
    }

    #[test]
    fn private_target_reaches_stderr() {
        for stderr in [Stderr::Directives("warn".into()), Stderr::SameAsFile] {
            let dir = tempfile::tempdir().unwrap();
            let warn = matches!(stderr, Stderr::Directives(_));
            let readable = Readable {
                stderr,
                ..Readable::new("app.log")
            };
            let (file, shown) = run(&off(dir.path()), dir.path(), readable, || {
                events();
                tracing::warn!(target: "app::console", "warn-console");
                tracing::warn!(target: "app::x", "warn-x");
            });
            assert!(shown.contains("warn-console"), "{shown}");
            assert!(shown.contains("warn-x"), "{shown}");
            assert!(!shown.contains("monotonic_counter"), "{shown}");
            // Directives("warn") takes the warnings only; SameAsFile takes the file's info too.
            assert_eq!(shown.contains("from-console"), !warn, "{shown}");
            assert!(!file.contains("console"), "{file}");
        }
    }

    #[test]
    fn file_own_only_drops_other_crates() {
        let dir = tempfile::tempdir().unwrap();
        let readable = Readable {
            file_own_only: true,
            stderr: Stderr::SameAsFile,
            ..Readable::new("app.log")
        };
        let (file, shown) = run(&off(dir.path()), dir.path(), readable, events);
        assert!(file.contains("from-x"), "{file}");
        assert!(!file.contains("from-y"), "{file}");
        // Stderr isn't limited to the app: it also shows other crates' lines.
        assert!(shown.contains("from-y"), "{shown}");
    }

    #[test]
    fn file_own_only_keeps_panics_and_the_crates_own_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let readable = Readable {
            file_own_only: true,
            ..Readable::new("app.log")
        };
        let (file, _) = run(&off(dir.path()), dir.path(), readable, || {
            tracing::error!(target: "beals_telemetry::panic", "from-panic");
            tracing::warn!(target: "beals_telemetry", "from-own-warning");
            tracing::info!(target: "other::y", "from-y");
        });
        assert!(file.contains("from-panic"), "{file}");
        assert!(file.contains("from-own-warning"), "{file}");
        assert!(!file.contains("from-y"), "{file}");
    }

    fn hide(meta: &Metadata<'_>) -> bool {
        meta.target() == "app::secret"
            || (meta.target().starts_with("jsonrpsee") && *meta.level() == Level::TRACE)
    }

    #[test]
    fn hidden_events_reach_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (telemetry, recorded) = in_memory("appd", "app", vec!["app::console"]);
        let readable = Readable {
            level: Some("trace".into()),
            stderr: Stderr::SameAsFile,
            hide: Some(hide),
            ..Readable::new("app.log")
        };
        let (file, shown) = run(&telemetry, dir.path(), readable, || {
            tracing::info!(target: "app::x", "shown");
            tracing::info!(target: "app::secret", "hidden-secret");
            tracing::trace!(target: "jsonrpsee-client", "hidden-request");
            tracing::debug!(target: "jsonrpsee-client", "visible-debug");
        });
        for text in [&file, &shown] {
            assert!(
                text.contains("shown") && text.contains("visible-debug"),
                "{text}"
            );
            assert!(!text.contains("hidden"), "{text}");
        }
        let logs = recorded.logs();
        assert_eq!(logs.len(), 1, "{logs:?}");
        assert!(!format!("{:?}", logs[0].record.body()).contains("hidden"));
    }

    #[test]
    fn set_level_only_without_explicit_level() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = off(dir.path());
        let build = |level: Option<&str>| {
            let readable = Readable {
                level: level.map(Into::into),
                ..Readable::new("app.log")
            };
            subscriber(&telemetry, readable, dir.path(), io::sink).unwrap()
        };
        temp_env::with_var("RUST_LOG", Some("warn"), || {
            assert!(build(None).1.set_level.is_none());
        });
        // Empty counts as not set: a level switch, and the default level.
        temp_env::with_var("RUST_LOG", Some(""), || {
            let (subscriber, parts) = build(None);
            assert!(parts.set_level.is_some());
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!(target: "app::x", "default-info");
            });
            drop(parts);
            assert!(file_text(dir.path(), "app.log").contains("default-info"));
        });
        temp_env::with_var("RUST_LOG", None::<&str>, || {
            assert!(build(Some("debug")).1.set_level.is_none());
            let (subscriber, parts) = build(None);
            let set_level = parts.set_level.as_ref().unwrap();
            tracing::subscriber::with_default(subscriber, || {
                tracing::debug!(target: "app::x", "before");
                set_level("debug");
                tracing::debug!(target: "app::x", "after");
            });
            drop(parts);
            let file = file_text(dir.path(), "app.log");
            assert!(file.contains("after"), "{file}");
            assert!(!file.contains("before"), "{file}");
        });
    }

    #[test]
    fn another_variable_can_give_the_level() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = off(dir.path());
        let logged = || {
            let readable = Readable {
                level_var: "APP_LOG",
                file: false,
                stderr: Stderr::SameAsFile,
                ..Readable::new("app.log")
            };
            let shown = Buffer::default();
            let writer = shown.clone();
            let (subscriber, parts) =
                subscriber(&telemetry, readable, dir.path(), move || writer.clone()).unwrap();
            tracing::subscriber::with_default(subscriber, || {
                tracing::debug!(target: "app::x", "a-debug");
                tracing::info!(target: "app::x", "an-info");
            });
            let text = shown.text();
            (
                text.contains("a-debug"),
                text.contains("an-info"),
                parts.set_level.is_some(),
            )
        };
        let with = |app_log, rust_log| {
            let vars = [("APP_LOG", app_log), ("RUST_LOG", rust_log)];
            temp_env::with_vars(vars, logged)
        };
        assert_eq!(with(Some("debug"), Some("off")), (true, true, false));
        // `RUST_LOG` neither gives the level nor stops it from being changed later.
        assert_eq!(with(None, Some("off")), (false, true, true));
        assert_eq!(with(Some(""), Some("debug")), (false, true, true));
        // Set but invalid: the default, as with `RUST_LOG`.
        assert_eq!(with(Some("a=b=c"), None), (false, true, false));
    }

    /// What reaches the file with `value` in `APP_LOG` and `info` as the default, of the app's debug
    /// lines and another crate's info and warnings, and what stderr says.
    fn levels(value: &str, level_adds: bool) -> ([bool; 3], String) {
        let dir = tempfile::tempdir().unwrap();
        let readable = Readable {
            level_var: "APP_LOG",
            level_adds,
            stderr: Stderr::SameAsFile,
            ..Readable::new("app.log")
        };
        let (file, shown) = temp_env::with_var("APP_LOG", Some(value), || {
            run(&off(dir.path()), dir.path(), readable, || {
                tracing::debug!(target: "app::x", "app-debug");
                tracing::info!(target: "other", "other-info");
                tracing::warn!(target: "other", "other-warn");
            })
        });
        let has = ["app-debug", "other-info", "other-warn"].map(|line| file.contains(line));
        (has, shown)
    }

    #[test]
    fn valid_directives_count_beside_an_invalid_one() {
        for value in [
            "app=debug,other=warn,a=b=c",
            "a=b=c, app=debug , other=warn,",
        ] {
            let (has, shown) = levels(value, false);
            assert_eq!(has, [true, false, true], "{value}");
            // Once, though the file and stderr both use the level.
            assert_eq!(shown.matches("a=b=c").count(), 1, "{shown}");
            assert!(shown.contains("APP_LOG"), "{shown}");
        }
        let (_, shown) = levels("app=debug", false);
        assert!(!shown.contains("APP_LOG"), "{shown}");
        // None left: the default level.
        for (value, named) in [("a=b=c,app=loud", true), (",", false), (" ", false)] {
            let (has, shown) = levels(value, false);
            assert_eq!(has, [false, true, true], "{value}");
            assert_eq!(shown.contains("APP_LOG"), named, "{shown}");
        }
    }

    #[test]
    fn a_level_variable_can_add_to_the_default() {
        assert_eq!(levels("app=debug", false).0, [true, false, false]);
        assert_eq!(levels("app=debug", true).0, [true, true, true]);
        // A bare level takes the default's place.
        assert_eq!(levels("warn", true).0, [false, false, true]);
        assert_eq!(levels("warn,app=debug", true).0, [true, false, true]);
        assert_eq!(levels("a=b=c", true).0, [false, true, true]);
    }

    #[test]
    fn without_a_file_the_rest_goes_on_and_nothing_is_made() {
        let root = tempfile::tempdir().unwrap();
        for files in [Files::Daily, Files::PerRun] {
            let dir = root.path().join("logs");
            let options = Options {
                files,
                ..Options::new(
                    "appd",
                    "app",
                    "APP",
                    "1.2.3",
                    &dir,
                    root.path().join("data"),
                )
            };
            let telemetry = crate::pipeline::start_with(options, |_| Some("off".into())).unwrap();
            let readable = Readable {
                file: false,
                stderr: Stderr::SameAsFile,
                ..Readable::new("app.log")
            };
            let shown = Buffer::default();
            let writer = shown.clone();
            let (subscriber, parts) =
                subscriber(&telemetry, readable, &dir, move || writer.clone()).unwrap();
            assert!(parts.lost.is_none());
            let set_level = parts.set_level.as_ref().unwrap();
            tracing::subscriber::with_default(subscriber, || {
                tracing::debug!(target: "app::x", "before");
                set_level("debug");
                tracing::debug!(target: "app::x", "after");
            });
            let shown = shown.text();
            assert!(
                shown.contains("after") && !shown.contains("before"),
                "{shown}"
            );
            assert!(!dir.exists() && telemetry.run_dir().is_none());
        }
        // Telemetry gets its events too.
        let (telemetry, recorded) = in_memory("appd", "app", vec!["app::console"]);
        let readable = Readable {
            file: false,
            ..Readable::new("app.log")
        };
        let dir = root.path().join("logs");
        let (subscriber, _parts) = subscriber(&telemetry, readable, &dir, io::sink).unwrap();
        tracing::subscriber::with_default(subscriber, events);
        assert_eq!(recorded.logs().len(), 1);
        assert!(!dir.exists());
    }

    #[test]
    fn the_readable_log_keeps_today_and_so_many_days() {
        for (keep_days, left) in [(Some(14), 15), (Some(3), 4), (Some(0), 1), (None, 21)] {
            let dir = tempfile::tempdir().unwrap();
            let today = jiff::tz::TimeZone::UTC
                .to_datetime(jiff::Timestamp::now())
                .date();
            // Today's too, so that the number is right if midnight passes.
            for back in 0..=20 {
                let day = today.saturating_sub(jiff::Span::new().days(back));
                std::fs::write(dir.path().join(format!("app.log.{day}")), "").unwrap();
            }
            let options = Options {
                keep_days,
                ..Options::new("appd", "app", "APP", "1.2.3", dir.path(), "data")
            };
            let telemetry = crate::pipeline::start_with(options, |_| Some("off".into())).unwrap();
            // A second start on the same day deletes no more.
            for _ in 0..2 {
                let readable = Readable::new("app.log");
                drop(subscriber(&telemetry, readable, dir.path(), io::sink).unwrap());
                let files = std::fs::read_dir(dir.path()).unwrap().count();
                assert_eq!(files, left, "{keep_days:?}");
            }
        }
    }

    #[test]
    fn unwritable_log_dir_keeps_stderr() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("a file");
        std::fs::write(&file, "").unwrap();
        let dir = file.join("logs");
        let (telemetry, recorded) = in_memory("appd", "app", vec!["app::console"]);
        let readable = Readable {
            stderr: Stderr::SameAsFile,
            ..Readable::new("app.log")
        };
        let stderr = Buffer::default();
        let writer = stderr.clone();
        let (subscriber, parts) =
            subscriber(&telemetry, readable, &dir, move || writer.clone()).unwrap();
        assert!(
            matches!(parts.lost, Some(LogError::Dir { .. })),
            "{:?}",
            parts.lost
        );
        tracing::subscriber::with_default(subscriber, events);
        assert!(stderr.text().contains("from-x"), "{}", stderr.text());
        assert_eq!(recorded.logs().len(), 1);

        // And through `init_logging`, which says so on stderr and still returns Ok. (The global
        // subscriber is this test's own: nextest runs each test in a process.)
        let telemetry = off(&dir);
        assert!(init_logging(&telemetry, Readable::new("app.log")).is_ok());
        assert!(matches!(
            init_logging(&telemetry, Readable::new("app.log")),
            Err(LogError::Init(_))
        ));
    }

    #[test]
    fn off_thread_lines_reach_the_file_after_flush() {
        // Uses the global GUARDS: relies on nextest running each test in its own process.
        let dir = tempfile::tempdir().unwrap();
        let readable = Readable {
            off_thread: true,
            stderr: Stderr::SameAsFile,
            ..Readable::new("app.log")
        };
        let (subscriber, parts) =
            subscriber(&off(dir.path()), readable, dir.path(), io::sink).unwrap();
        assert_eq!(parts.dropped.len(), 2);
        let _ = parts.keep();
        tracing::subscriber::with_default(subscriber, || {
            for n in 0..100 {
                tracing::info!(target: "app::x", "line {n}");
            }
        });
        GUARDS.lock().unwrap().clear();
        let file = file_text(dir.path(), "app.log");
        assert_eq!(file.lines().count(), 100, "{file}");
        assert!(file.contains("line 99"), "{file}");
    }

    #[test]
    fn a_mark_a_full_queue_dropped_is_sent_again() {
        /// Takes a line each time the test lets it.
        struct Gate(std::sync::mpsc::Receiver<()>);
        impl Write for Gate {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                let _ = self.0.recv();
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (open, gate) = std::sync::mpsc::channel();
        let answered = Arc::new(Answered::default());
        let writer = Answering {
            writer: Gate(gate),
            answered: Arc::clone(&answered),
        };
        let (mut queue, guard) = NonBlockingBuilder::default()
            .buffered_lines_limit(1)
            .finish(writer);
        let dropped = queue.error_counter();
        let off_thread = OffThread {
            _guard: guard,
            queue: queue.clone(),
            answered,
        };
        while dropped.dropped_lines() == 0 {
            queue.write_all(b"line\n").unwrap();
        }
        let before = dropped.dropped_lines();
        let mark = off_thread.mark();
        assert!(dropped.dropped_lines() > before, "the queue had room");
        drop(open);
        let start = Instant::now();
        assert!(mark.wait(Duration::from_secs(30)));
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    /// Flushes with `limit` while a slow writer has 2 s of lines to write: more than the 1.1 s that
    /// dropping a guard waits at most. Gives the report, and whether all of them were written.
    fn flush_a_slow_log(limit: Duration) -> (crate::FlushReport, bool) {
        #[derive(Clone, Default)]
        struct Slow(Arc<AtomicU64>);
        impl Write for Slow {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                std::thread::sleep(Duration::from_millis(5));
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        const LINES: u64 = 400;
        // Starts the global pipeline: relies on nextest running each test in its own process.
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let options = Options::new("appd", "app", "APP", "1.2.3", dir.path(), data);
        let telemetry = crate::pipeline::start_with(options, |_| None).unwrap();
        let slow = Slow::default();
        let writer = slow.clone();
        let readable = Readable {
            file: false,
            off_thread: true,
            stderr: Stderr::SameAsFile,
            ..Readable::new("app.log")
        };
        let (subscriber, parts) =
            subscriber(&telemetry, readable, dir.path(), move || writer.clone()).unwrap();
        let _ = parts.keep();
        tracing::subscriber::with_default(subscriber, || {
            for n in 0..LINES {
                tracing::info!(target: "app::x", "line {n}");
            }
        });
        let report = crate::flush(limit);
        (report, slow.0.load(Ordering::SeqCst) == LINES)
    }

    #[test]
    fn flush_waits_for_a_slow_log() {
        let flushed = flush_a_slow_log(Duration::from_secs(30));
        assert_eq!(flushed, (crate::FlushReport::Flushed, true));
    }

    #[test]
    fn flush_says_that_lines_are_left() {
        let flushed = flush_a_slow_log(Duration::from_millis(1500));
        assert_eq!(flushed, (crate::FlushReport::TimedOut, false));
    }

    /// Never gets anything written, as a console with text selected.
    struct Stuck;
    impl Write for Stuck {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_hours(1));
            Ok(0)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_log_that_hangs_costs_no_metrics() {
        // Starts the global pipeline: relies on nextest running each test in its own process.
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let options = Options::new("appd", "app", "APP", "1.2.3", dir.path(), data);
        let telemetry = crate::pipeline::start_with(options, |_| None).unwrap();
        let readable = Readable {
            off_thread: true,
            stderr: Stderr::SameAsFile,
            ..Readable::new("app.log")
        };
        let (subscriber, parts) = subscriber(&telemetry, readable, dir.path(), || Stuck).unwrap();
        let _ = parts.keep();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "app::x", "a line");
            tracing::event!(target: METRICS, Level::INFO, monotonic_counter.actions = 1_u64);
        });
        let start = Instant::now();
        let report = crate::flush(Duration::from_secs(1));
        // At once, as a process that ends would leave it.
        let metrics = file_text(dir.path(), "appd-metrics-");
        assert_eq!(report, crate::FlushReport::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(metrics.contains("\"actions\""), "{metrics}");
        assert!(file_text(dir.path(), "app.log").contains("a line"));
    }

    #[test]
    fn several_writers_share_one_limit() {
        // Uses the global GUARDS: relies on nextest running each test in its own process.
        assert!(write_queued_lines(Duration::ZERO), "nothing to wait for");
        let mut parts = Parts {
            set_level: None,
            guards: Vec::new(),
            dropped: Vec::new(),
            lost: None,
        };
        for _ in 0..4 {
            off_thread(Stuck, &mut parts);
        }
        for guard in &parts.guards {
            guard.queue.clone().write_all(b"line\n").unwrap();
        }
        let _ = parts.keep();
        let start = Instant::now();
        assert!(!write_queued_lines(Duration::from_millis(500)));
        assert!(start.elapsed() < Duration::from_millis(1500));
        std::mem::take(&mut *GUARDS.lock().unwrap())
            .into_iter()
            .for_each(std::mem::forget);
    }

    #[test]
    fn dropped_lines_are_a_metric() {
        // Starts the global pipeline: relies on nextest running each test in its own process.
        let dir = tempfile::tempdir().unwrap();
        let options = Options::new(
            "appd",
            "app",
            "APP",
            "1.2.3",
            dir.path(),
            dir.path().join("data"),
        );
        let telemetry = crate::pipeline::start_with(options, |_| None).unwrap();
        let readable = Readable {
            off_thread: true,
            ..Readable::new("app.log")
        };
        let (_subscriber, parts) = subscriber(&telemetry, readable, dir.path(), io::sink).unwrap();
        let _ = parts.keep();
        let providers = crate::pipeline::PROVIDERS.get().unwrap();
        let _ = providers.meters.shutdown();
        let metrics = file_text(dir.path(), "appd-metrics-");
        assert!(metrics.contains("log.dropped"), "{metrics}");
    }

    #[cfg(unix)]
    #[test]
    fn root_has_no_readable_file_where_someone_else_can_change_it() {
        let dir = tempfile::tempdir().unwrap();
        if !crate::folder::unix::pass_for_root() {
            return;
        }
        let (_, parts) = subscriber(
            &off(dir.path()),
            Readable::new("app.log"),
            dir.path(),
            io::sink,
        )
        .unwrap();
        assert!(matches!(parts.lost, Some(LogError::Dir { .. })));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
