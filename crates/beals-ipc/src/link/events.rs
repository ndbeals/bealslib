//! A subscription that is made again when the daemon ends it.

use crate::rpc::Client;
use jsonrpsee::core::ClientError;
use jsonrpsee::core::client::Subscription;
use serde::de::DeserializeOwned;
use std::time::Duration;
use tokio::time::Instant;

/// The least time between two subscriptions, for a daemon that ends each at once.
pub(super) const RENEW: Duration = Duration::from_secs(1);

/// What [`Events::next`] gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News<E> {
    /// There is a new subscription, the first one or another: events may be missing before it, so what is
    /// known is old. Its snapshot, if the daemon sends one, follows.
    Subscribed,
    Event(E),
}

/// The events of one connection. When the daemon ends the subscription, because this client fell behind, it
/// subscribes again.
///
/// For a program with a loop of its own around a client, such as a tray with a
/// [`Supervisor`](beals_daemon::Supervisor). A [`Link`](super::Link) does this by itself.
pub struct Events<'c, E, S> {
    client: &'c Client,
    subscribe: S,
    events: Subscription<E>,
    /// Whether [`News::Subscribed`] is still to be told.
    fresh: bool,
    since: Instant,
    pub(super) pause: Duration,
}

impl<'c, E, S, F> Events<'c, E, S>
where
    E: DeserializeOwned,
    S: FnMut() -> F,
    F: Future<Output = Result<Subscription<E>, ClientError>>,
{
    /// `subscribe` makes a subscription on `client`: `|| client.subscribe_events(topics.clone())`.
    ///
    /// # Errors
    ///
    /// The error of the first `subscribe`.
    pub async fn new(client: &'c Client, mut subscribe: S) -> Result<Self, ClientError> {
        let events = subscribe().await?;
        Ok(Self::over(client, subscribe, events))
    }

    pub(super) fn over(client: &'c Client, subscribe: S, events: Subscription<E>) -> Self {
        Events {
            client,
            subscribe,
            events,
            fresh: true,
            since: Instant::now(),
            pause: RENEW,
        }
    }

    /// The next event. `None`: the connection is gone, or the daemon doesn't take a new subscription.
    ///
    /// An event that this build can't read is left out, with a warning in the log. Dropping the future
    /// loses no event.
    pub async fn next(&mut self) -> Option<News<E>> {
        loop {
            if std::mem::take(&mut self.fresh) {
                return Some(News::Subscribed);
            }
            match self.events.next().await {
                Some(Ok(event)) => return Some(News::Event(event)),
                Some(Err(error)) => {
                    tracing::warn!(%error, "left out an event that this program can't read");
                    continue;
                }
                None if !self.client.is_connected() => return None,
                None => {}
            }
            tracing::debug!("the daemon ended the events; subscribing again");
            tokio::select! {
                () = tokio::time::sleep_until(self.since + self.pause) => {}
                _ = self.client.on_disconnect() => return None,
            }
            match (self.subscribe)().await {
                Ok(events) => {
                    self.events = events;
                    self.since = Instant::now();
                    self.fresh = true;
                }
                Err(error) => {
                    if self.client.is_connected() {
                        tracing::warn!(%error, "could not subscribe again");
                    }
                    return None;
                }
            }
        }
    }
}
