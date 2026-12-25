//! Serving a jsonrpsee [`RpcModule`] over line-framed local-socket connections.

use super::MAX_MESSAGE_BYTES;
use super::framing::RequestLines;
use crate::AsyncListener;
use futures_lite::{FutureExt as _, StreamExt as _};
use interprocess::local_socket::tokio::Stream;
use jsonrpsee::types::{
    ErrorCode, ErrorObject, Id, InvalidRequest, Notification, Response, ResponsePayload,
};
use jsonrpsee::{ConnectionId, RpcModule};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_util::codec::FramedRead;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::{Instrument as _, info_span};

/// Per-connection queue depth for outgoing lines, and per-call buffer for subscription
/// notifications.
pub const SUBSCRIPTION_BUFFER: usize = 256;

/// The default of [`Hooks::calls_per_connection`].
const CALLS_PER_CONNECTION: usize = 16;

/// Pause after a failed accept, so a persistent error doesn't spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// How long calls may go on once their client has left or the server stops, and how long the answers may then take
/// to be written.
const GRACE: Duration = Duration::from_millis(250);

/// How long a client may take to read the answers that are left once its connection is over.
const WRITE_LIMIT: Duration = Duration::from_secs(30);

/// How many bytes of lines are read before they can run. Reading on is what tells that a client has left while its
/// calls take every slot. One whose waiting lines fill this may be noticed only when a call ends.
const READ_AHEAD: usize = MAX_MESSAGE_BYTES;

/// Notifications of one call; ends at once for anything but a subscription.
type Notifications = mpsc::Receiver<Box<RawValue>>;

/// Who sent a call. [`serve`] puts one in each connection's module extensions; a method
/// declared `with_extensions` reads it with `ext.get::<Peer>()`.
#[derive(Debug, Clone)]
pub struct Peer {
    /// Unique among this server's connections.
    pub id: ConnectionId,
    /// Cancelled once the connection is over, after its running calls have been aborted: a
    /// call that needs it must await it from a spawned task, not inline. The last answers may still be on their way.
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

/// Telemetry and limits for [`serve`]. A message's params and results never reach it: only the method
/// name, the string members named by [`Hooks::members`], the span, the [`Outcome`] and the
/// duration.
pub trait Hooks: Send + Sync + 'static {
    /// How many lines (a call, or a whole batch) one connection may have running at once; further
    /// lines wait. With 1, each is answered before the next is run, so calls run in the
    /// order they were sent. 0 counts as 1.
    ///
    /// A batch takes one slot, however many calls it holds. With 1, a slow call also holds up a
    /// `daemon.shutdown` sent after it on the same connection.
    ///
    /// The server reads up to 1 MiB of the lines that wait. A client that leaves is noticed at once unless they fill
    /// that; then perhaps only when a call ends.
    ///
    /// A [`Link`](crate::link::Link) has up to ten calls under way: eight reads, a change, and the ping that tells a
    /// slow daemon from one that hangs. With fewer than ten here, a call of over 10 s can hold up the ping, and the
    /// daemon looks hung.
    fn calls_per_connection(&self) -> usize {
        CALLS_PER_CONNECTION
    }

    /// Top-level members of a message (beside `jsonrpc`, `id`, `method`, `params`) to pass to
    /// [`Hooks::span`], such as a trace parent.
    fn members(&self) -> &'static [&'static str] {
        &[]
    }

    /// The span one message is answered in. `method` is `"unknown"` for a method the module
    /// doesn't have; `members` is in the order of [`Hooks::members`], `None` where a member is
    /// missing or not a string. Return `Span::none()` for no span.
    fn span(&self, method: &'static str, members: &[Option<String>]) -> tracing::Span {
        let _ = members;
        info_span!("ipc.request", rpc.method = method)
    }

    /// One message has been answered, in `took`. `span` is the one [`Hooks::span`] returned for
    /// it (record the outcome on it), and `members` are the ones it was given (a metric label,
    /// say). The span is no longer entered here.
    fn finished(
        &self,
        span: &tracing::Span,
        method: &'static str,
        members: &[Option<String>],
        outcome: &Outcome,
        took: Duration,
    ) {
        let _ = (span, method, members, outcome, took);
    }

    /// The number of open connections changed to `open`. Calls come one at a time, in the order
    /// of the changes, so the last number is the true one. A lock is held meanwhile: don't block
    /// or panic here (a panic while a connection opens ends `serve`), and don't call back into the
    /// server.
    fn connections(&self, open: u64) {
        let _ = open;
    }
}

/// [`Hooks`] that do nothing beyond the default span.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHooks;

impl Hooks for NoHooks {}

/// Accepts connections and answers each line through `module` until `shutdown` fires, then
/// returns once every connection task has ended: each gets [`GRACE`] to pass on its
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
    let open = Arc::new(Mutex::new(0));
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
                    counted,
                );
                connections.spawn(client);
            }
            Err(error) => {
                tracing::warn!(%error, "accepting an IPC connection failed");
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    () = sleep(ACCEPT_RETRY) => {}
                }
            }
        }
    }
    drop(listener);
    connections.close();
    connections.wait().await;
}

/// Counts one connection while it lives, for [`Hooks::connections`]. The count changes and the
/// hook is told under one lock, so the last number reported is the true one.
struct Counted {
    open: Arc<Mutex<u64>>,
    hooks: Arc<dyn Hooks>,
}

impl Counted {
    fn new(open: Arc<Mutex<u64>>, hooks: Arc<dyn Hooks>) -> Self {
        Self::change(&open, &*hooks, |n| n + 1);
        Counted { open, hooks }
    }

    fn change(open: &Mutex<u64>, hooks: &dyn Hooks, f: impl FnOnce(u64) -> u64) {
        // A hook that panicked leaves a count that is still right.
        let mut open = open.lock().unwrap_or_else(PoisonError::into_inner);
        *open = f(*open);
        hooks.connections(*open);
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        Self::change(&self.open, &*self.hooks, |n| n - 1);
    }
}

/// One client: answers up to [`Hooks::calls_per_connection`] lines side by side, so a slow call doesn't
/// hold up the ones behind it (each response carries its id); each line's task then forwards its
/// subscription notifications into the same writer.
///
/// It is over when the client has gone, a write has failed, or the server stops, whatever the calls are doing. Until
/// then a client may take as long as it likes to read: one that is stopped in a debugger goes on afterwards.
async fn connection(
    stream: Stream,
    module: Arc<RpcModule<()>>,
    shutdown: CancellationToken,
    id: ConnectionId,
    hooks: Arc<dyn Hooks>,
    counted: Counted,
) {
    let peer = Peer {
        id,
        closed: CancellationToken::new(),
    };
    let closed = peer.closed.clone().drop_guard();
    // A clone shares the methods; only the extensions are this connection's own.
    let mut module = RpcModule::clone(&module);
    module.extensions_mut().insert(peer);
    let module = Arc::new(module);
    let (reader, writer) = tokio::io::split(stream);
    let mut lines = FramedRead::new(reader, RequestLines::new());
    let (out, out_rx) = mpsc::channel(SUBSCRIPTION_BUFFER);
    let mut writer = tokio::spawn(write_lines(writer, out_rx));
    // One task per line: it answers the line, then forwards its subscriptions' notifications.
    let mut calls = JoinSet::new();
    // A permit per call being answered (not while it forwards notifications).
    let running = Arc::new(Semaphore::new(
        hooks
            .calls_per_connection()
            .clamp(1, Semaphore::MAX_PERMITS),
    ));
    // The lines that wait for a permit, and what they take of [`READ_AHEAD`].
    let mut waiting = VecDeque::new();
    let mut ahead = 0;
    // So that empty lines count too.
    let size = |line: &Option<String>| line.as_ref().map_or(0, String::len) + size_of::<String>();
    // Set when nothing more is read: until then, what the client asked for may still be answered.
    let mut until = None;

    while until.is_none() || !(waiting.is_empty() && calls.is_empty()) {
        tokio::select! {
            // A line that can run does so before the next is read.
            biased;
            () = out.closed() => break,
            // Subscriptions end with a "shutting down" error notification on the same token, and calls
            // still running may finish (a shutdown method answers). What waits is not begun.
            () = shutdown.cancelled(), if until.is_none() => {
                (waiting, ahead) = (VecDeque::new(), 0);
                until = Some(Instant::now() + GRACE);
            }
            () = async { sleep_until(until.expect("checked")).await }, if until.is_some() => break,
            permit = running.clone().acquire_owned(), if !waiting.is_empty() => {
                let line = waiting.pop_front().expect("checked");
                ahead -= size(&line);
                calls.spawn(answer(
                    module.clone(),
                    line,
                    out.clone(),
                    permit.expect("never closed"),
                    hooks.clone(),
                ));
            }
            Some(_) = calls.join_next() => {}
            next = lines.next(), if until.is_none() && ahead < READ_AHEAD => match next {
                // It has left, or it only sends no more and still reads the answers.
                None => until = Some(Instant::now() + GRACE),
                Some(Ok(line)) => {
                    ahead += size(&line);
                    waiting.push_back(line);
                }
                Some(Err(error)) => {
                    tracing::debug!(%error, "closing IPC connection after an unreadable line");
                    break;
                }
            },
        }
    }

    // Aborting the calls drops their notification receivers, so server-side subscriptions see
    // closed sinks. Then the connection counts as closed, and the writer drains what's queued and ends once every
    // sender is gone. A client that isn't reading would hold it forever, so it has a limit. A shutdown leaves it
    // only the grace, also one that comes now.
    calls.shutdown().await;
    drop((closed, counted, out));
    let enough = async {
        let _ = timeout(WRITE_LIMIT, shutdown.cancelled()).await;
        sleep(GRACE).await;
    };
    tokio::select! {
        _ = &mut writer => {}
        () = enough => writer.abort(),
    }
}

/// Answers one line (`None`: it was too long, and skipped), then forwards its subscriptions' notifications until they end.
async fn answer(
    module: Arc<RpcModule<()>>,
    line: Option<String>,
    out: mpsc::Sender<String>,
    permit: OwnedSemaphorePermit,
    hooks: Arc<dyn Hooks>,
) {
    let (response, notifications) = match line {
        Some(line) => handle_line(&module, &line, &*hooks).await,
        // Its id is unknown.
        None => {
            tracing::debug!("refusing an IPC message that is too long");
            let refusal = error_response(Id::Null, ErrorCode::OversizedRequest);
            (Some(refusal), Vec::new())
        }
    };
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

/// Ends when a write fails, or when every sender is gone.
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

/// One message through the module, in the span [`Hooks::span`] gives, which [`Hooks::finished`]
/// gets back. Nothing of the params or the result reaches the hooks. A method that panics is answered with an
/// internal error, without its message: that is for the panic hook alone. Not so a subscription whose own task panics
/// or returns before it accepts or rejects: jsonrpsee-core 0.26.2 then waits for ever.
async fn call(
    module: &RpcModule<()>,
    message: &str,
    hooks: &dyn Hooks,
) -> (Option<String>, Option<Notifications>) {
    let started = Instant::now();
    let method = method_name(module, message);
    let members = members(message, hooks.members());
    let span = hooks.span(method, &members);
    let answer = AssertUnwindSafe(dispatch(module, message))
        .catch_unwind()
        .instrument(span.clone())
        .await
        .unwrap_or_else(|_| {
            let error = error_response(id_of(message), ErrorCode::InternalError);
            (Some(error), None)
        });
    let outcome = outcome(answer.0.as_deref());
    hooks.finished(&span, method, &members, &outcome, started.elapsed());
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

/// The `id` of a request, or null if it has none that can be read.
fn id_of(message: &str) -> Id<'_> {
    serde_json::from_str::<InvalidRequest>(message).map_or(Id::Null, |request| request.id)
}

fn error_response(id: Id<'_>, code: ErrorCode) -> String {
    let response = Response::<()>::new(ResponsePayload::error(ErrorObject::from(code)), id);
    serde_json::to_string(&response).expect("a JSON-RPC error response serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{LineClient, serve_for_test, serve_with};
    use jsonrpsee::types::ErrorObjectOwned;
    use serde_json::{Value, json};
    use std::fmt::Debug;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use tokio::task::JoinHandle;

    const ECHO: &str = r#"{"jsonrpc":"2.0","id":1,"method":"echo","params":["hi"]}"#;
    const ECHOED: &str = r#"{"jsonrpc":"2.0","id":1,"result":"hi"}"#;

    /// `echo` returns its param (-32602 without one), `slow` sleeps for an hour, `fail`
    /// fails with -32000, `panic` and `panic_later` panic, and `subscribe` (notifications `note`,
    /// ended by `unsubscribe`) sends 1,
    /// 2, 3… every 20 ms; the flag is set once its sink reports closed.
    fn stub_module() -> (RpcModule<()>, Arc<AtomicBool>) {
        let closed = Arc::new(AtomicBool::new(false));
        let mut module = RpcModule::new(());
        module
            .register_method("echo", |params, (), _| params.one::<String>())
            .unwrap();
        module
            .register_async_method("slow", |_, _, _| async {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                "slept"
            })
            .unwrap();
        module
            .register_method("fail", |_, (), _| {
                Err::<(), _>(ErrorObjectOwned::owned(-32000, "failed", None::<()>))
            })
            .unwrap();
        module
            .register_method("panic", |_, (), _| -> u32 { panic!("hunter2") })
            .unwrap();
        module
            .register_async_method("panic_later", |_, _, _| async {
                tokio::task::yield_now().await;
                if true {
                    panic!("hunter2");
                }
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
                                () = sink.closed() => break,
                                () = tokio::time::sleep(Duration::from_millis(20)) => {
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

    async fn returns(server: JoinHandle<()>) {
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("serve did not return within 2 s")
            .unwrap();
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
        let (endpoint, server) = serve_with(module, shutdown.clone(), Arc::new(NoHooks));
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
        returns(server).await;
    }

    #[tokio::test]
    async fn an_oversized_line_is_answered_and_the_connection_stays() {
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        // Several times the limit, and the next call in the same write: neither gets lost or answered twice.
        let line = "x".repeat(3 * MAX_MESSAGE_BYTES);
        client.send(&format!("{line}\n{ECHO}")).await;
        let mut answers = [client.recv_json().await, client.recv_json().await];
        // Lines are answered side by side, so in any order.
        answers.sort_by_key(|answer| answer["id"].as_u64());
        assert_eq!(answers[0]["id"], Value::Null);
        assert_eq!(answers[0]["error"]["code"], -32007, "{}", answers[0]);
        assert_eq!(answers[1]["result"], "hi", "{}", answers[1]);
        assert_echo(&mut client).await;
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

    /// [`Hooks`] that keep the last number of open connections.
    #[derive(Default)]
    struct Open(AtomicU64);

    impl Hooks for Open {
        fn connections(&self, open: u64) {
            self.0.store(open, Ordering::SeqCst);
        }
    }

    impl Open {
        async fn none(&self) {
            wait_until(|| self.0.load(Ordering::SeqCst) == 0).await;
        }
    }

    /// The stub with `big`, whose answer is more than every buffer on the way holds, and `peer`, which has the token
    /// sent on when the caller's connection is over.
    fn stub_with_peer() -> (RpcModule<()>, mpsc::UnboundedReceiver<()>) {
        let (mut module, _) = stub_module();
        let (told, closed) = mpsc::unbounded_channel();
        module
            .register_method("big", |_, (), _| "x".repeat(4 << 20))
            .unwrap();
        module
            .register_method("peer", move |_, (), ext| {
                let (peer, told) = (ext.get::<Peer>().unwrap().clone(), told.clone());
                tokio::spawn(async move {
                    peer.closed.cancelled().await;
                    let _ = told.send(());
                });
            })
            .unwrap();
        (module, closed)
    }

    /// Whatever its calls are doing, and however many wait for them.
    #[tokio::test]
    async fn a_client_that_leaves_is_noticed() {
        const SLOW: &str = r#"{"jsonrpc":"2.0","id":9,"method":"slow"}"#;
        const FULL: usize = CALLS_PER_CONNECTION;
        // More than is read ahead, so only the writer can notice. It has an answer that nobody reads. On Windows the
        // write that waits doesn't fail, so there it takes a call that ends.
        let too_many = FULL + 3 * READ_AHEAD / SLOW.len();
        // With `false` there is nothing to write, so only the reader can notice.
        for (unread, slow) in [
            (false, 0),
            (false, FULL),
            (false, FULL + 2),
            (true, FULL),
            (true, too_many),
        ] {
            if cfg!(windows) && slow == too_many {
                continue;
            }
            let (module, mut closed) = stub_with_peer();
            let (open, shutdown) = (Arc::new(Open::default()), CancellationToken::new());
            let (endpoint, _) = serve_with(module, shutdown, open.clone());
            let mut client = LineClient::connect(&endpoint.endpoint).await;
            client.request(&ECHO.replace("echo", "peer")).await;
            if unread {
                client.send(&ECHO.replace("echo", "big")).await;
            }
            let lines = format!("{SLOW}\n").repeat(slow);
            let send = client.try_send_partial(&lines);
            let _ = tokio::time::timeout(Duration::from_millis(500), send).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(client);
            tokio::time::timeout(Duration::from_secs(2), closed.recv())
                .await
                .unwrap_or_else(|_| panic!("not noticed within 2 s: {unread}, {slow}"));
            open.none().await;
        }
    }

    /// The connection is over by a bad line, and its last answer isn't read, when the shutdown comes.
    #[tokio::test]
    async fn serve_returns_though_a_client_does_not_read() {
        let (module, mut closed) = stub_with_peer();
        let (open, shutdown) = (Arc::new(Open::default()), CancellationToken::new());
        let (endpoint, server) = serve_with(module, shutdown.clone(), open.clone());
        let mut client = crate::connect_async(&endpoint.endpoint, crate::CONNECT_TIMEOUT)
            .await
            .unwrap();
        let (peer, big) = (ECHO.replace("echo", "peer"), ECHO.replace("echo", "big"));
        let lines = format!("{peer}\n{big}\n");
        client.write_all(lines.as_bytes()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        client.write_all(b"not UTF-8: \xff\n").await.unwrap();
        // That doesn't wait for the writer.
        tokio::time::timeout(Duration::from_secs(2), closed.recv())
            .await
            .expect("not closed within 2 s");
        open.none().await;
        assert!(!server.is_finished());
        shutdown.cancel();
        returns(server).await;
        drop(client);
    }

    /// One that is stopped in a debugger, say.
    #[tokio::test(start_paused = true)]
    async fn a_client_that_reads_nothing_for_long_gets_everything_afterwards() {
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
        let (module, _closed) = stub_with_peer();
        let (endpoint, _shutdown) = serve_for_test(module);
        let mut stream = crate::connect_async(&endpoint.endpoint, WRITE_LIMIT)
            .await
            .unwrap();
        let lines = format!("{}\n{ECHO}\n", ECHO.replace("echo", "big"));
        stream.write_all(lines.as_bytes()).await.unwrap();
        // The answer has begun.
        stream.read_u8().await.unwrap();
        sleep(10 * WRITE_LIMIT).await;
        let mut stream = tokio::io::BufReader::new(stream);
        let (mut big, mut echoed) = (String::new(), String::new());
        stream.read_line(&mut big).await.unwrap();
        stream.read_line(&mut echoed).await.unwrap();
        assert!(big.len() > 4 << 20, "{}", big.len());
        assert_eq!(echoed.trim_end(), ECHOED);
    }

    /// Only a socket can be closed for sending alone.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_client_that_sends_no_more_still_gets_its_answers() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let (module, _) = stub_module();
        let (endpoint, _shutdown) = serve_for_test(module);
        let address = endpoint.endpoint.address();
        let mut stream = tokio::net::UnixStream::connect(address).await.unwrap();
        let calls = 5 * CALLS_PER_CONNECTION;
        let lines = format!("{ECHO}\n").repeat(calls);
        stream.write_all(lines.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut answers = String::new();
        stream.read_to_string(&mut answers).await.unwrap();
        assert_eq!(answers.lines().count(), calls);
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

    /// [`Hooks`] that only set how many calls run at once.
    struct Calls(usize);

    impl Hooks for Calls {
        fn calls_per_connection(&self) -> usize {
            self.0
        }
    }

    /// With one call at a time, a quick call waits for the slower one sent before it. 0 counts as
    /// 1, and a huge number as no limit.
    #[tokio::test]
    async fn calls_per_connection_is_the_apps_choice() {
        for (calls, first) in [(1, "nap"), (0, "nap"), (2, "hi"), (usize::MAX, "hi")] {
            let (mut module, _) = stub_module();
            module
                .register_async_method("nap", |_, _, _| async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    "nap"
                })
                .unwrap();
            let shutdown = CancellationToken::new();
            let _stop = shutdown.clone().drop_guard();
            let (endpoint, _) = serve_with(module, shutdown, Arc::new(Calls(calls)));
            let mut client = LineClient::connect(&endpoint.endpoint).await;
            client
                .send(r#"{"jsonrpc":"2.0","id":9,"method":"nap"}"#)
                .await;
            client.send(ECHO).await;
            assert_eq!(client.recv_json().await["result"], first, "{calls} calls");
            client.recv_json().await;
        }
    }

    #[tokio::test]
    async fn serve_returns_after_shutdown() {
        let (module, _) = stub_module();
        let shutdown = CancellationToken::new();
        let (endpoint, server) = serve_with(module, shutdown.clone(), Arc::new(NoHooks));
        let mut client = LineClient::connect(&endpoint.endpoint).await;
        assert_echo(&mut client).await;
        client
            .request(r#"{"jsonrpc":"2.0","id":2,"method":"subscribe"}"#)
            .await;

        shutdown.cancel();
        returns(server).await;
        drop(client);
    }

    /// Each connection has its own [`Peer`]: one id for all its calls, and `closed` fires when it
    /// closes.
    #[tokio::test]
    async fn each_connection_has_its_own_peer() {
        let (closed_tx, mut closed_rx) = mpsc::unbounded_channel();
        let mut module = RpcModule::new(());
        module
            .register_method("peer", move |_, (), ext| {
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
            members: Vec<Option<String>>,
            outcome: Outcome,
        },
        Connections(u64),
    }

    #[derive(Default)]
    struct Recorder {
        seen: Mutex<Vec<Seen>>,
        /// The span `span` returned last; `finished` must get the same one back.
        current: Mutex<Option<tracing::Id>>,
    }

    impl Recorder {
        fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
    }

    /// What a [`SpanLog`] keeps: how many spans were made, and what was recorded as
    /// (span id, fields).
    type SpanState = (u64, Vec<(u64, String)>);

    /// A subscriber that gives spans ids and logs what is recorded on them.
    #[derive(Default, Clone)]
    struct SpanLog(Arc<Mutex<SpanState>>);

    impl tracing::Subscriber for SpanLog {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::Id {
            let mut log = self.0.lock().unwrap();
            log.0 += 1;
            tracing::Id::from_u64(log.0)
        }
        fn record(&self, id: &tracing::Id, values: &tracing::span::Record<'_>) {
            struct Fields(String);
            impl tracing::field::Visit for Fields {
                fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn Debug) {
                    use std::fmt::Write as _;
                    let _ = write!(self.0, "{}={value:?}", field.name());
                }
            }
            let mut fields = Fields(String::new());
            values.record(&mut fields);
            self.0.lock().unwrap().1.push((id.into_u64(), fields.0));
        }
        fn record_follows_from(&self, _: &tracing::Id, _: &tracing::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &tracing::Id) {}
        fn exit(&self, _: &tracing::Id) {}
    }

    impl Hooks for Recorder {
        fn members(&self) -> &'static [&'static str] {
            &["traceparent", "client"]
        }

        fn span(&self, method: &'static str, members: &[Option<String>]) -> tracing::Span {
            self.seen.lock().unwrap().push(Seen::Span {
                method,
                members: members.to_vec(),
            });
            let span = tracing::info_span!(
                "ipc.request",
                rpc.method = method,
                outcome = tracing::field::Empty
            );
            *self.current.lock().unwrap() = span.id();
            span
        }

        fn finished(
            &self,
            span: &tracing::Span,
            method: &'static str,
            members: &[Option<String>],
            outcome: &Outcome,
            took: Duration,
        ) {
            assert!(took < Duration::from_secs(2), "{took:?}");
            assert_eq!(
                span.id(),
                *self.current.lock().unwrap(),
                "not the span()'s span"
            );
            span.record("outcome", tracing::field::debug(outcome));
            self.seen.lock().unwrap().push(Seen::Finished {
                method,
                members: members.to_vec(),
                outcome: *outcome,
            });
        }

        fn connections(&self, open: u64) {
            self.seen.lock().unwrap().push(Seen::Connections(open));
        }
    }

    /// Answers `line` with a [`Recorder`] as the hooks, under a [`SpanLog`].
    async fn hooked(line: &str) -> (Option<String>, Vec<Seen>) {
        hooked_logged(line).await.0
    }

    async fn hooked_logged(line: &str) -> ((Option<String>, Vec<Seen>), SpanLog) {
        let log = SpanLog::default();
        let _guard = tracing::subscriber::set_default(log.clone());
        let recorder = Recorder::default();
        let (module, _) = stub_module();
        let (response, _) = handle_line(&module, line, &recorder).await;
        let seen = recorder.seen();
        let spans = seen
            .iter()
            .filter(|s| matches!(s, Seen::Span { .. }))
            .count();
        assert_eq!(
            log.0.lock().unwrap().0,
            u64::try_from(spans).unwrap(),
            "spans are real"
        );
        ((response, seen), log)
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

    /// `members` as `span` takes them: what `finished` must be given too.
    fn finished(method: &'static str, members: [Option<&str>; 2], outcome: Outcome) -> Seen {
        Seen::Finished {
            method,
            members: members.map(|m| m.map(str::to_owned)).to_vec(),
            outcome,
        }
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
                finished("echo", [Some(PARENT), Some("cli")], Outcome::Ok)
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
                [
                    span("echo", [None, None]),
                    finished("echo", [None, None], Outcome::Ok)
                ],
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
                [
                    span(method, [None, None]),
                    finished(method, [None, None], outcome)
                ],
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
                finished("echo", [None, Some("cli")], Outcome::Ok),
                span("unknown", [None, Some("gui")]),
                finished("unknown", [None, Some("gui")], Outcome::Error(-32601)),
            ]
        );
    }

    #[tokio::test]
    async fn a_method_that_panics_is_an_internal_error() {
        let internal = |id: u32| json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": "Internal error"}});
        for method in ["panic", "panic_later"] {
            let call = json!({"jsonrpc": "2.0", "id": 7, "method": method}).to_string();
            let (_, seen) = hooked(&call).await;
            assert_eq!(
                seen,
                [
                    span(method, [None, None]),
                    finished(method, [None, None], Outcome::Error(-32603))
                ]
            );

            let (module, _) = stub_module();
            let (endpoint, _shutdown) = serve_for_test(module);
            let mut client = LineClient::connect(&endpoint.endpoint).await;
            assert_eq!(client.request(&call).await, internal(7));
            let batch = client.request(&format!("[{call},{ECHO}]")).await;
            let echoed: Value = serde_json::from_str(ECHOED).unwrap();
            assert_eq!(batch, json!([internal(7), echoed]));
        }
    }

    /// A hook records on the span from `finished`, and a subscriber sees it: on the span
    /// `span` made, once per message.
    #[tokio::test]
    async fn finished_can_record_on_the_span() {
        let first = echo("");
        let second = r#"{"jsonrpc":"2.0","id":2,"method":"fail"}"#;
        let (_, log) = hooked_logged(&format!("[{first},{second}]")).await;
        let (made, recorded) = log.0.lock().unwrap().clone();
        assert_eq!(made, 2);
        assert_eq!(
            recorded,
            [
                (1, "outcome=Ok".to_owned()),
                (2, "outcome=Error(-32000)".to_owned())
            ]
        );
    }

    /// jsonrpsee's module prints each request and response whole at TRACE, though the server has no
    /// `rpc_logger` (the README warns about it).
    #[tokio::test]
    async fn the_server_logs_requests_and_responses_at_trace() {
        let capture = crate::rpc::capture::Capture::default();
        let _guard = tracing::subscriber::set_default(capture.clone());
        let (module, _) = stub_module();
        let line = r#"{"jsonrpc":"2.0","id":1,"method":"echo","params":["hunter2"]}"#;
        handle_line(&module, line, &NoHooks).await;
        let lines = capture.lines();
        let secret = |l: &String| l.starts_with("TRACE jsonrpsee") && l.contains("hunter2");
        assert!(
            lines.iter().any(|l| secret(l) && l.contains("Request:")),
            "{lines:#?}"
        );
        assert!(
            lines.iter().any(|l| secret(l) && l.contains("response:")),
            "{lines:#?}"
        );
    }

    #[tokio::test]
    async fn connections_hook_counts_up_and_down() {
        let (module, _) = stub_module();
        let recorder = Arc::new(Recorder::default());
        let shutdown = CancellationToken::new();
        let (endpoint, _) = serve_with(module, shutdown.clone(), recorder.clone());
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

    /// Connections opening and closing at once: the last number reported is the true one (0).
    #[test]
    fn the_last_connection_count_reported_is_true() {
        struct Last(AtomicU64);
        impl Hooks for Last {
            fn connections(&self, open: u64) {
                std::thread::sleep(Duration::from_micros(20)); // widens the window for a late report
                let before = self.0.swap(open, Ordering::SeqCst);
                assert_eq!(before.abs_diff(open), 1, "reported {open} after {before}");
            }
        }
        let (open, hooks) = (Arc::new(Mutex::new(0)), Arc::new(Last(AtomicU64::new(0))));
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..20 {
                        drop(Counted::new(open.clone(), hooks.clone()));
                    }
                });
            }
        });
        assert_eq!(hooks.0.load(Ordering::SeqCst), 0);
        assert_eq!(*open.lock().unwrap(), 0);
    }
}
