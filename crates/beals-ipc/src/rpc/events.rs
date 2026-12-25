//! The server's side of an event subscription.

use super::codes;
use jsonrpsee::SubscriptionSink;
use jsonrpsee::core::server::TrySendError;
use jsonrpsee::core::{SubscriptionError, to_json_raw_value};
use jsonrpsee::types::ErrorObjectOwned;
use serde::Serialize;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio_util::sync::CancellationToken;

/// Why [`send_events`] ended a subscription that the client still wanted. `?` in a subscription method turns
/// it into the notification that tells the client: an error object with a code of [`codes`].
///
/// It has no `Display`: jsonrpsee would then send its text, without a code.
#[derive(Debug)]
pub enum EventsEnded {
    /// The daemon is shutting down ([`codes::SHUTTING_DOWN`]).
    ShuttingDown,
    /// The client doesn't read fast enough, and events are lost ([`codes::LAGGED`]). It subscribes again and
    /// gets a fresh snapshot.
    Lagged,
    /// An event can't be written as JSON ([`codes::INTERNAL`]).
    Json(serde_json::Error),
}

impl From<EventsEnded> for SubscriptionError {
    fn from(ended: EventsEnded) -> Self {
        let (code, message) = match ended {
            EventsEnded::ShuttingDown => {
                (codes::SHUTTING_DOWN, "daemon is shutting down".to_owned())
            }
            EventsEnded::Lagged => (
                codes::LAGGED,
                "subscriber fell behind; resubscribe for a fresh snapshot".to_owned(),
            ),
            EventsEnded::Json(e) => (codes::INTERNAL, e.to_string()),
        };
        let error = ErrorObjectOwned::owned(code, message, None::<()>);
        match to_json_raw_value(&error) {
            Ok(raw) => SubscriptionError::from_json(raw),
            Err(e) => SubscriptionError::from(e),
        }
    }
}

/// Where [`send_events`] gets its events. A `broadcast::Receiver` is one; an app that reads several, or leaves
/// out what the client didn't ask for, has a struct of its own.
// Not a closure: rustc can't prove that a subscription method with an `AsyncFnMut` in it is `Send`.
pub trait EventSource: Send {
    type Event: Serialize + Send;

    /// Waits for the next event for this client. It may be dropped while it waits, but only when the
    /// subscription ends.
    fn next(&mut self) -> impl Future<Output = Result<Self::Event, RecvError>> + Send;
}

impl<E: Serialize + Clone + Send> EventSource for broadcast::Receiver<E> {
    type Event = E;

    async fn next(&mut self) -> Result<E, RecvError> {
        self.recv().await
    }
}

/// Sends `snapshot`, then each event of `events`, until the client is gone, `events` gives
/// `RecvError::Closed` (both `Ok`) or `shutdown` fires.
///
/// The snapshot may wait for the client to read, but not past `shutdown`. Later events never wait: when the
/// buffer ([`SUBSCRIPTION_BUFFER`](super::SUBSCRIPTION_BUFFER)) is full, or `events` gives
/// `RecvError::Lagged`, the subscription ends with [`EventsEnded::Lagged`], as the client no longer
/// knows what holds.
///
/// Subscribe to what `events` reads **before** you take the snapshot, or what happens between the two is lost.
///
/// # Errors
///
/// [`EventsEnded`]. The sink still works then, for a last event of the app's own.
pub async fn send_events<S: EventSource>(
    sink: &mut SubscriptionSink,
    snapshot: Vec<S::Event>,
    mut events: S,
    shutdown: &CancellationToken,
) -> Result<(), EventsEnded> {
    for event in snapshot {
        let message = to_json_raw_value(&event).map_err(EventsEnded::Json)?;
        tokio::select! {
            sent = sink.send(message) => if sent.is_err() {
                return Ok(());
            },
            () = shutdown.cancelled() => return Err(EventsEnded::ShuttingDown),
        }
    }
    loop {
        let event = tokio::select! {
            event = events.next() => event,
            () = sink.closed() => return Ok(()),
            () = shutdown.cancelled() => return Err(EventsEnded::ShuttingDown),
        };
        let event = match event {
            Ok(event) => event,
            Err(RecvError::Lagged(_)) => return Err(EventsEnded::Lagged),
            Err(RecvError::Closed) => return Ok(()),
        };
        match sink.try_send(to_json_raw_value(&event).map_err(EventsEnded::Json)?) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(EventsEnded::Lagged),
            Err(TrySendError::Closed(_)) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{LineClient, TestEndpoint, serve_for_test};
    use jsonrpsee::RpcModule;
    use serde_json::{Value, json};
    use std::time::Duration;
    use tokio::sync::mpsc;

    const SUBSCRIBE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"subscribe"}"#;

    struct Daemon {
        endpoint: TestEndpoint,
        events: broadcast::Sender<String>,
        shutdown: CancellationToken,
        /// How each subscription ended.
        ended: mpsc::UnboundedReceiver<Result<(), EventsEnded>>,
    }

    /// Leaves out what starts with "-".
    struct Asked(broadcast::Receiver<String>);

    impl EventSource for Asked {
        type Event = String;

        async fn next(&mut self) -> Result<String, RecvError> {
            loop {
                let event = self.0.recv().await?;
                if !event.starts_with('-') {
                    return Ok(event);
                }
            }
        }
    }

    /// Serves a subscription: `snapshot`, then the [`Asked`] events.
    fn daemon(snapshot: Vec<String>, room: usize) -> Daemon {
        let (events, _) = broadcast::channel::<String>(room);
        let (told, ended) = mpsc::unbounded_channel();
        let shutdown = CancellationToken::new();
        let mut module = RpcModule::new(());
        let (source, stop) = (events.clone(), shutdown.clone());
        let subscribe = move |_, pending: jsonrpsee::PendingSubscriptionSink, _, _| {
            let (snapshot, events) = (snapshot.clone(), Asked(source.subscribe()));
            let (stop, told) = (stop.clone(), told.clone());
            async move {
                let mut sink = pending.accept().await?;
                match send_events(&mut sink, snapshot, events, &stop).await {
                    Ok(()) => {
                        let _ = told.send(Ok(()));
                        Ok(())
                    }
                    Err(ended) => Err(ended.into()),
                }
            }
        };
        module
            .register_subscription("subscribe", "event", "unsubscribe", subscribe)
            .unwrap();
        let (endpoint, _) = serve_for_test(module);
        Daemon {
            endpoint,
            events,
            shutdown,
            ended,
        }
    }

    impl Daemon {
        async fn subscribe(&self) -> LineClient {
            let mut client = LineClient::connect(&self.endpoint.endpoint).await;
            client.request(SUBSCRIBE).await;
            client
        }

        fn say(&self, event: &str) {
            self.events.send(event.into()).unwrap();
        }
    }

    async fn event(client: &mut LineClient) -> Value {
        client.recv_json().await["params"]["result"].take()
    }

    /// Reads until the subscription ends with an error: how many events came, and the error.
    async fn end(client: &mut LineClient) -> (usize, Value) {
        for n in 0.. {
            let mut line = client.recv_json().await;
            if line["params"].get("error").is_some() {
                return (n, line["params"]["error"].take());
            }
        }
        unreachable!()
    }

    #[tokio::test]
    async fn the_snapshot_then_the_events_asked_for() {
        let daemon = daemon(vec!["now".into()], 8);
        let mut client = daemon.subscribe().await;
        assert_eq!(event(&mut client).await, "now");
        for name in ["-other", "one", "-other", "two"] {
            daemon.say(name);
        }
        assert_eq!(event(&mut client).await, "one");
        assert_eq!(event(&mut client).await, "two");
    }

    #[tokio::test]
    async fn a_shutdown_and_a_lag_carry_their_codes() {
        let first = daemon(vec!["now".into()], 1);
        let mut client = first.subscribe().await;
        event(&mut client).await;
        first.shutdown.cancel();
        assert_eq!(
            end(&mut client).await.1,
            json!({"code": -32001, "message": "daemon is shutting down"})
        );

        let second = daemon(vec!["now".into()], 1);
        let mut client = second.subscribe().await;
        event(&mut client).await;
        // Nothing else runs between these, so the second pushes out the first.
        second.say("one");
        second.say("two");
        let (events, error) = end(&mut client).await;
        assert_eq!((events, &error["code"]), (0, &json!(-32002)));
    }

    /// The daemon has the events, but the client doesn't read them: it isn't waited for.
    #[tokio::test]
    async fn a_client_that_stops_reading_is_ended() {
        const EVENTS: usize = 2000;
        let daemon = daemon(vec!["now".into()], EVENTS);
        let mut client = daemon.subscribe().await;
        event(&mut client).await;
        for _ in 0..EVENTS {
            daemon.say(&"x".repeat(4000));
        }
        // Its error waits behind the events that fitted.
        let (events, error) = end(&mut client).await;
        assert!(events < EVENTS, "{events}");
        assert_eq!(error["code"], -32002);
    }

    /// More than every buffer on the way holds.
    #[tokio::test]
    async fn a_long_snapshot_waits_for_the_client_but_not_past_a_shutdown() {
        const LONG: usize = 2000;
        let daemon = daemon(vec!["x".repeat(4000); LONG], 1);
        let mut client = daemon.subscribe().await;
        for _ in 0..LONG {
            event(&mut client).await;
        }
        daemon.say("live");
        assert_eq!(event(&mut client).await, "live");

        let mut slow = daemon.subscribe().await;
        // Until the snapshot is stuck.
        tokio::time::sleep(Duration::from_millis(50)).await;
        daemon.shutdown.cancel();
        let (events, error) = end(&mut slow).await;
        assert!(events < LONG, "{events}");
        assert_eq!(error["code"], -32001);
    }

    #[tokio::test]
    async fn a_client_that_leaves_ends_it_without_an_event() {
        let mut daemon = daemon(vec!["now".into()], 1);
        let mut client = daemon.subscribe().await;
        event(&mut client).await;
        drop(client);
        let ended = tokio::time::timeout(Duration::from_secs(5), daemon.ended.recv()).await;
        assert!(matches!(ended, Ok(Some(Ok(())))), "{ended:?}");
    }
}
