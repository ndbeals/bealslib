//! The client side: a jsonrpsee [Client] over the line-framed local socket.

use super::{MAX_MESSAGE_BYTES, client_line_codec};
use crate::{AsyncStream, ConnectError, Endpoint, connect_async};
use futures_lite::StreamExt;
use jsonrpsee::core::client::async_client::RpcService;
use jsonrpsee::core::client::{
    ClientBuilder, Error as ClientError, ReceivedMessage, TransportReceiverT, TransportSenderT,
};
use jsonrpsee::core::middleware::layer::RpcLogger;
use jsonrpsee::core::middleware::{
    Batch, BatchEntry, Notification, RpcServiceBuilder, RpcServiceT,
};
use jsonrpsee::types::error::OVERSIZED_REQUEST_CODE;
use jsonrpsee::types::{ErrorObject, Id, Request};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};

/// A connected JSON-RPC client. Typed calls come from the client trait that
/// jsonrpsee's `#[rpc(client)]` macro generates.
pub type Client = jsonrpsee::core::client::Client<RpcLogger<Members>>;

/// Called once per request (each call of a batch too), in the future that makes the call, for string
/// members to add to the request (such as a trace parent or the kind of client). The server reads
/// them with [`Hooks::members`](super::Hooks::members).
///
/// A line that is not a request jsonrpsee was asked for gets its members when it is written, on
/// jsonrpsee's own task, where the caller's span and task-locals are not current: a notification,
/// and the line jsonrpsee sends by itself when a subscription is dropped. If the closure panics
/// there, the line goes out without members (the panic costs only those), so read a task-local
/// with `try_with`, not `with`.
///
/// Their length is counted toward [`MAX_MESSAGE_BYTES`] before a request is sent. For a notification only 4 KiB are kept
/// free: with longer members, one near the limit can still go over it, and the server then closes the connection.
pub type MembersFn = Arc<dyn Fn() -> Vec<(&'static str, String)> + Send + Sync>;

/// The members noted per request not yet written (an empty list too: the request has its answer
/// already): the line is written on jsonrpsee's task, where the caller's context (its span, its
/// task-locals) isn't current.
type Noted = Arc<Mutex<HashMap<Id<'static>, Vec<(&'static str, String)>>>>;

tokio::task_local! {
    /// Set around a call of a [`Link`](crate::link::Link). A request made in it keeps a clone until its answer has
    /// come, also when nobody waits for that any more: so long the daemon is still at it.
    pub(crate) static CALL: Arc<()>;
}

/// The requests made in a [`CALL`] that have no answer yet.
type Owed = Arc<Mutex<HashMap<Id<'static>, Arc<()>>>>;

/// Client middleware that asks [`MembersFn`] in the caller's future and notes the answer
/// against each request's ID, and refuses what the server wouldn't take. Public only because it
/// appears in [`Client`].
#[derive(Clone)]
pub struct Members {
    inner: RpcService,
    ask: Option<MembersFn>,
    noted: Noted,
    /// `None` when nothing sees the answers' lines.
    owed: Option<Owed>,
    /// The longest line that the server takes, if there is a limit.
    max_line: Option<usize>,
}

impl fmt::Debug for Members {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Members").finish_non_exhaustive()
    }
}

impl Members {
    /// Asks for the members of each of the calls `ids`, and notes them if `message`, of so many `entries`, isn't
    /// too long with them.
    fn note(
        &self,
        message: &impl Serialize,
        ids: &[&Id<'_>],
        entries: usize,
    ) -> Result<(), ClientError> {
        let Some(ask) = &self.ask else {
            return self.check_size(message, 0);
        };
        let members: Vec<_> = ids.iter().map(|_| ask()).collect();
        // As the line is written: each entry gets those of the last call that has any.
        let added = members.iter().rfind(|members| !members.is_empty());
        let added = added.map_or(0, |members| members_text(members).len() + 1);
        self.check_size(message, entries * added)?;
        let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
        noted.extend(ids.iter().map(|id| (*id).clone().into_owned()).zip(members));
        Ok(())
    }

    /// Notes the requests `ids` in [`Owed`].
    fn owe(&self, ids: &[&Id<'_>]) {
        if let (Some(owed), Ok(call)) = (&self.owed, CALL.try_with(Arc::clone)) {
            let mut owed = owed.lock().unwrap_or_else(PoisonError::into_inner);
            owed.extend(
                ids.iter()
                    .map(|id| ((*id).clone().into_owned(), call.clone())),
            );
        }
    }

    /// An error if `message`, with `added` bytes of members, is longer than the server takes: it would close
    /// the connection, and every other call on it would fail too.
    fn check_size(&self, message: &impl Serialize, added: usize) -> Result<(), ClientError> {
        let Some(max) = self.max_line else {
            return Ok(());
        };
        let mut size = Size(added);
        serde_json::to_writer(&mut size, message)?;
        if size.0 <= max {
            return Ok(());
        }
        let message = format!(
            "the request is too big: {} bytes, and the limit is {max}",
            size.0
        );
        let error = ErrorObject::owned(OVERSIZED_REQUEST_CODE, message, None::<()>);
        Err(ClientError::Call(error))
    }
}

/// What is kept free for the [members](MembersFn) of a notification: they are only known when it is written.
const ROOM_FOR_MEMBERS: usize = 4 << 10;

/// Counts what is written to it.
struct Size(usize);

impl io::Write for Size {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RpcServiceT for Members {
    type MethodResponse = <RpcService as RpcServiceT>::MethodResponse;
    type NotificationResponse = <RpcService as RpcServiceT>::NotificationResponse;
    type BatchResponse = <RpcService as RpcServiceT>::BatchResponse;

    fn call<'a>(
        &self,
        request: Request<'a>,
    ) -> impl Future<Output = Self::MethodResponse> + Send + 'a {
        let noted = self.note(&request, &[&request.id], 1);
        let noted = noted.inspect(|()| self.owe(&[&request.id]));
        let call = noted.map(|()| self.inner.call(request));
        async move { call?.await }
    }

    fn batch<'a>(&self, batch: Batch<'a>) -> impl Future<Output = Self::BatchResponse> + Send + 'a {
        let ids: Vec<_> = batch
            .iter()
            .filter_map(|entry| match entry {
                Ok(BatchEntry::Call(request)) => Some(&request.id),
                _ => None,
            })
            .collect();
        let noted = self.note(&batch, &ids, batch.len());
        let noted = noted.inspect(|()| self.owe(&ids));
        let call = noted.map(|()| self.inner.batch(batch));
        async move { call?.await }
    }

    fn notification<'a>(
        &self,
        notification: Notification<'a>,
    ) -> impl Future<Output = Self::NotificationResponse> + Send + 'a {
        let room = self.ask.as_ref().map_or(0, |_| ROOM_FOR_MEMBERS);
        let checked = self.check_size(&notification, room);
        let call = checked.map(|()| self.inner.notification(notification));
        async move { call?.await }
    }
}

/// The IDs in `line`, a message or a batch.
fn ids(line: &str) -> Vec<Id<'static>> {
    #[derive(Deserialize)]
    struct Head<'a> {
        #[serde(borrow)]
        id: Option<Id<'a>>,
    }
    let heads = match serde_json::from_str::<Head>(line) {
        Ok(head) => vec![head],
        Err(_) => serde_json::from_str::<Vec<Head>>(line).unwrap_or_default(),
    };
    let ids = heads.into_iter().filter_map(|head| head.id);
    ids.map(Id::into_owned).collect()
}

/// The members noted for `line`'s request, or for the last in a batch that has any; `None` when
/// nothing was noted for it (a notification, an unsubscribe).
fn take_members(line: &str, noted: &Noted) -> Option<Vec<(&'static str, String)>> {
    let mut noted = noted.lock().unwrap_or_else(PoisonError::into_inner);
    let mut found = None;
    for id in ids(line) {
        if let Some(members) = noted.remove(&id)
            && (!members.is_empty() || found.is_none())
        {
            found = Some(members);
        }
    }
    found
}

/// `members` as they are written into a request, without the comma before them.
fn members_text(members: &[(&'static str, String)]) -> String {
    members
        .iter()
        .map(|(name, value)| format!("\"{name}\":{}", serde_json::json!(value)))
        .collect::<Vec<_>>()
        .join(",")
}

/// `line` with `members` added to its request, or to each in a batch. The rest of the text is
/// kept as it is, as is a line that isn't JSON.
fn add_members(line: &str, members: &[(&'static str, String)]) -> String {
    if members.is_empty() {
        return line.to_owned();
    }
    let members = members_text(members);
    let object = |text: &str| match text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        Some(body) => {
            let comma = if body.trim().is_empty() { "" } else { "," };
            format!("{{{body}{comma}{members}}}")
        }
        None => text.to_owned(),
    };
    let Ok(raw) = serde_json::from_str::<&RawValue>(line) else {
        return line.to_owned();
    };
    match serde_json::from_str::<Vec<&RawValue>>(raw.get()) {
        Ok(batch) => {
            let items: Vec<String> = batch.iter().map(|item| object(item.get())).collect();
            format!("[{}]", items.join(","))
        }
        Err(_) => object(raw.get()),
    }
}

/// Why sending or receiving on the connection failed.
#[derive(Debug)]
pub enum LineError {
    /// The underlying stream failed.
    Io(io::Error),
    /// A line was unreadable.
    Codec(LinesCodecError),
    /// The server closed the connection.
    Closed,
}

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LineError::Io(error) => error.fmt(f),
            LineError::Codec(error) => error.fmt(f),
            LineError::Closed => f.write_str("the server closed the connection"),
        }
    }
}

impl Error for LineError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            LineError::Io(error) => Some(error),
            LineError::Codec(error) => Some(error),
            LineError::Closed => None,
        }
    }
}

impl From<io::Error> for LineError {
    fn from(error: io::Error) -> Self {
        LineError::Io(error)
    }
}

impl From<LinesCodecError> for LineError {
    fn from(error: LinesCodecError) -> Self {
        LineError::Codec(error)
    }
}

/// Writes each message as one line, with the members noted for it, or else the ones `ask` gives now.
struct LineSender {
    writer: WriteHalf<AsyncStream>,
    noted: Noted,
    ask: Option<MembersFn>,
}

impl TransportSenderT for LineSender {
    type Error = LineError;

    async fn send(&mut self, msg: String) -> Result<(), LineError> {
        // A panic here would end this task, and with it every later call on the client.
        let ask_now = |ask: &MembersFn| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ask())).unwrap_or_default()
        };
        let members = take_members(&msg, &self.noted)
            .unwrap_or_else(|| self.ask.as_ref().map_or_else(Vec::new, ask_now));
        let mut line = add_members(&msg, &members);
        line.push('\n');
        self.writer.write_all(line.as_bytes()).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn close(&mut self) -> Result<(), LineError> {
        self.writer.shutdown().await?;
        Ok(())
    }
}

/// Reads one message per line.
struct LineReceiver {
    lines: FramedRead<ReadHalf<AsyncStream>, LinesCodec>,
    owed: Owed,
}

impl TransportReceiverT for LineReceiver {
    type Error = LineError;

    async fn receive(&mut self) -> Result<ReceivedMessage, LineError> {
        let line = self.lines.next().await.ok_or(LineError::Closed)??;
        let mut owed = self.owed.lock().unwrap_or_else(PoisonError::into_inner);
        if !owed.is_empty() {
            for id in ids(&line) {
                owed.remove(&id);
            }
        }
        Ok(ReceivedMessage::Text(line))
    }
}

/// Connects to the server at `endpoint`; `timeout` is [`connect_async`]'s. `members`, if given, is
/// called for each request to add string members to it. Must be called inside a tokio runtime.
///
/// A request, batch or notification that is too long for the server ([`MAX_MESSAGE_BYTES`] with its members; those of
/// a notification count as 4 KiB) isn't sent: it fails with an error object of code [`OVERSIZED_REQUEST_CODE`], and the
/// connection stays.
///
/// # Errors
///
/// As [`connect_async`].
pub async fn connect(
    endpoint: &Endpoint,
    timeout: Duration,
    members: Option<MembersFn>,
) -> Result<Client, ConnectError> {
    let stream = connect_async(endpoint, timeout).await?;
    let (reader, writer) = tokio::io::split(stream);
    let noted = Noted::default();
    let sender = LineSender {
        writer,
        noted: noted.clone(),
        ask: members.clone(),
    };
    let owed = Owed::default();
    let receiver = LineReceiver {
        lines: FramedRead::new(reader, client_line_codec()),
        owed: owed.clone(),
    };
    let max_line = Some(MAX_MESSAGE_BYTES);
    let owed = Some(owed);
    Ok(build(sender, receiver, members, noted, owed, max_line))
}

/// A [`Client`] over another transport, such as a test's stand-in server. `members` are asked
/// for as in [`connect`], but only [`connect`]'s writer adds them to the lines, so they have no
/// effect here. Must be called inside a tokio runtime.
pub fn client_over(
    sender: impl TransportSenderT + Send,
    receiver: impl TransportReceiverT + Send,
    members: Option<MembersFn>,
) -> Client {
    build(sender, receiver, members, Noted::default(), None, None)
}

/// Must be called inside a tokio runtime.
fn build(
    sender: impl TransportSenderT + Send,
    receiver: impl TransportReceiverT + Send,
    members: Option<MembersFn>,
    noted: Noted,
    owed: Option<Owed>,
    max_line: Option<usize>,
) -> Client {
    // The default's logger, kept, around ours.
    let middleware = RpcServiceBuilder::new()
        .rpc_logger(1024)
        .layer_fn(move |inner| Members {
            inner,
            ask: members.clone(),
            noted: noted.clone(),
            owed: owed.clone(),
            max_line,
        });
    ClientBuilder::default()
        .set_rpc_middleware(middleware)
        .build_with_tokio(sender, receiver)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CONNECT_TIMEOUT;
    use crate::rpc::{Hooks, MAX_MESSAGE_BYTES};
    use crate::testing::{serve_for_test, serve_with, unique_endpoint};
    use jsonrpsee::core::client::ClientT as _;
    use jsonrpsee::core::{RpcResult, SubscriptionResult};
    use jsonrpsee::proc_macros::rpc;
    use jsonrpsee::{PendingSubscriptionSink, RpcModule};
    use std::sync::Mutex;
    use tokio_util::sync::CancellationToken;

    #[rpc(server, client)]
    trait TestApi {
        #[method(name = "echo")]
        async fn echo(&self, text: String) -> RpcResult<String>;

        /// A string longer than the server's own line limit.
        #[method(name = "big")]
        async fn big(&self) -> RpcResult<String>;

        /// Sends 1 and 2.
        #[subscription(name = "subscribe", unsubscribe = "unsubscribe", item = u64)]
        async fn watch(&self) -> SubscriptionResult;
    }

    struct Stub;

    #[jsonrpsee::core::async_trait]
    impl TestApiServer for Stub {
        async fn echo(&self, text: String) -> RpcResult<String> {
            Ok(text)
        }

        async fn big(&self) -> RpcResult<String> {
            Ok("x".repeat(MAX_MESSAGE_BYTES + 10))
        }

        async fn watch(&self, pending: PendingSubscriptionSink) -> SubscriptionResult {
            let sink = pending.accept().await?;
            for n in 1..=2u64 {
                sink.send(jsonrpsee::core::to_json_raw_value(&n)?).await?;
            }
            Ok(())
        }
    }

    fn module() -> RpcModule<()> {
        let mut module = RpcModule::new(());
        module.merge(Stub.into_rpc()).unwrap();
        module
    }

    #[tokio::test]
    async fn typed_calls_over_pipe() {
        let (endpoint, _shutdown) = serve_for_test(module());
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, None)
            .await
            .unwrap();
        assert_eq!(client.echo("hi".into()).await.unwrap(), "hi");
    }

    #[tokio::test]
    async fn typed_subscription_over_pipe() {
        let (endpoint, _shutdown) = serve_for_test(module());
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, None)
            .await
            .unwrap();
        let mut sub = client.watch().await.unwrap();
        for n in 1..=2u64 {
            let item = tokio::time::timeout(Duration::from_secs(2), sub.next())
                .await
                .expect("no item within 2 s")
                .expect("subscription ended")
                .unwrap();
            assert_eq!(item, n);
        }
    }

    #[tokio::test]
    async fn connect_without_daemon_is_not_running() {
        let endpoint = unique_endpoint();
        assert!(matches!(
            connect(&endpoint.endpoint, CONNECT_TIMEOUT, None).await,
            Err(ConnectError::NotRunning)
        ));
    }

    #[test]
    fn members_are_added_to_a_request_and_a_batch() {
        let both = [
            ("traceparent", "tp".to_owned()),
            ("client", "gui".to_owned()),
        ];
        let one = r#"{"jsonrpc":"2.0","id":1,"method":"m"}"#;
        let added = r#"{"jsonrpc":"2.0","id":1,"method":"m","traceparent":"tp","client":"gui"}"#;
        assert_eq!(add_members(one, &both), added);
        let batch = format!("[{one},{one}]");
        assert_eq!(add_members(&batch, &both), format!("[{added},{added}]"));
        assert_eq!(
            add_members("{}", &[("client", "cli".to_owned())]),
            r#"{"client":"cli"}"#
        );
        assert_eq!(add_members(one, &[]), one);
        for not_json in ["", "not json", "{\"id\":", "42"] {
            assert_eq!(add_members(not_json, &both), not_json);
        }
    }

    tokio::task_local! {
        static CALLER: &'static str;
    }

    /// Records the method and "client" member of each message the server answers.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<(&'static str, Option<String>)>>);

    impl Hooks for Arc<Recorder> {
        fn members(&self) -> &'static [&'static str] {
            &["client"]
        }

        fn span(&self, method: &'static str, members: &[Option<String>]) -> tracing::Span {
            self.0.lock().unwrap().push((method, members[0].clone()));
            tracing::Span::none()
        }
    }

    /// The members are read in the future that issues the request, where the caller's
    /// task-locals (and span) are visible, not on the client's background task.
    #[tokio::test]
    async fn members_run_in_the_callers_context() {
        let recorder = Arc::new(Recorder::default());
        let shutdown = CancellationToken::new();
        let hooks = Arc::new(recorder.clone());
        let (endpoint, _) = serve_with(module(), shutdown.clone(), hooks);
        let members: MembersFn = Arc::new(|| {
            vec![(
                "client",
                CALLER
                    .try_with(std::string::ToString::to_string)
                    .unwrap_or_default(),
            )]
        });
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, Some(members))
            .await
            .unwrap();
        CALLER.scope("a", client.echo("x".into())).await.unwrap();
        client.echo("y".into()).await.unwrap();
        shutdown.cancel();
        assert_eq!(
            *recorder.0.lock().unwrap(),
            [
                ("echo", Some("a".to_owned())),
                ("echo", Some(String::new()))
            ]
        );
    }

    /// A request whose members came out empty is written as it is: they are not asked for again
    /// when the line is written.
    #[tokio::test]
    async fn empty_members_are_asked_for_once() {
        let (endpoint, _shutdown) = serve_for_test(module());
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        let members: MembersFn = Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Vec::new()
        });
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, Some(members))
            .await
            .unwrap();
        client.echo("x".into()).await.unwrap();
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// A notification and the line that ends a dropped subscription carry the members too, though
    /// nobody noted them for the request: the members are asked for as the line is written.
    #[tokio::test]
    async fn a_notification_and_an_unsubscribe_carry_the_members() {
        let recorder = Arc::new(Recorder::default());
        let shutdown = CancellationToken::new();
        let _stop = shutdown.clone().drop_guard();
        let hooks = Arc::new(recorder.clone());
        let (endpoint, _) = serve_with(module(), shutdown, hooks);
        let members: MembersFn = Arc::new(|| vec![("client", "cli".to_owned())]);
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, Some(members))
            .await
            .unwrap();
        client
            .notification("echo", jsonrpsee::core::rpc_params!["x"])
            .await
            .unwrap();
        drop(client.watch().await.unwrap());
        tokio::time::timeout(Duration::from_secs(2), async {
            while !recorder
                .0
                .lock()
                .unwrap()
                .iter()
                .any(|(m, _)| *m == "unsubscribe")
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("no unsubscribe within 2 s");
        let seen = recorder.0.lock().unwrap().clone();
        let cli = Some("cli".to_owned());
        assert!(seen.contains(&("echo", cli.clone())), "{seen:?}");
        assert!(seen.contains(&("unsubscribe", cli.clone())), "{seen:?}");
        assert!(seen.iter().all(|(_, member)| *member == cli), "{seen:?}");
    }

    /// A closure that reads a task-local with `with` panics where the line is written (not the
    /// caller's task): that costs the members of that line, not the client.
    #[tokio::test]
    async fn a_members_closure_that_panics_on_the_writer_task_costs_only_the_members() {
        let (endpoint, _shutdown) = serve_for_test(module());
        let members: MembersFn = Arc::new(|| vec![("client", CALLER.with(ToString::to_string))]);
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, Some(members))
            .await
            .unwrap();
        client
            .notification("echo", jsonrpsee::core::rpc_params!["x"])
            .await
            .unwrap();
        let echoed = CALLER.scope("a", client.echo("y".into())).await;
        assert_eq!(echoed.unwrap(), "y");
    }

    /// The client's `rpc_logger` prints each request and response whole at TRACE (the README warns
    /// about it).
    #[tokio::test]
    async fn the_client_logs_requests_and_responses_at_trace() {
        let (endpoint, _shutdown) = serve_for_test(module());
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, None)
            .await
            .unwrap();
        let capture = crate::rpc::capture::Capture::default();
        let _guard = tracing::subscriber::set_default(capture.clone());
        client.echo("hunter2".into()).await.unwrap();
        let lines = capture.lines();
        // The last is the raw line the client receives, whole.
        for wanted in [
            "TRACE jsonrpsee: request = ",
            "TRACE jsonrpsee: response = ",
            "TRACE jsonrpsee-client: rx: ",
        ] {
            assert!(
                lines
                    .iter()
                    .any(|l| l.starts_with(wanted) && l.contains("hunter2")),
                "{wanted}: {lines:#?}"
            );
        }
    }

    /// A request that the server would close the connection for fails by itself, and the largest that is
    /// sent, with members, arrives.
    #[tokio::test]
    async fn a_request_over_the_server_limit_is_refused_and_the_connection_stays() {
        let (endpoint, _shutdown) = serve_for_test(module());
        let members: MembersFn = Arc::new(|| vec![("client", "cli".repeat(1000))]);
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, Some(members))
            .await
            .unwrap();
        let error = client.echo("x".repeat(MAX_MESSAGE_BYTES)).await;
        let Err(ClientError::Call(error)) = error else {
            panic!("the request was sent");
        };
        assert_eq!(error.code(), OVERSIZED_REQUEST_CODE);
        assert!(error.message().contains("too big"), "{error}");
        let long = "x".repeat(MAX_MESSAGE_BYTES);
        let sent = client.notification("echo", jsonrpsee::core::rpc_params![&long]);
        assert!(sent.await.is_err());
        let mut batch = jsonrpsee::core::params::BatchRequestBuilder::new();
        for _ in 0..2 {
            let half = &long[..MAX_MESSAGE_BYTES / 2];
            batch
                .insert("echo", jsonrpsee::core::rpc_params![half])
                .unwrap();
        }
        assert!(client.batch_request::<String>(batch).await.is_err());

        // `{"jsonrpc":"2.0","id":…,"method":"echo","params":[""]}` around it.
        let fits = "x".repeat(MAX_MESSAGE_BYTES - ROOM_FOR_MEMBERS - 100);
        assert_eq!(client.echo(fits.clone()).await.unwrap(), fits);
    }

    /// The members are counted as they are written: to the byte, and for each entry of a batch.
    #[tokio::test]
    async fn members_count_toward_the_server_limit() {
        use jsonrpsee::core::params::BatchRequestBuilder;
        let (endpoint, _shutdown) = serve_for_test(module());
        let members: MembersFn = Arc::new(|| vec![("client", "\"".repeat(3000))]);
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, Some(members))
            .await
            .unwrap();
        // The ID's digits don't change on the way: one call each.
        let around = r#"{"jsonrpc":"2.0","id":0,"method":"echo","params":[""],"client":""}"#;
        let most = MAX_MESSAGE_BYTES - around.len() - 6000;
        let sent = client.echo("x".repeat(most)).await;
        assert_eq!(sent.unwrap().len(), most);
        let sent = client.echo("x".repeat(most + 1)).await;
        assert!(matches!(sent, Err(ClientError::Call(_))), "{sent:?}");

        for (text, fits) in [(4_300, true), (4_500, false)] {
            let mut batch = BatchRequestBuilder::new();
            for _ in 0..100 {
                let params = jsonrpsee::core::rpc_params!["x".repeat(text)];
                batch.insert("echo", params).unwrap();
            }
            let sent = client.batch_request::<String>(batch).await;
            assert_eq!(sent.is_ok(), fits, "{:?}", sent.err());
        }
        assert_eq!(client.echo("again".into()).await.unwrap(), "again");
    }

    /// A response line over the server's own limit reaches the client whole, and the connection
    /// stays usable.
    #[tokio::test]
    async fn a_response_over_the_server_limit_arrives() {
        let (endpoint, _shutdown) = serve_for_test(module());
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, None)
            .await
            .unwrap();
        assert_eq!(client.big().await.unwrap().len(), MAX_MESSAGE_BYTES + 10);
        assert_eq!(client.echo("again".into()).await.unwrap(), "again");
    }
}
