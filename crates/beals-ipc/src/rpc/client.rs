//! The client side: a jsonrpsee [Client] over the line-framed local socket.

use super::client_line_codec;
use crate::{AsyncStream, ConnectError, Endpoint, connect_async};
use futures_lite::StreamExt;
use jsonrpsee::core::client::async_client::RpcService;
use jsonrpsee::core::client::{
    ClientBuilder, ReceivedMessage, TransportReceiverT, TransportSenderT,
};
use jsonrpsee::core::middleware::layer::RpcLogger;
use jsonrpsee::core::middleware::{
    Batch, BatchEntry, Notification, RpcServiceBuilder, RpcServiceT,
};
use jsonrpsee::types::{Id, Request};
use serde::Deserialize;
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

/// Called once per request, in the future that makes the call, for string members to add to the
/// request (such as a trace parent or the kind of client). The server reads them with
/// [`Hooks::members`](super::Hooks::members).
pub type MembersFn = Arc<dyn Fn() -> Vec<(&'static str, String)> + Send + Sync>;

/// The members noted per request not yet written: the line is written on jsonrpsee's task,
/// where the caller's context (its span, its task-locals) isn't current.
type Noted = Arc<Mutex<HashMap<Id<'static>, Vec<(&'static str, String)>>>>;

/// Client middleware that asks [`MembersFn`] in the caller's future and notes the answer
/// against each request's ID. Public only because it appears in [`Client`].
#[derive(Clone)]
pub struct Members {
    inner: RpcService,
    ask: Option<MembersFn>,
    noted: Noted,
}

impl fmt::Debug for Members {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Members").finish_non_exhaustive()
    }
}

impl Members {
    fn note(&self, id: &Id<'_>) {
        if let Some(ask) = &self.ask {
            let members = ask();
            if !members.is_empty() {
                let mut noted = self.noted.lock().unwrap_or_else(PoisonError::into_inner);
                noted.insert(id.clone().into_owned(), members);
            }
        }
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
        self.note(&request.id);
        self.inner.call(request)
    }

    fn batch<'a>(&self, batch: Batch<'a>) -> impl Future<Output = Self::BatchResponse> + Send + 'a {
        for entry in batch.iter() {
            if let Ok(BatchEntry::Call(request)) = entry {
                self.note(&request.id);
            }
        }
        self.inner.batch(batch)
    }

    fn notification<'a>(
        &self,
        notification: Notification<'a>,
    ) -> impl Future<Output = Self::NotificationResponse> + Send + 'a {
        self.inner.notification(notification)
    }
}

/// The members noted for `line`'s request, or for the last in a batch that has any.
fn take_members(line: &str, noted: &Noted) -> Vec<(&'static str, String)> {
    #[derive(Deserialize)]
    struct Head<'a> {
        #[serde(borrow)]
        id: Option<Id<'a>>,
    }
    let heads = match serde_json::from_str::<Head>(line) {
        Ok(head) => vec![head],
        Err(_) => match serde_json::from_str::<Vec<Head>>(line) {
            Ok(heads) => heads,
            Err(_) => return Vec::new(),
        },
    };
    let mut noted = noted.lock().unwrap_or_else(PoisonError::into_inner);
    let mut found = Vec::new();
    for id in heads.into_iter().filter_map(|head| head.id) {
        if let Some(members) = noted.remove(&id.into_owned()) {
            found = members;
        }
    }
    found
}

/// `line` with `members` added to its request, or to each in a batch. The rest of the text is
/// kept as it is, as is a line that isn't JSON.
fn add_members(line: &str, members: &[(&'static str, String)]) -> String {
    if members.is_empty() {
        return line.to_owned();
    }
    let members = members
        .iter()
        .map(|(name, value)| format!("\"{name}\":{}", serde_json::json!(value)))
        .collect::<Vec<_>>()
        .join(",");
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

/// Writes each message as one line, with the members noted for it.
struct LineSender {
    writer: WriteHalf<AsyncStream>,
    noted: Noted,
}

impl TransportSenderT for LineSender {
    type Error = LineError;

    async fn send(&mut self, msg: String) -> Result<(), LineError> {
        let members = take_members(&msg, &self.noted);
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
struct LineReceiver(FramedRead<ReadHalf<AsyncStream>, LinesCodec>);

impl TransportReceiverT for LineReceiver {
    type Error = LineError;

    async fn receive(&mut self) -> Result<ReceivedMessage, LineError> {
        match self.0.next().await {
            Some(line) => Ok(ReceivedMessage::Text(line?)),
            None => Err(LineError::Closed),
        }
    }
}

/// Connects to the server at `endpoint`; `timeout` is [`connect_async`]'s. `members`, if given, is
/// called for each request to add string members to it. Must be called inside a tokio runtime.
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
    };
    let receiver = LineReceiver(FramedRead::new(reader, client_line_codec()));
    Ok(build(sender, receiver, members, noted))
}

/// A [`Client`] over another transport, such as a test's stand-in server. `members` are asked
/// for as in [`connect`], but only [`connect`]'s writer adds them to the lines, so they have no
/// effect here. Must be called inside a tokio runtime.
pub fn client_over(
    sender: impl TransportSenderT + Send,
    receiver: impl TransportReceiverT + Send,
    members: Option<MembersFn>,
) -> Client {
    build(sender, receiver, members, Noted::default())
}

/// Must be called inside a tokio runtime.
fn build(
    sender: impl TransportSenderT + Send,
    receiver: impl TransportReceiverT + Send,
    members: Option<MembersFn>,
    noted: Noted,
) -> Client {
    // The default's logger, kept, around ours.
    let middleware = RpcServiceBuilder::new()
        .rpc_logger(1024)
        .layer_fn(move |inner| Members {
            inner,
            ask: members.clone(),
            noted: noted.clone(),
        });
    ClientBuilder::default()
        .set_rpc_middleware(middleware)
        .build_with_tokio(sender, receiver)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::{Hooks, MAX_MESSAGE_BYTES, serve};
    use crate::testing::{serve_for_test, unique_endpoint};
    use crate::{CONNECT_TIMEOUT, bind_async};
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

    /// Records the "client" member of each "echo" the server answers.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<Option<String>>>);

    impl Hooks for Arc<Recorder> {
        fn members(&self) -> &'static [&'static str] {
            &["client"]
        }

        fn span(&self, method: &'static str, members: &[Option<String>]) -> tracing::Span {
            if method == "echo" {
                self.0.lock().unwrap().push(members[0].clone());
            }
            tracing::Span::none()
        }
    }

    /// The members are read in the future that issues the request, where the caller's
    /// task-locals (and span) are visible, not on the client's background task.
    #[tokio::test]
    async fn members_run_in_the_callers_context() {
        let endpoint = unique_endpoint();
        let listener = bind_async(&endpoint.endpoint, None).unwrap();
        let recorder = Arc::new(Recorder::default());
        let shutdown = CancellationToken::new();
        tokio::spawn(serve(
            listener,
            module(),
            shutdown.clone(),
            Arc::new(recorder.clone()),
        ));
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
            [Some("a".to_owned()), Some(String::new())]
        );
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
