//! Serving a jsonrpsee [`RpcModule`] over line-framed local-socket connections.

use super::line_codec;
use crate::AsyncListener;
use futures_lite::StreamExt;
use interprocess::local_socket::tokio::Stream;
use jsonrpsee::types::{
    ErrorCode, ErrorObject, Id, InvalidRequest, Notification, Response, ResponsePayload,
};
use jsonrpsee::{ConnectionId, RpcModule};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio_util::codec::FramedRead;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::{Instrument as _, info_span};

/// Per-connection queue depth for outgoing lines, and per-call buffer for subscription
/// notifications.
pub const SUBSCRIPTION_BUFFER: usize = 256;

/// How many calls one connection may have running at once; further lines wait to be read.
const CALLS_PER_CONNECTION: usize = 16;

/// Pause after a failed accept, so a persistent error doesn't spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// At shutdown, how long subscriptions' final notifications may take to reach the writer.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(250);

/// Notifications of one call; ends at once for anything but a subscription.
type Notifications = mpsc::Receiver<Box<RawValue>>;

/// Who sent a call. [`serve`] puts one in each connection's module extensions; a method
/// declared `with_extensions` reads it with `ext.get::<Peer>()`.
#[derive(Debug, Clone)]
pub struct Peer {
    /// Unique among this server's connections.
    pub id: ConnectionId,
    /// Cancelled once the connection has closed.
    pub closed: CancellationToken,
}

/// What became of one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Answered with a result.
    Ok,
    /// Answered with an error; the error's code.
    Error(i64),
    /// Owed no answer (a notification).
    None,
}

/// Telemetry for [`serve`]. A message's params and results never reach it: only the method
/// name, the string members named by [`Hooks::members`], the [`Outcome`] and the duration.
pub trait Hooks: Send + Sync + 'static {
    /// Top-level members of a message (beside `jsonrpc`, `id`, `method`, `params`) to pass to
    /// [`Hooks::span`], such as a trace parent.
    fn members(&self) -> &'static [&'static str] {
        &[]
    }

    /// The span one message is answered in. `method` is `"unknown"` for a method the module
    /// doesn't have; `members` is in the order of [`Hooks::members`], `None` where a member is
    /// missing or not a string.
    fn span(&self, method: &'static str, members: &[Option<String>]) -> tracing::Span {
        let _ = members;
        info_span!("ipc.request", rpc.method = method)
    }

    /// One message has been answered, in `took`.
    fn finished(&self, method: &'static str, outcome: &Outcome, took: Duration) {
        let _ = (method, outcome, took);
    }

    /// The number of open connections changed to `open`.
    fn connections(&self, open: u64) {
        let _ = open;
    }
}

/// [`Hooks`] that do nothing beyond the default span.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHooks;

impl Hooks for NoHooks {}

/// Accepts connections and answers each line through `module` until `shutdown` fires, then
/// returns once every connection task has ended: each gets [`SHUTDOWN_GRACE`] to pass on its
/// subscriptions' final notifications and again to write out what is queued. Callers should
/// still bound the wait.
///
/// Callers with an `RpcModule<T>` (e.g. from `into_rpc()`) merge it into `RpcModule::new(())`.
pub async fn serve(
    listener: AsyncListener,
    module: RpcModule<()>,
    shutdown: CancellationToken,
    hooks: Arc<dyn Hooks>,
) {
    let module = Arc::new(module);
    let connections = TaskTracker::new();
    let open = Arc::new(AtomicU64::new(0));
    let mut next_id = 0;
    loop {
        let accepted = tokio::select! {
            () = shutdown.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok(stream) => {
                next_id += 1;
                let counted = Counted::new(open.clone(), hooks.clone());
                let client = connection(
                    stream,
                    module.clone(),
                    shutdown.clone(),
                    ConnectionId(next_id),
                    hooks.clone(),
                );
                connections.spawn(async move {
                    client.await;
                    drop(counted);
                });
            }
            Err(error) => {
                tracing::warn!(%error, "accepting an IPC connection failed");
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    () = tokio::time::sleep(ACCEPT_RETRY) => {}
                }
            }
        }
    }
    drop(listener);
    connections.close();
    connections.wait().await;
}

/// Counts one connection while it lives, for [`Hooks::connections`].
struct Counted {
    open: Arc<AtomicU64>,
    hooks: Arc<dyn Hooks>,
}

impl Counted {
    fn new(open: Arc<AtomicU64>, hooks: Arc<dyn Hooks>) -> Self {
        hooks.connections(open.fetch_add(1, Ordering::Relaxed) + 1);
        Counted { open, hooks }
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.hooks
            .connections(self.open.fetch_sub(1, Ordering::Relaxed) - 1);
    }
}

/// One client: answers up to [`CALLS_PER_CONNECTION`] lines side by side, so a slow call doesn't
/// hold up the ones behind it (each response carries its id); each line's task then forwards its
/// subscription notifications into the same writer.
async fn connection(
    stream: Stream,
    module: Arc<RpcModule<()>>,
    shutdown: CancellationToken,
    id: ConnectionId,
    hooks: Arc<dyn Hooks>,
) {
    let peer = Peer {
        id,
        closed: CancellationToken::new(),
    };
    let _closed = peer.closed.clone().drop_guard();
    // A clone shares the methods; only the extensions are this connection's own.
    let mut module = RpcModule::clone(&module);
    module.extensions_mut().insert(peer);
    let module = Arc::new(module);
    let (reader, writer) = tokio::io::split(stream);
    let mut lines = FramedRead::new(reader, line_codec());
    let (out, out_rx) = mpsc::channel(SUBSCRIPTION_BUFFER);
    let writer = tokio::spawn(write_lines(writer, out_rx));
    // One task per line: it answers the line, then forwards its subscriptions' notifications.
    let mut calls = JoinSet::new();
    // A permit per call being answered (not while it forwards notifications).
    let running = Arc::new(Semaphore::new(CALLS_PER_CONNECTION));

    loop {
        let next = tokio::select! {
            () = shutdown.cancelled() => {
                // Subscriptions end with a "shutting down" error notification on the same
                // token, and calls still running may finish (a shutdown method answers); give
                // them a moment to pass those on before aborting them.
                let drain = async { while calls.join_next().await.is_some() {} };
                let _ = tokio::time::timeout(SHUTDOWN_GRACE, drain).await;
                break;
            }
            next = async {
                let permit = running.clone().acquire_owned().await.expect("never closed");
                (permit, lines.next().await)
            } => next,
        };
        let (permit, next) = next;
        let line = match next {
            None => break,
            Some(Ok(line)) => line,
            Some(Err(error)) => {
                tracing::debug!(%error, "closing IPC connection after an unreadable line");
                break;
            }
        };
        calls.spawn(answer(
            module.clone(),
            line,
            out.clone(),
            permit,
            hooks.clone(),
        ));
        while calls.try_join_next().is_some() {}
    }

    // Aborting the calls drops their notification receivers, so server-side subscriptions see
    // closed sinks. Then the writer drains what's queued and ends once every sender is gone; at
    // shutdown only briefly, since a client that isn't reading would hold it forever.
    calls.shutdown().await;
    drop(out);
    if shutdown.is_cancelled() {
        let mut writer = writer;
        if tokio::time::timeout(SHUTDOWN_GRACE, &mut writer)
            .await
            .is_err()
        {
            writer.abort();
        }
    } else {
        let _ = writer.await;
    }
}

/// Answers one line, then forwards its subscriptions' notifications until they end.
async fn answer(
    module: Arc<RpcModule<()>>,
    line: String,
    out: mpsc::Sender<String>,
    permit: OwnedSemaphorePermit,
    hooks: Arc<dyn Hooks>,
) {
    let (response, notifications) = handle_line(&module, &line, &*hooks).await;
    if let Some(response) = response
        && out.send(response).await.is_err()
    {
        return; // the writer has failed: the client is gone
    }
    drop(permit);
    // Dropping this set (the call task aborted) aborts the forwarders with it.
    let mut forwarders = JoinSet::new();
    for rx in notifications {
        if !(rx.is_closed() && rx.is_empty()) {
            forwarders.spawn(forward(rx, out.clone()));
        }
    }
    forwarders.join_all().await;
}

async fn write_lines(mut writer: impl AsyncWrite + Unpin, mut lines: mpsc::Receiver<String>) {
    while let Some(mut line) = lines.recv().await {
        line.push('\n');
        if let Err(error) = writer.write_all(line.as_bytes()).await {
            tracing::debug!(%error, "IPC write failed; closing the connection");
            return;
        }
    }
}

async fn forward(mut notifications: Notifications, out: mpsc::Sender<String>) {
    while let Some(notification) = notifications.recv().await {
        if out.send(notification.get().to_owned()).await.is_err() {
            return;
        }
    }
}

/// Answers one line: a single message or a batch. Returns the response text (`None` when
/// nothing is owed, e.g. for notifications) and each call's notification receiver.
async fn handle_line(
    module: &RpcModule<()>,
    line: &str,
    hooks: &dyn Hooks,
) -> (Option<String>, Vec<Notifications>) {
    if !line.trim_start().starts_with('[') {
        let (response, notifications) = call(module, line, hooks).await;
        return (response, notifications.into_iter().collect());
    }
    let Ok(batch) = serde_json::from_str::<Vec<&RawValue>>(line) else {
        return (
            Some(error_response(Id::Null, ErrorCode::ParseError)),
            Vec::new(),
        );
    };
    if batch.is_empty() {
        return (
            Some(error_response(Id::Null, ErrorCode::InvalidRequest)),
            Vec::new(),
        );
    }
    let mut responses = Vec::new();
    let mut subscriptions = Vec::new();
    for item in batch {
        let (response, notifications) = call(module, item.get(), hooks).await;
        responses.extend(response);
        subscriptions.extend(notifications);
    }
    let response = (!responses.is_empty()).then(|| format!("[{}]", responses.join(",")));
    (response, subscriptions)
}

/// One message through the module, in the span [`Hooks::span`] gives. Nothing of the params or
/// the result reaches the hooks.
async fn call(
    module: &RpcModule<()>,
    message: &str,
    hooks: &dyn Hooks,
) -> (Option<String>, Option<Notifications>) {
    let started = Instant::now();
    let method = method_name(module, message);
    let span = hooks.span(method, &members(message, hooks.members()));
    let answer = dispatch(module, message).instrument(span).await;
    hooks.finished(method, &outcome(answer.0.as_deref()), started.elapsed());
    answer
}

/// The method `message` asks for, if `module` has it, else `unknown`.
fn method_name(module: &RpcModule<()>, message: &str) -> &'static str {
    #[derive(Deserialize)]
    struct Head<'a> {
        #[serde(borrow)]
        method: Cow<'a, str>,
    }
    serde_json::from_str::<Head>(message)
        .ok()
        .and_then(|head| module.method_names().find(|name| *name == head.method))
        .unwrap_or("unknown")
}

/// The top-level members `names` of `message`, in order; `None` where one is missing or not a
/// string.
fn members(message: &str, names: &[&str]) -> Vec<Option<String>> {
    if names.is_empty() {
        return Vec::new();
    }
    let object = serde_json::from_str::<HashMap<Cow<str>, &RawValue>>(message).ok();
    names
        .iter()
        .map(|name| serde_json::from_str::<String>(object.as_ref()?.get(*name)?.get()).ok())
        .collect()
}

/// [`Outcome::Ok`], the response's error code, or [`Outcome::None`] for a message owed no response.
fn outcome(response: Option<&str>) -> Outcome {
    #[derive(Deserialize)]
    struct Reply {
        error: Option<Error>,
    }
    #[derive(Deserialize)]
    struct Error {
        code: i64,
    }
    match response.map(serde_json::from_str::<Reply>) {
        None => Outcome::None,
        Some(Ok(Reply { error: Some(error) })) => Outcome::Error(error.code),
        Some(_) => Outcome::Ok,
    }
}

/// `raw_json_request` only accepts well-formed requests, so notifications (no `id`) are dropped
/// here and everything else gets the error jsonrpsee's own server would send. It ignores members
/// it doesn't know, so the message goes to it unchanged.
async fn dispatch(
    module: &RpcModule<()>,
    message: &str,
) -> (Option<String>, Option<Notifications>) {
    match module.raw_json_request(message, SUBSCRIPTION_BUFFER).await {
        Ok((response, notifications)) => (Some(response.get().to_owned()), Some(notifications)),
        Err(_) if is_notification(message) => {
            tracing::debug!("ignoring a JSON-RPC notification from a client");
            (None, None)
        }
        Err(_) => (Some(rejection(message)), None),
    }
}

/// A well-formed notification: no `id` member at all. A request whose `id` is merely invalid
/// (`{}`, `1.5`) is not one; it is owed an error.
fn is_notification(message: &str) -> bool {
    serde_json::from_str::<Notification<Option<&RawValue>>>(message).is_ok()
        && serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(message)
            .is_ok_and(|object| !object.contains_key("id"))
}

/// Invalid request (keeping the `id` if one can be read) for valid JSON; parse error otherwise.
fn rejection(message: &str) -> String {
    let (id, code) = match serde_json::from_str::<InvalidRequest>(message) {
        Ok(request) => (request.id, ErrorCode::InvalidRequest),
        Err(_) if serde_json::from_str::<serde::de::IgnoredAny>(message).is_ok() => {
            (Id::Null, ErrorCode::InvalidRequest)
        }
        Err(_) => (Id::Null, ErrorCode::ParseError),
    };
    error_response(id, code)
}

fn error_response(id: Id<'_>, code: ErrorCode) -> String {
    let response = Response::<()>::new(ResponsePayload::error(ErrorObject::from(code)), id);
    serde_json::to_string(&response).expect("a JSON-RPC error response serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bind_async;
    use crate::rpc::MAX_MESSAGE_BYTES;
    use crate::testing::{LineClient, serve_for_test, unique_endpoint};
    use jsonrpsee::types::ErrorObjectOwned;
    use serde_json::{Value, json};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    const ECHO: &str = r#"{"jsonrpc":"2.0","id":1,"method":"echo","params":["hi"]}"#;
    const ECHOED: &str = r#"{"jsonrpc":"2.0","id":1,"result":"hi"}"#;

    /// `echo` returns its param (-32602 without one), `slow` sleeps for an hour, `fail`
    /// fails with -32000, and `subscribe` (notifications `note`, ended by `unsubscribe`) sends 1,
    /// 2, 3… every 20 ms; the flag is set once its sink reports closed.
    fn stub_module() -> (RpcModule<()>, Arc<AtomicBool>) {
        let closed = Arc::new(AtomicBool::new(false));
        let mut module = RpcModule::new(());
        module
            .register_method("echo", |params, _, _| params.one::<String>())
            .unwrap();
        module
            .register_async_method("slow", |_, _, _| async {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                "slept"
            })
            .unwrap();
        module
            .register_method("fail", |_, _, _| {
                Err::<(), _>(ErrorObjectOwned::owned(-32000, "failed", None::<()>))
            })
            .unwrap();
        let flag = closed.clone();
        module
            .register_subscription(
                "subscribe",
                "note",
                "unsubscribe",
                move |_, pending, _, _| {
                    let flag = flag.clone();
                    async move {
                        let sink = pending.accept().await?;
                        let mut n = 0u64;
                        loop {
                            tokio::select! {
                                _ = sink.closed() => break,
                                _ = tokio::time::sleep(Duration::from_millis(20)) => {
                                    n += 1;
                                    let msg = jsonrpsee::core::to_json_raw_value(&n)?;
                                    if sink.send(msg).await.is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        flag.store(true, Ordering::SeqCst);
                        Ok(())
                    }
                },
            )
            .unwrap();
        (module, closed)
    }

    async fn wait_until(mut done: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("not done within 2 s");
    }

    async fn wait_for(flag: &AtomicBool) {
        wait_until(|| flag.load(Ordering::SeqCst)).await;
    }

    async fn assert_echo(client: &mut LineClient) {
        assert_eq!(
            client.request(ECHO).await,
            json!({"jsonrpc":"2.0","id":1,"result":"hi"})
        );
    }

    #[tokio::test]
    async fn request_response_over_pipe() {
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        assert_eq!(client.request_raw(ECHO).await, ECHOED);
    }

    #[tokio::test]
    async fn subscription_notifications_arrive_and_unsubscribe_ends_them() {
        let (module, closed) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;

        let sub = client
            .request(r#"{"jsonrpc":"2.0","id":7,"method":"subscribe"}"#)
            .await;
        assert_eq!(sub["id"], 7);
        let sub_id = sub["result"].clone();
        assert!(sub_id.is_number() || sub_id.is_string(), "{sub}");
        for expected in 1..=2u64 {
            let note = client.recv_json().await;
            assert_eq!(note["method"], "note");
            assert_eq!(note["params"]["subscription"], sub_id);
            assert_eq!(note["params"]["result"], expected);
        }

        let unsub =
            json!({"jsonrpc":"2.0","id":8,"method":"unsubscribe","params":[sub_id]}).to_string();
        client.send(&unsub).await;
        // Notifications already queued may arrive before the unsubscribe response.
        let resp = loop {
            let line = client.recv_json().await;
            if line.get("id").is_some() {
                break line;
            }
        };
        assert_eq!(resp, json!({"jsonrpc":"2.0","id":8,"result":true}));
        wait_for(&closed).await;
    }

    #[tokio::test]
    async fn dropped_client_ends_its_subscription() {
        let (module, closed) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        client
            .request(r#"{"jsonrpc":"2.0","id":1,"method":"subscribe"}"#)
            .await;
        assert_eq!(client.recv_json().await["method"], "note");
        drop(client);
        wait_for(&closed).await;

        let mut other = LineClient::connect(&endpoint.endpoint).await;
        assert_echo(&mut other).await;
    }

    #[tokio::test]
    async fn garbage_line_gets_parse_error_and_connection_survives() {
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;

        let resp = client.request("not json").await;
        assert_eq!(resp["error"]["code"], -32700, "{resp}");
        assert_eq!(resp["id"], Value::Null);
        assert_echo(&mut client).await;

        let resp = client.request("[1,2]").await;
        let text = resp.to_string();
        assert!(text.contains("\"error\""), "{text}");
        assert_echo(&mut client).await;

        let mut half = LineClient::connect(&endpoint.endpoint).await;
        half.send_partial(r#"{"jsonrpc":"2.0","id":1,"me"#).await;
        drop(half);

        let mut third = LineClient::connect(&endpoint.endpoint).await;
        assert_echo(&mut third).await;
    }

    #[tokio::test]
    async fn batches_and_notifications() {
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;

        let resp = client.request(&format!(r#"[{ECHO},{{"id":2}},3]"#)).await;
        let invalid = |id: Value| json!({"jsonrpc":"2.0","id":id,"error":{"code":-32600,"message":"Invalid request"}});
        assert_eq!(
            resp,
            json!([{"jsonrpc":"2.0","id":1,"result":"hi"}, invalid(json!(2)), invalid(Value::Null)])
        );
        assert_eq!(client.request("[]").await["error"]["code"], -32600);
        assert_eq!(client.request("[1,").await["error"]["code"], -32700);

        // Notifications (no id) get no reply; the next line answers the echo.
        let note = r#"{"jsonrpc":"2.0","method":"echo","params":["hi"]}"#;
        client.send(note).await;
        client.send(&format!("[{note}]")).await;
        assert_echo(&mut client).await;
    }

    /// An `id` that is present but not a valid id is a bad request, not a notification: the
    /// client gets an error instead of waiting forever.
    #[tokio::test]
    async fn invalid_ids_get_an_error_not_silence() {
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        for bad in [
            r#"{"jsonrpc":"2.0","id":{},"method":"echo","params":["hi"]}"#,
            r#"{"jsonrpc":"2.0","id":1.5,"method":"echo","params":["hi"]}"#,
            r#"{"jsonrpc":"2.0","id":[1],"method":"echo","params":["hi"]}"#,
        ] {
            let resp = client.request(bad).await;
            assert_eq!(resp["error"]["code"], -32600, "{bad} -> {resp}");
            assert_eq!(resp["id"], Value::Null, "{bad} -> {resp}");
        }
        assert_echo(&mut client).await;
    }

    /// Subscriptions that end themselves with an error on shutdown get that notification to
    /// the client before the connection closes.
    #[tokio::test]
    async fn shutdown_error_notification_reaches_the_client() {
        let shutdown = CancellationToken::new();
        let token = shutdown.clone();
        let mut module = RpcModule::new(());
        module
            .register_subscription("watch", "watched", "unwatch", move |_, pending, _, _| {
                let token = token.clone();
                async move {
                    let _sink = pending.accept().await?;
                    token.cancelled().await;
                    let error =
                        ErrorObjectOwned::owned(-32001, "the server is shutting down", None::<()>);
                    Err(jsonrpsee::core::SubscriptionError::from_json(
                        serde_json::value::to_raw_value(&error)?,
                    ))
                }
            })
            .unwrap();
        let endpoint = unique_endpoint();
        let listener = bind_async(&endpoint.endpoint, None).unwrap();
        let server = tokio::spawn(serve(listener, module, shutdown.clone(), Arc::new(NoHooks)));
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        let sub = client
            .request(r#"{"jsonrpc":"2.0","id":1,"method":"watch"}"#)
            .await;
        assert!(sub["result"].is_u64(), "{sub}");

        shutdown.cancel();
        let note = client.recv_json().await;
        assert_eq!(note["method"], "watched", "{note}");
        assert_eq!(note["params"]["error"]["code"], -32001, "{note}");
        assert!(
            client.recv_eof().await,
            "connection should close after the notification"
        );
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("serve did not return within 2 s")
            .unwrap();
    }

    #[tokio::test]
    async fn oversized_line_closes_only_that_connection() {
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut big = LineClient::connect(&endpoint.endpoint).await;
        let mut line = "x".repeat(MAX_MESSAGE_BYTES + 1);
        line.push('\n');
        // The server may close mid-write; a write error is fine.
        big.try_send_partial(&line).await;
        assert!(big.recv_eof().await, "connection should be closed");

        let mut other = LineClient::connect(&endpoint.endpoint).await;
        assert_echo(&mut other).await;
    }

    /// One connection runs at most `CALLS_PER_CONNECTION` calls at once; the rest wait their turn.
    #[tokio::test]
    async fn a_connection_runs_a_bounded_number_of_calls_at_once() {
        let (mut module, _) = stub_module();
        let started = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new(Semaphore::new(0));
        let (count, wait) = (started.clone(), gate.clone());
        module
            .register_async_method("hold", move |_, _, _| {
                let (count, wait) = (count.clone(), wait.clone());
                async move {
                    count.fetch_add(1, Ordering::SeqCst);
                    let _ = wait.acquire().await;
                    "held"
                }
            })
            .unwrap();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        let total = CALLS_PER_CONNECTION + 4;
        for id in 0..total {
            let call = json!({"jsonrpc": "2.0", "id": id, "method": "hold"}).to_string();
            client.send(&call).await;
        }
        wait_until(|| started.load(Ordering::SeqCst) >= CALLS_PER_CONNECTION).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(started.load(Ordering::SeqCst), CALLS_PER_CONNECTION);

        gate.add_permits(total);
        for _ in 0..total {
            assert_eq!(client.recv_json().await["result"], "held");
        }
        assert_eq!(started.load(Ordering::SeqCst), total);
    }

    /// A call that takes long doesn't hold up the calls behind it on the same connection.
    #[tokio::test]
    async fn a_slow_call_does_not_hold_up_the_next() {
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        client
            .send(r#"{"jsonrpc":"2.0","id":9,"method":"slow"}"#)
            .await;
        assert_echo(&mut client).await;
    }

    #[tokio::test]
    async fn serve_returns_after_shutdown() {
        let (module, _) = stub_module();
        let endpoint = unique_endpoint();
        let listener = bind_async(&endpoint.endpoint, None).unwrap();
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(serve(listener, module, shutdown.clone(), Arc::new(NoHooks)));

        let mut client = LineClient::connect(&endpoint.endpoint).await;
        assert_echo(&mut client).await;
        client
            .request(r#"{"jsonrpc":"2.0","id":2,"method":"subscribe"}"#)
            .await;

        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("serve did not return within 2 s")
            .unwrap();
        drop(client);
    }

    /// Each connection has its own [`Peer`]: one id for all its calls, and `closed` fires when it
    /// closes.
    #[tokio::test]
    async fn each_connection_has_its_own_peer() {
        let (closed_tx, mut closed_rx) = mpsc::unbounded_channel();
        let mut module = RpcModule::new(());
        module
            .register_method("peer", move |_, _, ext| {
                let peer = ext.get::<Peer>().expect("serve puts a Peer in").clone();
                let closed_tx = closed_tx.clone();
                tokio::spawn(async move {
                    peer.closed.cancelled().await;
                    let _ = closed_tx.send(peer.id.0);
                });
                peer.id.0
            })
            .unwrap();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut a = LineClient::connect(&endpoint.endpoint).await;
        let mut b = LineClient::connect(&endpoint.endpoint).await;
        let peer = r#"{"jsonrpc":"2.0","id":1,"method":"peer"}"#;
        let a1 = a.request(peer).await["result"].clone();
        let a2 = a.request(peer).await["result"].clone();
        let b1 = b.request(peer).await["result"].clone();
        assert!(a1.is_u64(), "{a1}");
        assert_eq!(a1, a2);
        assert_ne!(a1, b1);

        drop(a);
        for _ in 0..2 {
            let closed = tokio::time::timeout(Duration::from_secs(2), closed_rx.recv())
                .await
                .expect("closed not cancelled within 2 s");
            assert_eq!(closed.map(|id| json!(id)), Some(a1.clone()));
        }
        assert!(closed_rx.try_recv().is_err(), "b is still open");
        b.request(peer).await;
    }

    /// What a [`Recorder`] was given: everything the hooks receive except the durations.
    #[derive(Debug, Clone, PartialEq)]
    enum Seen {
        Span {
            method: &'static str,
            members: Vec<Option<String>>,
        },
        Finished {
            method: &'static str,
            outcome: Outcome,
        },
        Connections(u64),
    }

    #[derive(Default)]
    struct Recorder(Mutex<Vec<Seen>>);

    impl Recorder {
        fn seen(&self) -> Vec<Seen> {
            self.0.lock().unwrap().clone()
        }
    }

    impl Hooks for Recorder {
        fn members(&self) -> &'static [&'static str] {
            &["traceparent", "client"]
        }

        fn span(&self, method: &'static str, members: &[Option<String>]) -> tracing::Span {
            self.0.lock().unwrap().push(Seen::Span {
                method,
                members: members.to_vec(),
            });
            tracing::Span::none()
        }

        fn finished(&self, method: &'static str, outcome: &Outcome, took: Duration) {
            assert!(took < Duration::from_secs(2), "{took:?}");
            self.0.lock().unwrap().push(Seen::Finished {
                method,
                outcome: *outcome,
            });
        }

        fn connections(&self, open: u64) {
            self.0.lock().unwrap().push(Seen::Connections(open));
        }
    }

    /// Answers `line` with a [`Recorder`] as the hooks.
    async fn hooked(line: &str) -> (Option<String>, Vec<Seen>) {
        let recorder = Recorder::default();
        let (module, _) = stub_module();
        let (response, _) = handle_line(&module, line, &recorder).await;
        (response, recorder.seen())
    }

    const PARENT: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";

    /// A request for `echo "hi"` with `members` added.
    fn echo(members: &str) -> String {
        format!(r#"{{"jsonrpc":"2.0","id":1,"method":"echo","params":["hi"]{members}}}"#)
    }

    fn span(method: &'static str, members: [Option<&str>; 2]) -> Seen {
        Seen::Span {
            method,
            members: members.map(|m| m.map(str::to_owned)).to_vec(),
        }
    }

    fn finished(method: &'static str, outcome: Outcome) -> Seen {
        Seen::Finished { method, outcome }
    }

    #[tokio::test]
    async fn hooks_get_the_named_members() {
        let line = echo(&format!(r#","traceparent":"{PARENT}","client":"cli""#));
        let (response, seen) = hooked(&line).await;
        assert_eq!(response.as_deref(), Some(ECHOED));
        assert_eq!(
            seen,
            [
                span("echo", [Some(PARENT), Some("cli")]),
                finished("echo", Outcome::Ok)
            ]
        );
    }

    #[tokio::test]
    async fn a_non_string_member_is_none() {
        for members in [
            r#","traceparent":42,"client":5"#,
            r#","traceparent":null,"client":{"a":"b"}"#,
            "",
        ] {
            let (response, seen) = hooked(&echo(members)).await;
            assert_eq!(response.as_deref(), Some(ECHOED));
            assert_eq!(
                seen,
                [span("echo", [None, None]), finished("echo", Outcome::Ok)],
                "{members}"
            );
        }
    }

    /// Neither the params nor a method name the module doesn't have reach the hooks.
    #[tokio::test]
    async fn params_never_reach_hooks() {
        for (line, method, outcome) in [
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"echo","params":["hunter2"]}"#,
                "echo",
                Outcome::Ok,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"echo","params":{"p":"hunter2"}}"#,
                "echo",
                Outcome::Error(-32602),
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"fail","params":["hunter2"]}"#,
                "fail",
                Outcome::Error(-32000),
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"hunter2"}"#,
                "unknown",
                Outcome::Error(-32601),
            ),
            (
                r#"{"jsonrpc":"2.0","method":"echo","params":["hunter2"]}"#,
                "echo",
                Outcome::None,
            ),
        ] {
            let (_, seen) = hooked(line).await;
            assert_eq!(
                seen,
                [span(method, [None, None]), finished(method, outcome)],
                "{line}"
            );
            assert!(!format!("{seen:?}").contains("hunter2"), "{seen:?}");
        }
    }

    #[tokio::test]
    async fn a_batch_calls_hooks_per_item() {
        let first = echo(r#","client":"cli""#);
        let second = r#"{"jsonrpc":"2.0","id":2,"method":"nope","client":"gui"}"#;
        let (_, seen) = hooked(&format!("[{first},{second}]")).await;
        assert_eq!(
            seen,
            [
                span("echo", [None, Some("cli")]),
                finished("echo", Outcome::Ok),
                span("unknown", [None, Some("gui")]),
                finished("unknown", Outcome::Error(-32601)),
            ]
        );
    }

    #[tokio::test]
    async fn connections_hook_counts_up_and_down() {
        let (module, _) = stub_module();
        let endpoint = unique_endpoint();
        let listener = bind_async(&endpoint.endpoint, None).unwrap();
        let recorder = Arc::new(Recorder::default());
        let shutdown = CancellationToken::new();
        tokio::spawn(serve(listener, module, shutdown.clone(), recorder.clone()));
        let counts = || {
            recorder
                .seen()
                .into_iter()
                .filter_map(|seen| match seen {
                    Seen::Connections(open) => Some(open),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        let mut a = LineClient::connect(&endpoint.endpoint).await;
        assert_echo(&mut a).await;
        assert_eq!(counts(), [1]);
        let mut b = LineClient::connect(&endpoint.endpoint).await;
        assert_echo(&mut b).await;
        assert_eq!(counts(), [1, 2]);
        drop(a);
        wait_until(|| counts() == [1, 2, 1]).await;
        drop(b);
        wait_until(|| counts() == [1, 2, 1, 0]).await;
        shutdown.cancel();
    }
}
