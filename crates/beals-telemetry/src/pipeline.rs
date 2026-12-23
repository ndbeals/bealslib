//! The OpenTelemetry providers: spans, metrics and logs as OTLP JSON lines in the log folder.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use beals_otlp_file::{ExporterBuildError, LogExporter, MetricExporter, SpanExporter};
use opentelemetry::KeyValue;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::{self, BatchLogProcessor, SdkLoggerProvider};
use opentelemetry_sdk::metrics::{
    Aggregation, Instrument, InstrumentKind, PeriodicReader, SdkMeterProvider, Stream, Temporality,
};
use opentelemetry_sdk::trace::{
    self, BatchSpanProcessor, IdGenerator as _, RandomIdGenerator, Sampler, SdkTracerProvider,
};
use tracing::{Level, Metadata, Subscriber};
use tracing_opentelemetry::{MetricsLayer, OpenTelemetryLayer};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::Layer;
use tracing_subscriber::registry::LookupSpan;

use crate::daily::{Daily, KEEP_DAYS, local_date, on_new_day, prune};
#[cfg(feature = "delivery")]
use crate::delivery::Sending;
use crate::options::{Files, Options};
use crate::panic::PANIC_TARGET;
use crate::run;
use crate::tee::Tee;

/// The target for events that only feed metrics:
/// `tracing::event!(target: METRICS, Level::INFO, monotonic_counter.x = 1_u64, …)`. The prefix is
/// `monotonic_counter.`, `histogram.` or `gauge.`, and the other fields are attributes.
pub const METRICS: &str = "metrics";

/// The scope name of the tracer and the meter.
const SCOPE: &str = "beals-telemetry";

const EXPORT_EVERY: Duration = Duration::from_secs(2);
const COLLECT_EVERY: Duration = Duration::from_secs(60);
/// Keeps a line of spans or logs under the 1 MiB that readers cut at.
const BATCH: usize = 256;
/// A span that lasts a while (a continuous user action, say) has more events than the SDK's 128.
/// Several such spans in one batch (each a minute or more long) could pass 1 MiB.
const EVENTS_PER_SPAN: u32 = 1024;
/// For histograms in ms. The SDK's defaults are too coarse below 5 ms.
const BUCKETS: [f64; 13] = [
    0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0,
];
/// For the other histograms, which count things.
const COUNTS: [f64; 13] = [
    0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 15.0, 20.0, 30.0, 50.0,
];

/// Why telemetry couldn't start. The process goes on without it.
#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    #[error("could not create the telemetry folder: {0}")]
    Dir(#[from] std::io::Error),
    #[error("could not start an exporter: {0}")]
    Exporter(#[from] ExporterBuildError),
}

#[derive(Clone)]
pub(crate) struct Providers {
    pub(crate) tracer: SdkTracerProvider,
    pub(crate) meters: SdkMeterProvider,
    pub(crate) logger: SdkLoggerProvider,
    /// Why there are no local files.
    lost: Option<Arc<std::io::Error>>,
}

pub(crate) static PROVIDERS: OnceLock<Providers> = OnceLock::new();

/// A process's telemetry: [`Telemetry::layer`] feeds it.
pub struct Telemetry {
    /// `None` when off.
    providers: Option<Providers>,
    log_dir: PathBuf,
    files: Files,
    keep_days: Option<u32>,
    target_prefix: &'static str,
    extra_targets: Vec<&'static str>,
    private_targets: Vec<&'static str>,
}

impl Telemetry {
    /// Records nothing. The readable log is [`Files::Daily`]'s, kept for [`KEEP_DAYS`].
    #[must_use]
    pub fn off(
        log_dir: PathBuf,
        target_prefix: &'static str,
        private_targets: Vec<&'static str>,
    ) -> Telemetry {
        Telemetry {
            providers: None,
            log_dir,
            files: Files::Daily,
            keep_days: Some(KEEP_DAYS.unsigned_abs()),
            target_prefix,
            extra_targets: Vec::new(),
            private_targets,
        }
    }

    /// Off without `providers`, with the rest as `options` say.
    fn with(providers: Option<Providers>, options: &Options) -> Telemetry {
        Telemetry {
            providers,
            log_dir: options.log_dir.clone(),
            files: options.files,
            keep_days: options.keep_days,
            target_prefix: options.target_prefix,
            extra_targets: options.extra_targets.clone(),
            private_targets: options.private_targets.clone(),
        }
    }

    /// Why there are no OTLP files, when `options.local_files` asked for them: the log folder or a file
    /// in it can't be written. Telemetry is only sent then. (Without a way to send, that is an error
    /// of [`start`].) `None` if nothing was lost.
    #[must_use]
    pub fn lost_files(&self) -> Option<&std::io::Error> {
        self.providers.as_ref()?.lost.as_deref()
    }

    /// This run's folder with [`Files::PerRun`], for the app to show. `None` until a file has
    /// needed it: [`start`] makes it for the OTLP files, and
    /// [`init_logging`](crate::init_logging) for the readable log when `start` hasn't.
    #[must_use]
    pub fn run_dir(&self) -> Option<PathBuf> {
        match self.files {
            Files::Daily => None,
            Files::PerRun => run::current(),
        }
    }

    #[must_use]
    pub fn is_on(&self) -> bool {
        self.providers.is_some()
    }

    pub(crate) fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    pub(crate) fn files(&self) -> Files {
        self.files
    }

    pub(crate) fn keep_days(&self) -> Option<u32> {
        self.keep_days
    }

    pub(crate) fn target_prefix(&self) -> &'static str {
        self.target_prefix
    }

    pub(crate) fn private_targets(&self) -> &[&'static str] {
        &self.private_targets
    }

    /// The layer that records spans, logs and metrics. It takes only targets that start with the
    /// app's target prefix or one of its extra ones, minus its private targets, at `info` and above: other crates' messages
    /// can include paths, and the SDK's own events would loop back into it.
    ///
    /// For that to hold whatever the readable log's filter says, the binary's `EnvFilter` must
    /// filter its readable layer (`.with_filter`), not the registry, and that layer also takes
    /// [`not_metrics`].
    #[must_use]
    pub fn layer<S>(&self) -> impl Layer<S> + use<S>
    where
        S: Subscriber + for<'a> LookupSpan<'a>,
    {
        let filter = |telemetry: &Telemetry| {
            let (prefix, extra) = (telemetry.target_prefix, telemetry.extra_targets.clone());
            let private = telemetry.private_targets.clone();
            filter_fn(move |meta: &Metadata<'_>| ours(meta, prefix, &extra, &private))
        };
        self.providers.as_ref().map(|p| {
            OpenTelemetryLayer::new(p.tracer.tracer(SCOPE))
                .with_filter(filter(self))
                .and_then(OpenTelemetryTracingBridge::new(&p.logger).with_filter(filter(self)))
                .and_then(
                    MetricsLayer::new(p.meters.clone())
                        .with_filter(filter_fn(|m| m.target() == METRICS)),
                )
        })
    }
}

/// False for the events that only feed metrics, which a readable log leaves out.
#[must_use]
pub fn not_metrics(meta: &Metadata<'_>) -> bool {
    meta.target() != METRICS
}

/// Whether `target` is one of the `private` targets or a child of one (`private::x`, but not
/// `privatex`).
pub(crate) fn is_private(target: &str, private: &[&str]) -> bool {
    private.iter().any(|p| {
        target
            .strip_prefix(p)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    })
}

/// What telemetry takes: the app's targets and the `extra` ones, except its private ones, at `info` and
/// above, and the panic hook's errors.
fn ours(meta: &Metadata, prefix: &str, extra: &[&str], private: &[&str]) -> bool {
    // Not this crate's own warnings: one about a batch that can't be sent would make the next batch.
    let extra = !meta.target().starts_with("beals_telemetry")
        && extra.iter().any(|p| meta.target().starts_with(p));
    let panic = meta.target() == PANIC_TARGET && *meta.level() == Level::ERROR;
    panic
        || ((extra || meta.target().starts_with(prefix))
            && !is_private(meta.target(), private)
            && *meta.level() <= Level::INFO)
}

/// Starts recording to `options.log_dir` (created if missing) when `options.local_files` is on, and
/// deletes this service's files older than `options.keep_days`, or with [`Files::PerRun`] the old
/// run folders. A process has one pipeline and one run folder: later calls return the first. With
/// `<ENV_PREFIX>_TELEMETRY=off` (any case) the result records nothing, and this deletes no log file.
///
/// With `options.delivery` (an `https://` endpoint, the scheme in any case, and not switched off)
/// every batch also goes to
/// the spool in `options.data_dir`, and the process that `drain`s sends it. Without delivery the
/// spool's unsent files are deleted. They are too for another endpoint and with
/// `<ENV_PREFIX>_TELEMETRY=off`, unless `Delivery::keep_unsent` is on: then the spool is left as it
/// is. A spool that can't be opened is warned about, and the process goes on with local files only.
///
/// # Errors
///
/// Fails if an exporter can't be started, or if the log folder can't be written to and there is no
/// usable `options.delivery` either. With one, it goes on without the local files, warns once, and
/// [`Telemetry::lost_files`] says why. For a root process on Unix, a log folder that someone else can
/// change can't be written to: see [`Options::log_dir`].
pub fn start(options: Options) -> Result<Telemetry, TelemetryError> {
    start_with(options, |name| std::env::var(name).ok())
}

/// Held for the whole of `start_with`, so two threads' first calls can't both start a pipeline.
static STARTING: Mutex<()> = Mutex::new(());

#[allow(
    clippy::too_many_lines,
    reason = "one linear setup sequence; splitting would only pass the same locals around"
)]
pub(crate) fn start_with(
    options: Options,
    env: impl Fn(&str) -> Option<String>,
) -> Result<Telemetry, TelemetryError> {
    let _starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    let off = format!("{}_TELEMETRY", options.env_prefix);
    if env(&off).is_some_and(|value| value.eq_ignore_ascii_case("off")) {
        if !keeps_unsent(&options) {
            purge_spool(&options);
        }
        return Ok(Telemetry::with(None, &options));
    }
    // Old run folders are deleted as this run's is made.
    if let (true, Files::Daily, Some(days)) =
        (options.local_files, options.files, options.keep_days)
    {
        // A refused folder is an error further down.
        if crate::folder::check(&options.log_dir).is_ok() {
            prune(&options.log_dir, options.service, local_date(), days);
        }
    }
    if let Some(providers) = PROVIDERS.get() {
        return Ok(Telemetry::with(Some(providers.clone()), &options));
    }
    // Before the spool is opened or the install ID written: without a way to send, an unusable log
    // folder stops the start before anything else is created.
    let files = match LocalFiles::open(&options) {
        Err(e) if !can_send(&options) => return Err(e.into()),
        files => files,
    };
    #[cfg(feature = "delivery")]
    let sending = match &options.delivery {
        Some(delivery) if is_https(&delivery.endpoint) => {
            Sending::open(delivery, &options.data_dir)
        }
        // Another build that can send may share this folder.
        Some(delivery) if delivery.keep_unsent => None,
        _ => {
            purge_spool(&options);
            None
        }
    };
    #[cfg(feature = "delivery")]
    let sends = sending.is_some();
    #[cfg(not(feature = "delivery"))]
    let sends = false;
    let (files, lost) = match files {
        Ok(files) => (files, None),
        Err(e) if sends => (LocalFiles::default(), Some(Arc::new(e))),
        Err(e) => return Err(e.into()),
    };
    #[cfg(feature = "delivery")]
    if let Some(e) = &lost {
        crate::delivery::warn(&format!(
            "cannot write the local files, so telemetry is only sent: {e}"
        ));
    }
    let service = options.service;
    #[cfg_attr(not(feature = "delivery"), allow(unused_mut))]
    let mut attributes = options.attributes.clone();
    #[cfg(feature = "delivery")]
    attributes.extend(sending.as_ref().and_then(Sending::install_id));
    let resource = resource(service, options.version, &attributes);
    // One writer per signal: a `Tee` holding the day's file when local files are on, and a sink
    // of its own for the spool when delivering.
    #[cfg(feature = "delivery")]
    let writer = |signal: &str, file| Tee::new(file, sending.as_ref().and_then(|s| s.sink(signal)));
    #[cfg(not(feature = "delivery"))]
    let writer = |_: &str, file| Tee::new(file);

    let spans = SpanExporter::builder()
        .with_writer(writer("traces", files.traces))
        .build()?;
    let records = LogExporter::builder()
        .with_writer(writer("logs", files.logs))
        .build()?;
    let every = trace::BatchConfigBuilder::default()
        .with_scheduled_delay(EXPORT_EVERY)
        .with_max_export_batch_size(BATCH);
    let spans = BatchSpanProcessor::builder(spans)
        .with_batch_config(every.build())
        .build();
    let every = logs::BatchConfigBuilder::default()
        .with_scheduled_delay(EXPORT_EVERY)
        .with_max_export_batch_size(BATCH);
    let records = BatchLogProcessor::builder(records)
        .with_batch_config(every.build())
        .build();

    let mut meters = SdkMeterProvider::builder()
        .with_resource(resource.clone())
        .with_view(buckets);
    if options.metrics {
        // Set here so OTEL_EXPORTER_OTLP_METRICS_TEMPORALITY_PREFERENCE can't break the queries.
        let metrics = MetricExporter::builder()
            .with_writer(writer("metrics", files.metrics))
            .with_temporality(Temporality::Cumulative)
            .build()?;
        meters = meters.with_reader(
            PeriodicReader::builder(metrics)
                .with_interval(COLLECT_EVERY)
                .build(),
        );
    }
    #[cfg(test)]
    if slow::SLOW_METRICS.load(std::sync::atomic::Ordering::SeqCst) {
        meters = meters.with_reader(PeriodicReader::builder(slow::Slow).build());
    }

    let providers = PROVIDERS.get_or_init(|| Providers {
        tracer: tracer_builder(resource.clone())
            .with_span_processor(spans)
            .build(),
        meters: meters.build(),
        logger: SdkLoggerProvider::builder()
            .with_resource(resource)
            .with_log_processor(records)
            .build(),
        lost,
    });
    opentelemetry::global::set_meter_provider(providers.meters.clone());
    #[cfg(feature = "delivery")]
    if let (Some(sending), Some(delivery)) = (sending, options.delivery.as_ref()) {
        sending.start(delivery, &meter());
    }
    if options.process_gauges {
        crate::process_gauges::register(&meter());
    }
    Ok(Telemetry::with(Some(providers.clone()), &options))
}

/// The OTLP files, opened. All `None` when `options.local_files` is off.
#[derive(Default)]
struct LocalFiles {
    traces: Option<Daily>,
    logs: Option<Daily>,
    metrics: Option<Daily>,
}

impl LocalFiles {
    /// Makes the log folder, or this run's in it, and opens the files there.
    fn open(options: &Options) -> std::io::Result<LocalFiles> {
        if !options.local_files {
            return Ok(LocalFiles::default());
        }
        let keep = options.keep_days;
        let run = match options.files {
            Files::Daily => {
                crate::folder::create(&options.log_dir)?;
                None
            }
            Files::PerRun => Some(run::folder(&options.log_dir, keep)?),
        };
        let open = |signal: &str| match &run {
            Some(dir) => run::writer(dir, signal, "jsonl", keep),
            None => daily(&options.log_dir, options.service, signal, keep),
        };
        Ok(LocalFiles {
            traces: Some(open("traces")?),
            logs: Some(open("logs")?),
            metrics: options.metrics.then(|| open("metrics")).transpose()?,
        })
    }
}

/// Whether `options` give a way to send, as far as can be said before the spool is opened.
fn can_send(options: &Options) -> bool {
    #[cfg(feature = "delivery")]
    return !options.data_dir.as_os_str().is_empty()
        && (options.delivery.as_ref()).is_some_and(|d| is_https(&d.endpoint));
    #[cfg(not(feature = "delivery"))]
    {
        let _ = options;
        false
    }
}

/// Whether `endpoint` starts with `https://`, the scheme in any case.
#[cfg(feature = "delivery")]
fn is_https(endpoint: &str) -> bool {
    endpoint
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
}

/// Whether a run that doesn't send leaves the spool alone, for a later run or another build.
fn keeps_unsent(options: &Options) -> bool {
    #[cfg(feature = "delivery")]
    return options.delivery.as_ref().is_some_and(|d| d.keep_unsent);
    #[cfg(not(feature = "delivery"))]
    {
        let _ = options;
        false
    }
}

/// Deletes what the spool holds unsent: nothing is delivered, so nothing should wait. A failure is
/// warned about.
fn purge_spool(options: &Options) {
    #[cfg(feature = "delivery")]
    if let Err(e) = crate::delivery::purge(&options.data_dir) {
        crate::delivery::warn(&format!("cannot clear the spool: {e}"));
    }
    #[cfg(not(feature = "delivery"))]
    let _ = options;
}

/// The meter for observable instruments. Does nothing before [`start`].
#[must_use]
pub fn meter() -> opentelemetry::metrics::Meter {
    opentelemetry::global::meter(SCOPE)
}

/// One signal's file for today, deleting this service's old files when the day changes.
fn daily(
    dir: &Path,
    service: &'static str,
    signal: &str,
    keep_days: Option<u32>,
) -> std::io::Result<Daily> {
    let folder = dir.to_owned();
    let today = on_new_day(Box::new(local_date), move |day| {
        if let Some(days) = keep_days {
            prune(&folder, service, day, days);
        }
    });
    Daily::with_clock(dir, format!("{service}-{signal}"), today)
}

fn resource(service: &'static str, version: &'static str, attributes: &[KeyValue]) -> Resource {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    // Empty: `builder` also reads `OTEL_RESOURCE_ATTRIBUTES`, which could add a host name.
    let builder = Resource::builder_empty()
        .with_service_name(service)
        .with_attributes([
            KeyValue::new("service.version", version),
            // Tells separate runs apart.
            KeyValue::new(
                "service.instance.id",
                RandomIdGenerator::default().new_span_id().to_string(),
            ),
            KeyValue::new("build.profile", profile),
        ])
        .with_attributes(attributes.iter().cloned());
    #[cfg(windows)]
    let builder = builder.with_attributes([os_build()]);
    builder.build()
}

/// The Windows build number as `os.build` (0 when unreadable). Only Windows has one.
#[cfg(windows)]
fn os_build() -> KeyValue {
    let build = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|key| key.get_string("CurrentBuildNumber"))
        .ok()
        .and_then(|build| build.parse::<i64>().ok())
        .unwrap_or(0);
    KeyValue::new("os.build", build)
}

/// Every span is kept, whatever `OTEL_TRACES_SAMPLER` or a caller's trace flags say.
fn tracer_builder(resource: Resource) -> trace::TracerProviderBuilder {
    SdkTracerProvider::builder()
        .with_resource(resource)
        .with_sampler(Sampler::AlwaysOn)
        .with_max_events_per_span(EVENTS_PER_SPAN)
}

/// Finer buckets for histograms in ms, and small whole numbers for the others.
fn buckets(instrument: &Instrument) -> Option<Stream> {
    if instrument.kind() != InstrumentKind::Histogram {
        return None;
    }
    let boundaries = if instrument.name().ends_with("_ms") {
        BUCKETS
    } else {
        COUNTS
    };
    let aggregation = Aggregation::ExplicitBucketHistogram {
        boundaries: boundaries.to_vec(),
        record_min_max: true,
    };
    Stream::builder().with_aggregation(aggregation).build().ok()
}

/// A metric exporter that blocks, for testing `flush`'s deadline.
#[cfg(test)]
pub(crate) mod slow {
    use std::sync::atomic::AtomicBool;

    use opentelemetry_sdk::error::OTelSdkResult;
    use opentelemetry_sdk::metrics::data::ResourceMetrics;
    use opentelemetry_sdk::metrics::exporter::PushMetricExporter;

    use super::*;

    /// Makes `start_with` add a reader whose exporter takes 10 s to export and to shut down.
    pub(crate) static SLOW_METRICS: AtomicBool = AtomicBool::new(false);

    pub(crate) struct Slow;

    impl PushMetricExporter for Slow {
        fn export(
            &self,
            _: &ResourceMetrics,
        ) -> impl std::future::Future<Output = OTelSdkResult> + Send {
            std::thread::sleep(Duration::from_secs(10));
            std::future::ready(Ok(()))
        }

        fn force_flush(&self) -> OTelSdkResult {
            Ok(())
        }

        fn shutdown_with_timeout(&self, _: Duration) -> OTelSdkResult {
            std::thread::sleep(Duration::from_secs(10));
            Ok(())
        }

        fn temporality(&self) -> Temporality {
            Temporality::Cumulative
        }
    }
}

#[cfg(any(test, feature = "testing"))]
pub use recorded::{Recorded, in_memory};

#[cfg(any(test, feature = "testing"))]
mod recorded {
    use opentelemetry_sdk::logs::InMemoryLogExporter;
    use opentelemetry_sdk::logs::in_memory_exporter::LogDataWithResource;
    use opentelemetry_sdk::metrics::InMemoryMetricExporter;
    use opentelemetry_sdk::metrics::data::ResourceMetrics;
    use opentelemetry_sdk::trace::{InMemorySpanExporter, SpanData};

    use super::*;

    /// What an [`in_memory`] pipeline recorded. Each read flushes first.
    pub struct Recorded {
        providers: Providers,
        spans: InMemorySpanExporter,
        logs: InMemoryLogExporter,
        metrics: InMemoryMetricExporter,
    }

    impl Recorded {
        #[must_use]
        pub fn spans(&self) -> Vec<SpanData> {
            let _ = self.providers.tracer.force_flush();
            self.spans.get_finished_spans().unwrap_or_default()
        }

        #[must_use]
        pub fn logs(&self) -> Vec<LogDataWithResource> {
            let _ = self.providers.logger.force_flush();
            self.logs.get_emitted_logs().unwrap_or_default()
        }

        /// The names of the metrics recorded so far.
        #[must_use]
        pub fn metric_names(&self) -> Vec<String> {
            let collections = self.metrics();
            let scopes = collections
                .iter()
                .flat_map(opentelemetry_sdk::metrics::data::ResourceMetrics::scope_metrics);
            let metrics = scopes.flat_map(opentelemetry_sdk::metrics::data::ScopeMetrics::metrics);
            metrics.map(|m| m.name().to_owned()).collect()
        }

        /// The latest collection.
        #[must_use]
        pub fn metrics(&self) -> Vec<ResourceMetrics> {
            // Cumulative, so only the newest collection counts.
            self.metrics.reset();
            let _ = self.providers.meters.force_flush();
            self.metrics.get_finished_metrics().unwrap_or_default()
        }
    }

    /// A pipeline of its own that keeps everything in memory, for tests: use its layer with
    /// `tracing::subscriber`. It takes targets that start with `target_prefix` except
    /// `private_targets`, and its `service.version` is `0.0.0-test`.
    pub fn in_memory(
        service: &'static str,
        target_prefix: &'static str,
        private_targets: Vec<&'static str>,
    ) -> (Telemetry, Recorded) {
        let spans = InMemorySpanExporter::default();
        let logs = InMemoryLogExporter::default();
        let metrics = InMemoryMetricExporter::default();
        let resource = resource(service, "0.0.0-test", &[]);
        let providers = Providers {
            // Simple processors export as each ends, so nothing waits on timers.
            tracer: tracer_builder(resource.clone())
                .with_simple_exporter(spans.clone())
                .build(),
            meters: SdkMeterProvider::builder()
                .with_resource(resource.clone())
                .with_reader(PeriodicReader::builder(metrics.clone()).build())
                .with_view(buckets)
                .build(),
            logger: SdkLoggerProvider::builder()
                .with_resource(resource)
                .with_simple_exporter(logs.clone())
                .build(),
            lost: None,
        };
        let telemetry = Telemetry {
            providers: Some(providers.clone()),
            ..Telemetry::off(PathBuf::new(), target_prefix, private_targets)
        };
        let recorded = Recorded {
            providers,
            spans,
            logs,
            metrics,
        };
        (telemetry, recorded)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use opentelemetry::Key;
    use opentelemetry_sdk::metrics::data::{
        AggregatedMetrics, Metric, MetricData, ResourceMetrics,
    };
    use opentelemetry_sdk::trace::SpanData;
    use tracing::Level;
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::{fmt, registry};

    use super::*;

    /// Runs `f` with the layer of an in-memory pipeline as this thread's subscriber, next to a
    /// layer that takes everything, as a binary's readable log can: without it, spans the pipeline
    /// refuses wouldn't exist at all.
    fn record(f: impl FnOnce()) -> Recorded {
        let (telemetry, recorded) = in_memory("appd", "app", vec!["app::console"]);
        let readable = fmt::layer().with_writer(std::io::sink);
        tracing::subscriber::with_default(registry().with(telemetry.layer()).with(readable), f);
        recorded
    }

    fn only_span<'a>(spans: &'a [SpanData], name: &str) -> &'a SpanData {
        let named: Vec<_> = spans.iter().filter(|s| s.name == name).collect();
        assert_eq!(named.len(), 1, "spans named {name}: {spans:?}");
        named[0]
    }

    fn metric<'a>(metrics: &'a [ResourceMetrics], name: &str) -> &'a Metric {
        metrics
            .iter()
            .flat_map(opentelemetry_sdk::metrics::data::ResourceMetrics::scope_metrics)
            .flat_map(opentelemetry_sdk::metrics::data::ScopeMetrics::metrics)
            .find(|m| m.name() == name)
            .unwrap_or_else(|| panic!("no metric {name}"))
    }

    fn options(dir: &Path) -> Options {
        let mut options = Options::new("appd", "app", "APP", "1.2.3", dir, dir.join("data"));
        options.attributes = vec![KeyValue::new("app.instance", "dev")];
        options.private_targets = vec!["app::console"];
        options
    }

    fn jsonl_files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| {
                Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jsonl"))
            })
            .collect();
        names.sort();
        names
    }

    /// Stops the process's pipeline, which writes what's pending. (Each test runs in its own
    /// process under nextest, so the pipeline is the test's own.)
    fn shutdown() {
        if let Some(p) = PROVIDERS.get() {
            let _ = p.tracer.shutdown();
            let _ = p.meters.shutdown();
            let _ = p.logger.shutdown();
        }
    }

    #[test]
    fn a_span_and_its_event_reach_the_tracer() {
        let recorded = record(|| {
            let _in = tracing::info_span!(target: "app::x", "startup").entered();
            tracing::info!(target: "app::x", "ready");
        });
        let spans = recorded.spans();
        let span = only_span(&spans, "startup");
        assert_eq!(span.events.len(), 1);
        let logs = recorded.logs();
        assert_eq!(logs.len(), 1);
        assert_eq!(
            logs[0].record.trace_context().map(|c| c.span_id),
            Some(span.span_context.span_id())
        );
        let resource = &logs[0].resource;
        let get = |key: &'static str| resource.get(&Key::new(key)).map(|v| v.to_string());
        assert_eq!(get("service.name").as_deref(), Some("appd"));
        assert_eq!(get("service.instance.id").map(|id| id.len()), Some(16));
        for key in ["service.version", "build.profile"] {
            assert!(get(key).is_some(), "no {key}");
        }
        assert_eq!(get("host.name"), None);
        assert_eq!(get("os.build").is_some(), cfg!(windows));
    }

    #[test]
    fn other_crates_and_debug_stay_out() {
        let recorded = record(|| {
            let _in = tracing::info_span!(target: "app::x", "startup").entered();
            tracing::info!(target: "jsonrpsee::x", "other crate");
            tracing::warn!(target: "opentelemetry_sdk", "the SDK's own");
            tracing::debug!(target: "app::x", "too fine");
            tracing::info_span!(target: "jsonrpsee::x", "query").in_scope(|| {});
        });
        let spans = recorded.spans();
        assert!(only_span(&spans, "startup").events.is_empty());
        assert_eq!(spans.len(), 1);
        assert!(recorded.logs().is_empty());
    }

    #[test]
    fn only_the_prefix_reaches_telemetry() {
        let recorded = record(|| {
            tracing::info!(target: "app::x", "from-x");
            tracing::info!(target: "other", "from-other");
            tracing::info!(target: "app::console", "from-console");
        });
        let logs = recorded.logs();
        assert_eq!(
            logs.len(),
            1,
            "{:?}",
            logs.iter().map(|l| l.record.body()).collect::<Vec<_>>()
        );
        assert!(format!("{:?}", logs[0].record.body()).contains("from-x"));
    }

    #[test]
    fn extra_targets_reach_telemetry_but_not_this_crates_own() {
        let (telemetry, recorded) = in_memory("appd", "app", vec!["shared::console"]);
        let telemetry = Telemetry {
            extra_targets: vec!["beals_", "shared"],
            ..telemetry
        };
        tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
            tracing::info!(target: "app::x", "from-app");
            tracing::warn!(target: "beals_files::watch", "from-files");
            tracing::debug!(target: "beals_files::watch", "too fine");
            tracing::warn!(target: "beals_telemetry", "from-own");
            tracing::info!(target: "shared::console", "from-private");
            tracing::info!(target: "other", "from-other");
        });
        let logs = recorded.logs();
        assert_eq!(logs.len(), 2, "{logs:?}");
        assert!(format!("{:?}", logs[0].record.body()).contains("from-app"));
        assert!(format!("{:?}", logs[1].record.body()).contains("from-files"));
    }

    #[test]
    fn children_of_a_private_target_are_private() {
        let private = ["app::console"];
        assert!(is_private("app::console", &private));
        assert!(is_private("app::console::x", &private));
        assert!(!is_private("app::consolex", &private));
        assert!(!is_private("app", &private));
        assert!(!is_private("app::x", &[]));
        let recorded = record(|| {
            tracing::info!(target: "app::console::x", "from-child");
            tracing::info!(target: "app::consolex", "from-sibling");
        });
        let logs = recorded.logs();
        assert_eq!(logs.len(), 1, "{logs:?}");
        assert!(format!("{:?}", logs[0].record.body()).contains("from-sibling"));
    }

    #[test]
    fn an_off_run_deletes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join("appd-logs-2020-01-01.jsonl");
        std::fs::write(&stale, "").unwrap();
        let env = |name: &str| (name == "APP_TELEMETRY").then(|| "off".to_owned());
        assert!(!start_with(options(dir.path()), env).unwrap().is_on());
        assert!(stale.exists());
        // A run that records does delete it.
        assert!(start_with(options(dir.path()), |_| None).unwrap().is_on());
        assert!(!stale.exists());
        shutdown();
    }

    #[test]
    fn version_and_attributes_are_on_the_resource() {
        let dir = tempfile::tempdir().unwrap();
        let telemetry = start_with(options(dir.path()), |_| None).unwrap();
        assert!(telemetry.is_on());
        // The resource has no accessor: read it from an exported line.
        tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
            tracing::info!(target: "app::x", "ready");
        });
        shutdown();
        let name = jsonl_files(dir.path())
            .into_iter()
            .find(|n| n.contains("-logs-"));
        let text = std::fs::read_to_string(dir.path().join(name.unwrap())).unwrap();
        let value: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        let attributes = value["resourceLogs"][0]["resource"]["attributes"]
            .as_array()
            .unwrap();
        let get = |key: &str| {
            attributes
                .iter()
                .find(|a| a["key"] == key)
                .map(|a| a["value"]["stringValue"].as_str().unwrap().to_owned())
        };
        assert_eq!(get("service.name").as_deref(), Some("appd"));
        assert_eq!(get("service.version").as_deref(), Some("1.2.3"));
        assert_eq!(get("app.instance").as_deref(), Some("dev"));
    }

    #[test]
    fn a_metric_event_feeds_only_metrics() {
        let recorded = record(|| {
            let _in = tracing::info_span!(target: "app::x", "input").entered();
            tracing::event!(
                target: METRICS,
                Level::INFO,
                monotonic_counter.actions = 1_u64,
                result = "ok"
            );
        });
        let metrics = recorded.metrics();
        let AggregatedMetrics::U64(MetricData::Sum(sum)) = metric(&metrics, "actions").data()
        else {
            panic!("actions isn't a u64 counter");
        };
        let point = sum.data_points().next().unwrap();
        assert_eq!(point.value(), 1);
        let attributes: HashMap<_, _> = point
            .attributes()
            .map(|kv| (kv.key.as_str(), kv.value.to_string()))
            .collect();
        assert_eq!(attributes, HashMap::from([("result", "ok".to_owned())]));
        assert!(recorded.logs().is_empty());
        assert!(only_span(&recorded.spans(), "input").events.is_empty());
    }

    #[test]
    fn ms_histograms_use_fine_buckets() {
        let recorded = record(|| {
            tracing::event!(
                target: METRICS,
                Level::INFO,
                histogram.input.to_audio_ms = 0.3_f64,
                histogram.input.steps = 3_u64,
            );
        });
        let metrics = recorded.metrics();
        let bounds = |name| match metric(&metrics, name).data() {
            AggregatedMetrics::F64(MetricData::Histogram(h)) => {
                h.data_points().next().unwrap().bounds().collect::<Vec<_>>()
            }
            AggregatedMetrics::U64(MetricData::Histogram(h)) => {
                h.data_points().next().unwrap().bounds().collect()
            }
            _ => panic!("{name} isn't a histogram"),
        };
        assert_eq!(bounds("input.to_audio_ms"), BUCKETS);
        assert_eq!(bounds("input.steps"), COUNTS);
    }

    #[test]
    fn without_metrics_there_is_no_metrics_file() {
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            metrics: false,
            ..options(dir.path())
        };
        let telemetry = start_with(options, |_| None).unwrap();
        tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
            tracing::event!(target: METRICS, Level::INFO, monotonic_counter.actions = 1_u64);
        });
        // A second start gives the first one's pipeline, and makes no files of its own.
        let other = tempfile::tempdir().unwrap();
        assert!(
            start_with(self::options(other.path()), |_| None)
                .unwrap()
                .is_on()
        );
        shutdown();
        assert!(
            jsonl_files(dir.path())
                .iter()
                .all(|f| !f.contains("-metrics-"))
        );
        assert_eq!(jsonl_files(other.path()), Vec::<String>::new());
    }

    #[test]
    fn off_switch_is_read_from_the_env_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let env = |value: &'static str| {
            move |name: &str| (name == "APP_TELEMETRY").then(|| value.to_owned())
        };
        let telemetry = start_with(options(dir.path()), env("OFF")).unwrap();
        assert!(!telemetry.is_on());
        tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
            tracing::info_span!(target: "app::x", "startup").in_scope(|| {});
        });
        shutdown();
        assert_eq!(jsonl_files(dir.path()), Vec::<String>::new());
        // Only "off" turns it off, and the prefix is the app's.
        assert!(start_with(options(dir.path()), env("on")).unwrap().is_on());
        shutdown();
    }

    #[test]
    fn process_gauges_reach_the_metrics_file() {
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            process_gauges: true,
            ..options(dir.path())
        };
        assert!(start_with(options, |_| None).unwrap().is_on());
        shutdown();
        let name = jsonl_files(dir.path())
            .into_iter()
            .find(|n| n.contains("-metrics-"));
        // An OS without a backend has nothing to record.
        let Ok(stats) = beals_platform::process_stats() else {
            let metrics = name.map(|n| std::fs::read_to_string(dir.path().join(n)).unwrap());
            assert!(!metrics.unwrap_or_default().contains("process."));
            return;
        };
        let metrics = std::fs::read_to_string(dir.path().join(name.unwrap())).unwrap();
        assert!(stats.memory.is_some());
        assert!(metrics.contains("process.memory.working_set"), "{metrics}");
    }

    #[test]
    fn local_files_off_writes_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            local_files: false,
            ..options(&dir.path().join("logs"))
        };
        let telemetry = start_with(options, |_| None).unwrap();
        assert!(telemetry.is_on());
        tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
            let _in = tracing::info_span!(target: "app::x", "startup").entered();
            tracing::info!(target: "app::x", "ready");
            tracing::event!(target: METRICS, Level::INFO, monotonic_counter.actions = 1_u64);
        });
        shutdown();
        assert!(!dir.path().join("logs").exists());
    }

    #[test]
    fn files_are_written_and_parse() {
        let dir = tempfile::tempdir().unwrap();
        let stale = "appd-logs-2020-01-01.jsonl";
        std::fs::write(dir.path().join(stale), "").unwrap();
        let telemetry = start_with(options(dir.path()), |_| None).unwrap();
        assert!(telemetry.is_on());
        tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
            let _in = tracing::info_span!(target: "app::x", "startup").entered();
            tracing::info!(target: "app::x", "ready");
            tracing::event!(target: METRICS, Level::INFO, monotonic_counter.actions = 1_u64);
        });
        shutdown();

        let today = jiff::ZonedDateTime::now().date();
        let expected = ["logs", "metrics", "traces"].map(|s| format!("appd-{s}-{today}.jsonl"));
        assert_eq!(jsonl_files(dir.path()), expected);
        for (name, key) in expected
            .iter()
            .zip(["resourceLogs", "resourceMetrics", "resourceSpans"])
        {
            let text = std::fs::read_to_string(dir.path().join(name)).unwrap();
            assert!(!text.is_empty(), "{name} is empty");
            for line in text.lines() {
                let value: serde_json::Value = serde_json::from_str(line).unwrap();
                assert!(value.get(key).is_some(), "{name}: {line}");
            }
        }
        let metrics = std::fs::read_to_string(dir.path().join(&expected[1])).unwrap();
        assert!(metrics.contains("\"actions\""), "{metrics}");
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn per_run(dir: &Path) -> Options {
        Options {
            files: Files::PerRun,
            ..options(dir)
        }
    }

    /// Runs `test` where it is another day than in UTC. The first use of the clock in the process
    /// reads the zone, and nextest gives each test a process.
    fn away_from_utc(test: impl FnOnce()) {
        let hour = jiff::Timestamp::now().as_second().rem_euclid(86_400) / 3_600;
        let zone = if hour < 11 { "<-12>12" } else { "<+14>-14" };
        temp_env::with_var("TZ", Some(zone), || {
            let utc = jiff::tz::TimeZone::UTC.to_datetime(jiff::Timestamp::now());
            assert_ne!(local_date(), utc.date());
            test();
        });
    }

    #[test]
    fn a_run_has_a_folder_with_files_named_by_the_local_day() {
        away_from_utc(|| {
            let dir = tempfile::tempdir().unwrap();
            let logs = dir.path().join("logs");
            let before = jiff::ZonedDateTime::now().datetime();
            let telemetry = start_with(per_run(&logs), |_| None).unwrap();
            let run = telemetry.run_dir().unwrap();
            let name = run.file_name().unwrap().to_str().unwrap();
            let (stamp, pid) = name.rsplit_once('_').unwrap();
            let started = jiff::civil::DateTime::strptime("%Y-%m-%d_%H-%M-%S", stamp).unwrap();
            assert!((started - before).get_seconds().abs() < 60, "{name}");
            assert_eq!(pid, std::process::id().to_string());

            // A second start has the same pipeline and folder.
            let again = start_with(per_run(&logs), |_| None).unwrap();
            assert_eq!(again.run_dir().as_ref(), Some(&run));
            crate::init_logging(&again, crate::Readable::new("my-app.log")).unwrap();
            tracing::info_span!(target: "app::x", "startup")
                .in_scope(|| tracing::info!(target: "app::x", "ready"));
            tracing::event!(target: METRICS, Level::INFO, monotonic_counter.actions = 1_u64);
            shutdown();

            assert_eq!(names(&logs), [name]);
            let day = local_date();
            let expected = [
                format!("logs-{day}.jsonl"),
                format!("metrics-{day}.jsonl"),
                format!("my-app-{day}.log"),
                format!("traces-{day}.jsonl"),
            ];
            assert_eq!(names(&run), expected);
            for file in expected {
                let text = std::fs::read_to_string(run.join(&file)).unwrap();
                assert!(!text.is_empty(), "{file} is empty");
            }
        });
    }

    #[test]
    fn with_telemetry_off_the_readable_log_still_has_a_run_folder() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        let telemetry = start_with(per_run(&logs), |_| Some("off".into())).unwrap();
        assert!(!telemetry.is_on() && telemetry.run_dir().is_none() && !logs.exists());
        let readable = crate::Readable {
            off_thread: true,
            ..crate::Readable::new("my-app")
        };
        crate::init_logging(&telemetry, readable).unwrap();
        tracing::info!(target: "app::x", "ready");
        crate::flush(Duration::from_secs(5));
        let run = telemetry.run_dir().unwrap();
        assert_eq!(run.parent(), Some(logs.as_path()));
        let file = format!("my-app-{}.log", local_date());
        assert_eq!(names(&run), [file.as_str()]);
        let text = std::fs::read_to_string(run.join(file)).unwrap();
        assert!(text.contains("ready"), "{text}");
    }

    #[test]
    fn no_run_folder_without_files() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        let mut options = per_run(&logs);
        options.local_files = false;
        let telemetry = start_with(options, |_| None).unwrap();
        let readable = crate::Readable {
            file: false,
            ..crate::Readable::new("app.log")
        };
        crate::init_logging(&telemetry, readable).unwrap();
        tracing::info!(target: "app::x", "ready");
        shutdown();
        assert!(telemetry.is_on() && telemetry.run_dir().is_none() && !logs.exists());
    }

    #[test]
    fn how_long_daily_files_are_kept_can_be_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let back = |days: i32| {
            let day = local_date().saturating_sub(jiff::Span::new().days(days));
            dir.path().join(format!("appd-logs-{day}.jsonl"))
        };
        for days in [1, 3, 10] {
            std::fs::write(back(days), "").unwrap();
        }
        let start = |keep_days| {
            let options = Options {
                keep_days,
                ..options(dir.path())
            };
            start_with(options, |_| None).unwrap();
            [1, 3, 10].map(|days| back(days).exists())
        };
        assert_eq!(start(None), [true, true, true]);
        assert_eq!(start(Some(5)), [true, true, false]);
        assert_eq!(start(Some(2)), [true, false, false]);
    }

    #[test]
    fn an_unwritable_log_dir_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a file");
        std::fs::write(&file, "").unwrap();
        let result = start(options(&file));
        assert!(
            matches!(result, Err(TelemetryError::Dir(_))),
            "{:?}",
            result.err()
        );
        // And below a file, as when a parent isn't a folder.
        let result = start_with(options(&file.join("logs")), |_| None);
        assert!(matches!(result, Err(TelemetryError::Dir(_))));
    }

    #[cfg(feature = "delivery")]
    mod delivery {
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        use super::*;
        use crate::delivery::{Delivery, Drainer, Outcome, Sender, Signal, Spool, install_id};

        fn drains() -> usize {
            crate::delivery::DRAINS.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn delivering(dir: &Path) -> Options {
            let mut delivery = Delivery::new("https://127.0.0.1:9", "token", false);
            delivery.install_id_key = Some("install.id");
            Options {
                delivery: Some(delivery),
                ..options(dir)
            }
        }

        fn spool_dir(dir: &Path) -> std::path::PathBuf {
            dir.join("data").join("spool")
        }

        fn open(dir: &Path) -> Spool {
            Spool::open(spool_dir(dir), 1 << 20).unwrap()
        }

        fn files(dir: &Path) -> usize {
            std::fs::read_dir(spool_dir(dir)).unwrap().count()
        }

        /// A spool holding two files, as an earlier run with delivery on would leave.
        fn seeded(dir: &Path) {
            let spool = open(dir);
            spool.put(Signal::Traces, b"a").unwrap();
            spool.put(Signal::Logs, b"b").unwrap();
            assert_eq!(files(dir), 3); // And `rejected/`.
        }

        type Posts = Vec<(Signal, Vec<u8>)>;
        struct Fake(Arc<Mutex<Posts>>);

        impl Sender for Fake {
            fn post(&self, signal: Signal, body: &[u8]) -> Outcome {
                self.0.lock().unwrap().push((signal, body.to_vec()));
                Outcome::Sent
            }
        }

        fn only_line(dir: &Path, signal: &str) -> String {
            let name = jsonl_files(dir)
                .into_iter()
                .find(|n| n.contains(signal))
                .unwrap();
            let text = std::fs::read_to_string(dir.join(name)).unwrap();
            assert_eq!(text.lines().count(), 1, "{text}");
            text.lines().next().unwrap().to_owned()
        }

        #[test]
        fn one_line_reaches_file_and_spool() {
            let dir = tempfile::tempdir().unwrap();
            let telemetry = start_with(delivering(dir.path()), |_| None).unwrap();
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info_span!(target: "app::x", "startup").in_scope(|| {});
            });
            shutdown();
            let line = only_line(dir.path(), "-traces-");
            let spool = open(dir.path());
            let traces: Vec<_> = spool
                .pending()
                .unwrap()
                .into_iter()
                .filter(|e| e.signal == Signal::Traces)
                .collect();
            assert_eq!(traces.len(), 1);
            assert!(traces[0].path.to_string_lossy().ends_with(".traces.json"));
            assert_eq!(Spool::read(&traces[0]).unwrap(), line.as_bytes());
        }

        #[test]
        fn end_to_end_through_a_fake_sender() {
            let dir = tempfile::tempdir().unwrap();
            let telemetry = start_with(delivering(dir.path()), |_| None).unwrap();
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                let _in = tracing::info_span!(target: "app::x", "startup").entered();
                tracing::info!(target: "app::x", "ready");
                tracing::event!(target: METRICS, Level::INFO, monotonic_counter.actions = 1_u64);
            });
            assert_eq!(
                crate::flush(Duration::from_secs(5)),
                crate::FlushReport::Flushed
            );

            let spool = open(dir.path());
            let sent = Arc::new(Mutex::new(Vec::new()));
            Drainer::new(Duration::ZERO).drain_once(&spool, &Fake(sent.clone()));
            let sent = sent.lock().unwrap();
            assert_eq!(sent.len(), 3, "{sent:?}");
            let id = install_id(&dir.path().join("data")).unwrap();
            let mut keys = Vec::new();
            for (_, body) in sent.iter() {
                let value: serde_json::Value = serde_json::from_slice(body).unwrap();
                let (key, resources) = value.as_object().unwrap().iter().next().unwrap();
                keys.push(key.clone());
                let attributes = resources[0]["resource"]["attributes"].as_array().unwrap();
                let found = attributes.iter().find(|a| a["key"] == "install.id");
                assert_eq!(found.unwrap()["value"]["stringValue"], id.as_str(), "{key}");
                if key == "resourceMetrics" {
                    let text = String::from_utf8_lossy(body);
                    assert!(
                        text.contains("spool.bytes") && text.contains("spool.refused"),
                        "{text}"
                    );
                }
            }
            keys.sort();
            assert_eq!(keys, ["resourceLogs", "resourceMetrics", "resourceSpans"]);
            assert!(spool.pending().unwrap().is_empty());
        }

        /// Only a process that sends can be refused.
        #[test]
        fn the_process_that_sends_counts_refusals() {
            let dir = tempfile::tempdir().unwrap();
            let mut options = delivering(dir.path());
            options.delivery.as_mut().unwrap().drain = true;
            let telemetry = start_with(options, |_| None).unwrap();
            // The first batch, so that `spool.bytes` has a value.
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info!(target: "app::x", "ready");
            });
            crate::flush(Duration::from_secs(5)); // The metrics last.
            let metrics = only_line(dir.path(), "-metrics-");
            let spool: serde_json::Value = serde_json::from_str(&metrics).unwrap();
            let scopes = &spool["resourceMetrics"][0]["scopeMetrics"];
            let all = scopes.as_array().unwrap().iter();
            let mut all = all.flat_map(|scope| scope["metrics"].as_array().unwrap());
            let bytes = all.find(|metric| metric["name"] == "spool.bytes");
            assert_eq!(bytes.expect("spool.bytes")["unit"], "By");
            for name in ["spool.refused", "spool.rejected", "spool.auth_failures"] {
                assert!(
                    metrics.contains(&format!("\"{name}\"")),
                    "{name}: {metrics}"
                );
            }
        }

        #[test]
        fn no_install_id_without_a_key() {
            let dir = tempfile::tempdir().unwrap();
            let mut options = delivering(dir.path());
            options.delivery.as_mut().unwrap().install_id_key = None;
            let telemetry = start_with(options, |_| None).unwrap();
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info!(target: "app::x", "ready");
            });
            shutdown();
            assert!(!dir.path().join("data").join("install-id").exists());
            assert!(!only_line(dir.path(), "-logs-").contains("install.id"));
        }

        #[test]
        fn a_spool_that_cannot_be_opened_leaves_local_files() {
            let dir = tempfile::tempdir().unwrap();
            // A file where the data folder should be: neither the spool nor the install ID can exist.
            std::fs::write(dir.path().join("data"), "").unwrap();
            let telemetry = start_with(delivering(dir.path()), |_| None).unwrap();
            assert!(telemetry.is_on());
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info!(target: "app::x", "ready");
            });
            shutdown();
            assert!(only_line(dir.path(), "-logs-").contains("ready"));
        }

        #[test]
        fn starting_does_not_list_the_spool() {
            let dir = tempfile::tempdir().unwrap();
            seeded(dir.path());
            crate::delivery::LISTED.take();
            assert!(
                start_with(delivering(dir.path()), |_| None)
                    .unwrap()
                    .is_on()
            );
            assert_eq!(crate::delivery::LISTED.take(), Vec::<PathBuf>::new());
        }

        #[test]
        fn delivery_off_purges_the_spool() {
            let dir = tempfile::tempdir().unwrap();
            seeded(dir.path());
            let telemetry = start_with(options(dir.path()), |_| None).unwrap();
            assert!(telemetry.is_on());
            assert_eq!(files(dir.path()), 0);
        }

        #[test]
        fn delivery_off_by_env_purges_the_spool() {
            let dir = tempfile::tempdir().unwrap();
            seeded(dir.path());
            let env = |name: &str| (name == "APP_TELEMETRY").then(|| "off".to_owned());
            assert!(!start_with(delivering(dir.path()), env).unwrap().is_on());
            assert_eq!(files(dir.path()), 0);
        }

        #[test]
        fn the_https_scheme_is_matched_in_any_case() {
            for endpoint in ["HTTPS://collector.example", "Https://collector.example"] {
                let dir = tempfile::tempdir().unwrap();
                seeded(dir.path());
                let mut options = delivering(dir.path());
                options.delivery = Some(Delivery::new(endpoint, "token", false));
                assert!(start_with(options, |_| None).unwrap().is_on());
                // Delivery is on, so the spool is not purged.
                assert_eq!(files(dir.path()), 3, "{endpoint}");
            }
            for endpoint in ["http://collector.example", "https:/x", "", "https"] {
                assert!(!is_https(endpoint), "{endpoint}");
            }
        }

        /// Records one message and says what the spool holds.
        fn spooled(telemetry: &Telemetry, dir: &Path) -> String {
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info!(target: "app::x", "ready");
            });
            shutdown();
            let pending = open(dir).pending().unwrap();
            let bodies = pending.iter().map(|e| Spool::read(e).unwrap());
            let bodies: Vec<_> = bodies.map(|b| String::from_utf8(b).unwrap()).collect();
            bodies.concat()
        }

        #[test]
        fn an_unusable_log_folder_does_not_stop_sending() {
            let dir = tempfile::tempdir().unwrap();
            let logs = dir.path().join("logs");
            std::fs::write(&logs, "").unwrap();
            let lost = || Options {
                log_dir: logs.clone(),
                ..delivering(dir.path())
            };
            let telemetry = start_with(lost(), |_| None).unwrap();
            assert!(telemetry.is_on());
            let error = telemetry.lost_files().unwrap().kind();
            let warned = crate::delivery::WARNED.take();
            assert_eq!(warned.len(), 1, "{warned:?}");
            // A later start has the first one's pipeline, and what it lost.
            let again = start_with(lost(), |_| None).unwrap();
            assert_eq!(again.lost_files().map(std::io::Error::kind), Some(error));
            assert_eq!(crate::delivery::WARNED.take(), Vec::<String>::new());
            assert!(spooled(&telemetry, dir.path()).contains("ready"));
        }

        #[test]
        fn a_file_that_cannot_be_opened_loses_the_files_only() {
            let dir = tempfile::tempdir().unwrap();
            let taken = format!("appd-logs-{}.jsonl", local_date());
            std::fs::create_dir(dir.path().join(taken)).unwrap();
            let without = start_with(options(dir.path()), |_| None);
            assert!(matches!(without, Err(TelemetryError::Dir(_))));
            let telemetry = start_with(delivering(dir.path()), |_| None).unwrap();
            assert!(telemetry.lost_files().is_some());
            assert!(spooled(&telemetry, dir.path()).contains("ready"));
        }

        /// The readable log goes to the same folder, so it is lost too, but nothing fails.
        #[test]
        fn logging_goes_on_after_a_run_folder_was_lost() {
            let dir = tempfile::tempdir().unwrap();
            let logs = dir.path().join("logs");
            std::fs::write(&logs, "").unwrap();
            let options = Options {
                files: Files::PerRun,
                log_dir: logs.clone(),
                ..delivering(dir.path())
            };
            let telemetry = start_with(options, |_| None).unwrap();
            assert!(telemetry.lost_files().is_some());
            crate::init_logging(&telemetry, crate::Readable::new("app.log")).unwrap();
            tracing::info!(target: "app::x", "ready");
            shutdown();
            assert_eq!(telemetry.run_dir(), None);
            assert!(logs.is_file());
            assert_eq!(names(dir.path()), ["data", "logs"]);
            assert!(!open(dir.path()).pending().unwrap().is_empty());
        }

        #[test]
        fn an_unusable_log_folder_is_an_error_with_nothing_to_send() {
            let dir = tempfile::tempdir().unwrap();
            let logs = dir.path().join("logs");
            std::fs::write(&logs, "").unwrap();
            let start = |options: Options| {
                let options = Options {
                    log_dir: logs.clone(),
                    ..options
                };
                start_with(options, |_| None)
            };
            let nowhere = Options {
                data_dir: PathBuf::new(),
                ..delivering(dir.path())
            };
            let without = [
                options(dir.path()),
                keeping(dir.path(), "http://e.example"),
                nowhere,
            ];
            for options in without {
                assert!(matches!(start(options), Err(TelemetryError::Dir(_))));
                assert_eq!(names(dir.path()), ["logs"]);
            }
            // The spool can't be opened either.
            std::fs::write(dir.path().join("data"), "").unwrap();
            let neither = start(delivering(dir.path()));
            assert!(matches!(neither, Err(TelemetryError::Dir(_))));
        }

        #[test]
        fn two_first_starts_at_once_start_one_drain() {
            let dir = tempfile::tempdir().unwrap();
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|s| {
                for _ in 0..2 {
                    s.spawn(|| {
                        let mut options = delivering(dir.path());
                        options.delivery.as_mut().unwrap().drain = true;
                        barrier.wait();
                        assert!(start_with(options, |_| None).unwrap().is_on());
                    });
                }
            });
            assert_eq!(drains(), 1);
        }

        fn keeping(dir: &Path, endpoint: &str) -> Options {
            let mut options = delivering(dir);
            let delivery = options.delivery.as_mut().unwrap();
            delivery.endpoint = endpoint.to_owned();
            delivery.keep_unsent = true;
            delivery.drain = true;
            options
        }

        /// A build with no server: another build's spool stays as it is, stale files included.
        #[test]
        fn keep_unsent_leaves_the_spool_alone_without_a_usable_endpoint() {
            let dir = tempfile::tempdir().unwrap();
            seeded(dir.path());
            let stale = spool_dir(dir.path()).join("0000000000001-1-000001.logs.tmp");
            let file = std::fs::File::create(&stale).unwrap();
            file.set_modified(std::time::UNIX_EPOCH).unwrap();
            let before = names(&spool_dir(dir.path()));
            let telemetry = start_with(keeping(dir.path(), ""), |_| None).unwrap();
            assert!(telemetry.is_on());
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info!(target: "app::x", "ready");
            });
            shutdown();
            assert_eq!(names(&spool_dir(dir.path())), before);
            assert_eq!(drains(), 0);
            assert!(!dir.path().join("data").join("install-id").exists());
            assert!(only_line(dir.path(), "-logs-").contains("ready"));
        }

        #[test]
        fn keep_unsent_makes_no_spool() {
            let dir = tempfile::tempdir().unwrap();
            let options = keeping(dir.path(), "http://collector.example");
            assert!(start_with(options, |_| None).unwrap().is_on());
            assert!(!dir.path().join("data").exists());
        }

        #[test]
        fn keep_unsent_still_delivers_to_a_usable_endpoint() {
            let dir = tempfile::tempdir().unwrap();
            let mut options = keeping(dir.path(), "https://127.0.0.1:9");
            options.delivery.as_mut().unwrap().drain = false;
            let telemetry = start_with(options, |_| None).unwrap();
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info!(target: "app::x", "ready");
            });
            shutdown();
            assert!(!open(dir.path()).pending().unwrap().is_empty());
        }

        /// Whether the spool is left alone, for every combination of `off`, `delivery` and
        /// `keep_unsent`. Off, the spool is never added to or sent, and no install ID is made.
        #[test]
        fn off_purges_unless_keep_unsent_says_to_keep() {
            let off = |name: &str| (name == "APP_TELEMETRY").then(|| "off".to_owned());
            for endpoint in ["https://collector.example", "http://collector.example", ""] {
                for (keep_unsent, kept) in [(true, true), (false, false)] {
                    let dir = tempfile::tempdir().unwrap();
                    seeded(dir.path());
                    let before = names(&spool_dir(dir.path()));
                    let mut options = keeping(dir.path(), endpoint);
                    options.delivery.as_mut().unwrap().keep_unsent = keep_unsent;
                    assert!(!start_with(options, off).unwrap().is_on());
                    let left = names(&spool_dir(dir.path()));
                    let expected = if kept { before } else { Vec::new() };
                    assert_eq!(left, expected, "{endpoint}, keep_unsent: {keep_unsent}");
                    assert_eq!(drains(), 0);
                    assert!(!dir.path().join("data").join("install-id").exists());
                }
            }
            // Opted out for good, with and without the variable.
            for env in [Some("off".to_owned()), None] {
                let dir = tempfile::tempdir().unwrap();
                seeded(dir.path());
                start_with(options(dir.path()), |_| env.clone()).unwrap();
                assert_eq!(files(dir.path()), 0, "{env:?}");
            }
        }

        /// An app that can't find its data folder passes an empty path, which is the current folder.
        #[test]
        fn an_empty_data_dir_is_never_touched() {
            let dir = tempfile::tempdir().unwrap();
            // This test's own process, under nextest.
            std::env::set_current_dir(dir.path()).unwrap();
            let planted = Path::new("spool").join("0000000000001-1-000001.logs.json");
            std::fs::create_dir("spool").unwrap();
            std::fs::write(&planted, "x").unwrap();
            let nowhere = |delivery| Options {
                data_dir: PathBuf::new(),
                delivery,
                ..options(&dir.path().join("logs"))
            };
            let off = |_: &str| Some("off".to_owned());
            start_with(nowhere(None), off).unwrap();
            assert!(planted.exists());
            let sending = delivering(dir.path()).delivery;
            let telemetry = start_with(nowhere(sending), |_| None).unwrap();
            assert_eq!(crate::delivery::WARNED.take().len(), 1);
            start_with(nowhere(None), |_| None).unwrap();
            tracing::subscriber::with_default(registry().with(telemetry.layer()), || {
                tracing::info!(target: "app::x", "ready");
            });
            shutdown();
            assert_eq!(names(Path::new(".")), ["logs", "spool"]);
            assert_eq!(names(Path::new("spool")).len(), 1);
            assert!(only_line(&dir.path().join("logs"), "-logs-").contains("ready"));
            let refused = install_id(Path::new("")).unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
            assert_eq!(names(Path::new(".")), ["logs", "spool"]);
        }

        /// The first start of a process, with delivery off for good.
        #[test]
        fn an_empty_data_dir_is_not_purged_without_delivery() {
            let dir = tempfile::tempdir().unwrap();
            std::env::set_current_dir(dir.path()).unwrap();
            let planted = Path::new("spool").join("0000000000001-1-000001.logs.json");
            std::fs::create_dir("spool").unwrap();
            std::fs::write(&planted, "x").unwrap();
            let options = Options {
                data_dir: PathBuf::new(),
                ..options(&dir.path().join("logs"))
            };
            assert!(start_with(options, |_| None).unwrap().is_on());
            assert!(planted.exists());
        }

        #[test]
        fn delivery_off_for_an_http_endpoint_purges_the_spool() {
            let dir = tempfile::tempdir().unwrap();
            seeded(dir.path());
            let mut options = delivering(dir.path());
            options.delivery = Some(Delivery::new("http://collector.example", "token", true));
            assert!(start_with(options, |_| None).unwrap().is_on());
            assert_eq!(files(dir.path()), 0);
        }
    }

    #[cfg(unix)]
    #[test]
    fn root_does_not_start_where_someone_else_can_change_the_log_folder() {
        for files in [Files::Daily, Files::PerRun] {
            let dir = tempfile::tempdir().unwrap();
            let old = dir.path().join("appd-logs-2020-01-01.jsonl");
            std::fs::write(&old, "").unwrap();
            if !crate::folder::unix::pass_for_root() {
                return;
            }
            let options = Options {
                files,
                ..options(dir.path())
            };
            let started = start_with(options, |_| None);
            assert!(matches!(started, Err(TelemetryError::Dir(_))));
            assert!(old.exists());
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }
}
