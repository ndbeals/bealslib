//! Passing a trace to another process as a W3C `traceparent`.

use std::collections::HashMap;
use std::process::Command;

use opentelemetry::propagation::TextMapPropagator as _;
use opentelemetry::trace::TraceContextExt as _;
use opentelemetry::{Context, KeyValue};
use opentelemetry_sdk::propagation::TraceContextPropagator;
use tracing::Span;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

use crate::{Parent, TRACEPARENT};

/// The key of the W3C carrier.
const KEY: &str = "traceparent";
/// `00-<32 hex>-<16 hex>-<2 hex>`.
const LEN: usize = 55;

/// The innermost entered span that telemetry records, as a `traceparent`. `None` outside one, or
/// with telemetry off.
#[must_use]
pub fn current_traceparent() -> Option<String> {
    // The context rather than `Span::current`: that can be another crate's span, which telemetry
    // doesn't record.
    let context = Context::current();
    if !context.span().span_context().is_valid() {
        return None;
    }
    let mut carrier = HashMap::new();
    TraceContextPropagator::new().inject_context(&context, &mut carrier);
    carrier.remove(KEY)
}

/// Makes `span` a child of the span `traceparent` names. Only works before `span` is first
/// entered. False, changing nothing, if the value isn't a version 00 `traceparent`, the span has
/// started, or telemetry is off. (A span telemetry doesn't take can give true: nothing records it.)
#[must_use]
pub fn set_parent(span: &Span, traceparent: &str) -> bool {
    if !well_formed(traceparent) {
        return false;
    }
    let carrier = HashMap::from([(KEY.to_owned(), traceparent.to_owned())]);
    let context = TraceContextPropagator::new().extract_with_context(&Context::new(), &carrier);
    context.span().span_context().is_valid() && span.set_parent(context).is_ok()
}

/// The version 00 layout. The SDK's parser also takes parts of other lengths, signs and capitals.
fn well_formed(traceparent: &str) -> bool {
    traceparent.len() == LEN
        && traceparent.starts_with("00-")
        && traceparent.bytes().enumerate().all(|(i, b)| match i {
            2 | 35 | 52 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// Sets `TRACEPARENT` for `command` to the current span. With none, `command` gets no
/// `TRACEPARENT` at all, so it never inherits a stale one.
pub fn pass_trace(command: &mut Command) {
    match current_traceparent() {
        Some(traceparent) => command.env(TRACEPARENT, traceparent),
        None => command.env_remove(TRACEPARENT),
    };
}

impl Parent {
    /// Makes `span`, not yet entered, a child of the parent process's span, if it passed one.
    pub fn set_on(&self, span: &Span) {
        if let Some(traceparent) = self.traceparent() {
            let _ = set_parent(span, traceparent);
        }
    }
}

/// Adds an event to `span` in the traces only: the readable logs never see it.
pub fn span_event(
    span: &tracing::Span,
    name: &'static str,
    attributes: impl IntoIterator<Item = (&'static str, opentelemetry::Value)>,
) {
    let attributes = attributes.into_iter().map(|(k, v)| KeyValue::new(k, v));
    span.add_event(name, attributes.collect());
}

#[cfg(test)]
mod tests {
    use opentelemetry::trace::SpanId;
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::{fmt, registry};

    use super::*;
    use crate::pipeline::{Recorded, in_memory};

    /// Runs `f` with an in-memory pipeline's layer next to one that takes everything, as a
    /// binary's readable log can: without it, spans the pipeline refuses wouldn't exist at all.
    fn record(f: impl FnOnce()) -> Recorded {
        let (telemetry, recorded) = in_memory("appd", "app", vec!["app::console"]);
        let readable = fmt::layer().with_writer(std::io::sink);
        tracing::subscriber::with_default(registry().with(telemetry.layer()).with(readable), f);
        recorded
    }

    fn only_span<'a>(
        spans: &'a [opentelemetry_sdk::trace::SpanData],
        name: &str,
    ) -> &'a opentelemetry_sdk::trace::SpanData {
        let named: Vec<_> = spans.iter().filter(|s| s.name == name).collect();
        assert_eq!(named.len(), 1, "spans named {name}: {spans:?}");
        named[0]
    }

    #[test]
    fn traceparent_round_trips() {
        let mut sent = None;
        let mut parented = false;
        let recorded = record(|| {
            let first = tracing::info_span!(target: "app::x", "first");
            sent = first.in_scope(|| {
                // Another crate's span in between, filtered from telemetry, doesn't hide ours.
                tracing::trace_span!(target: "jsonrpsee::x", "call").in_scope(|| {
                    let between = tracing::Span::current()
                        .metadata()
                        .map(tracing::Metadata::target);
                    assert_eq!(between, Some("jsonrpsee::x"));
                    current_traceparent()
                })
            });
            let second = tracing::info_span!(target: "app::x", "second");
            parented = set_parent(&second, sent.as_deref().unwrap());
            second.in_scope(|| {});
        });
        let spans = recorded.spans();
        let first = &only_span(&spans, "first").span_context;
        let second = only_span(&spans, "second");
        assert!(parented);
        // Flags 01: sampled. (The crates.io SDK lacks the random-trace-ID flag.)
        assert_eq!(
            sent.unwrap(),
            format!("00-{}-{}-01", first.trace_id(), first.span_id())
        );
        assert_eq!(second.span_context.trace_id(), first.trace_id());
        assert_eq!(second.parent_span_id, first.span_id());
    }

    #[test]
    fn there_is_no_traceparent_outside_a_span() {
        let mut outside = Some(String::new());
        let mut command = std::process::Command::new("x");
        record(|| {
            outside = current_traceparent();
            pass_trace(&mut command);
        });
        assert_eq!(outside, None);
        // One this process still had (only Windows removes it) isn't passed on.
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(envs, [("TRACEPARENT".as_ref(), None)]);
    }

    #[test]
    fn a_spawned_process_gets_the_current_span() {
        let mut command = std::process::Command::new("x");
        let mut current = None;
        record(|| {
            let _in = tracing::info_span!(target: "app::x", "spawn").entered();
            current = current_traceparent();
            pass_trace(&mut command);
        });
        assert!(current.is_some());
        let envs: Vec<_> = command.get_envs().collect();
        assert_eq!(
            envs,
            [(
                "TRACEPARENT".as_ref(),
                current.as_deref().map(AsRef::as_ref)
            )]
        );
    }

    #[test]
    fn a_bad_traceparent_is_refused() {
        let good = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
        // Long enough to matter, and with leading zeros the SDK's parser would take it.
        let long = good.replacen("0a", &format!("{}a", "0".repeat(10_000)), 1);
        let bad = [
            // What the SDK's parser would take: parts of the wrong length, a sign, a spare dash.
            "00-0af7651916cd43dd8448eb211c80319-b7ad6b7169203331-001",
            "00-0af7651916cd43dd8448eb211c80319c-b7ad6b716920333-001",
            "00-+af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
            "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-1-",
            "00-0AF7651916CD43DD8448EB211C80319C-b7ad6b7169203331-01",
            "",
            "00-zz",
            "01-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
            "00-00000000000000000000000000000000-b7ad6b7169203331-01",
            "00-zzf7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01",
            &long,
        ];
        let recorded = record(|| {
            for value in bad {
                let span = tracing::info_span!(target: "app::x", "bad");
                assert!(!set_parent(&span, value), "{value:.60}");
            }
            let span = tracing::info_span!(target: "app::x", "good");
            assert!(set_parent(&span, good));
        });
        let spans = recorded.spans();
        let refused: Vec<_> = spans.iter().filter(|s| s.name == "bad").collect();
        assert_eq!(refused.len(), bad.len());
        for span in refused {
            assert_eq!(span.parent_span_id, SpanId::INVALID);
        }
    }

    #[test]
    fn an_unsampled_parent_is_still_recorded() {
        let recorded = record(|| {
            let span = tracing::info_span!(target: "app::x", "child");
            let parent = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-00";
            assert!(set_parent(&span, parent));
            span.in_scope(|| {
                // Too late: the span has started.
                assert!(!set_parent(&tracing::Span::current(), parent));
            });
        });
        let spans = recorded.spans();
        let child = only_span(&spans, "child");
        assert_eq!(child.parent_span_id.to_string(), "b7ad6b7169203331");
    }
}
