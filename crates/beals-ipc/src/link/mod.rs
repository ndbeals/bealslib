//! A connection to the app's daemon that comes back, for a window: it connects, follows the events, sends calls, and
//! connects again after a loss, on a thread of its own.

mod call;
mod drive;
mod events;

pub use events::{Events, News};

use crate::rpc::{Answer, Client};
use beals_daemon::{CompatError, Connect, Daemon, ensure_compatible};
use call::{Call, Slot};
use jsonrpsee::core::ClientError;
use jsonrpsee::core::client::Subscription;
use serde::de::DeserializeOwned;
use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// How long the daemon may take to answer before it is asked whether it still does, and then to say so.
const PATIENCE: Duration = Duration::from_secs(5);

/// How an attempt reaches the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// Only if it runs: every attempt that nobody asked for, and "Check again".
    Connect,
    /// Start it if it isn't running: the first attempt, and "Start".
    Start,
    /// Stop it if it is running, then start it: "Restart", for an [incompatible](Down::Incompatible) one.
    Restart,
}

/// Why there is no connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Down {
    /// No daemon is running.
    NotRunning,
    /// The connection has ended: the daemon stopped or crashed, or changes that were
    /// [given up](Connector::CHANGE_LIMIT) had used it up.
    Lost,
    /// The daemon runs, but answers nothing.
    NotAnswering,
    /// It speaks this other version of the protocol.
    Incompatible {
        /// The daemon's version of it.
        daemon: String,
    },
    /// It couldn't be started or reached, and this says why.
    Failed(String),
}

impl Down {
    /// [`Down::Failed`] with the text of `error`.
    pub fn failed(error: impl fmt::Display) -> Down {
        Down::Failed(error.to_string())
    }
}

/// For an error of [`Daemon::connect`].
impl<E: fmt::Display> From<Connect<E>> for Down {
    fn from(error: Connect<E>) -> Down {
        match error {
            Connect::NotRunning => Down::NotRunning,
            Connect::Failed(e) => Down::failed(e),
        }
    }
}

/// What `answer` gives, or why there is no connection after it.
fn reached<T>(answer: Answer<T>) -> Result<T, Down> {
    match answer {
        Answer::Given(value) => Ok(value),
        Answer::Refused(e) => Err(Down::failed(e)),
        Answer::Gone => Err(Down::Lost),
        Answer::Hung => Err(Down::NotAnswering),
    }
}

/// `client`, if its daemon speaks a compatible version of `protocol`. The last step of a [`Connector::connect`].
///
/// # Errors
///
/// [`Down::Incompatible`], [`Down::NotAnswering`] when it takes longer than 5 s, or [`Down::Failed`].
pub async fn check<D: Daemon<Client = Client>>(
    daemon: &D,
    client: Client,
    protocol: &str,
) -> Result<Client, Down> {
    let info = ensure_compatible(daemon, &client, protocol);
    match tokio::time::timeout(PATIENCE, info).await {
        Ok(Ok(_)) => Ok(client),
        Ok(Err(CompatError::Incompatible { daemon, .. })) => Err(Down::Incompatible { daemon }),
        Ok(Err(e)) => Err(Down::failed(e)),
        Err(_) => Err(Down::NotAnswering),
    }
}

/// What a [`Link`] needs to know of the app's daemon. Its futures run on the link's thread: they mustn't block it.
// No `Send` bound: they stay on that thread.
#[allow(async_fn_in_trait)]
pub trait Connector {
    type Event: DeserializeOwned + Send + 'static;

    /// The most time that a [change](Link::change) may take, for a daemon in which one call can hang while the
    /// others are answered. The next one goes out then. `None`: as long as the daemon answers a ping.
    ///
    /// The daemon may still be at a change that was given up, and that takes one of the
    /// [calls that it runs at once](crate::rpc::Hooks::calls_per_connection). When none is left, the link connects
    /// anew, which ends them: [`Down::Lost`], and the next attempt follows.
    const CHANGE_LIMIT: Option<Duration> = None;

    /// Connects as `reach` says, and [`check`]s the protocol. It may be dropped when the user asks for more.
    ///
    /// With [`Reach::Connect`] it is also called during a connection, when a call has no answer for 5 s: a daemon
    /// that answers a second connection doesn't hang. That one is closed again.
    async fn connect(&self, reach: Reach) -> Result<Client, Down>;

    /// Subscribes to the events.
    async fn subscribe(&self, client: &Client) -> Result<Subscription<Self::Event>, ClientError>;

    /// The revision of the daemon's state after `event`, for [`Link::change_at_revision`].
    fn revision(event: &Self::Event) -> Option<u64> {
        let _ = event;
        None
    }
}

/// What [`Updates::next`] gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update<E> {
    /// An attempt that the user asked for, with [`Reach::Start`] or more, has begun. The very first isn't
    /// told: begin with this.
    Connecting,
    Connected,
    /// There is no connection. Told once per reason.
    Down(Down),
    /// The events begin, or begin again after some were lost: what is known is old. Follows `Connected`.
    Subscribed,
    Event(E),
}

/// Why a call has no answer.
#[derive(Debug)]
pub enum CallError {
    /// It was never sent: there was no connection.
    Offline,
    /// The connection ended first. What it asks for may have been done.
    Lost,
    /// No answer came in time. What it asks for may have been done.
    NoAnswer,
    /// The daemon's own error (`ClientError::Call`), or an answer that can't be read.
    Failed(ClientError),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallError::Offline => f.write_str("not connected to the daemon"),
            CallError::Lost => f.write_str("lost the connection to the daemon"),
            CallError::NoAnswer => f.write_str("the daemon didn't answer in time"),
            CallError::Failed(ClientError::Call(e)) => f.write_str(e.message()),
            CallError::Failed(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for CallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CallError::Failed(e) => Some(e),
            _ => None,
        }
    }
}

enum Command {
    Call(Call),
    Connect(Reach),
    Close,
}

enum Message<E> {
    Update(Update<E>),
    /// Gives a call its answer.
    Answer(Box<dyn FnOnce() + Send>),
}

/// The connection to the daemon. Cheap to clone, and usable from any thread and any executor. When every one is
/// dropped, it ends as with [`close`](Self::close).
#[derive(Clone)]
pub struct Link(UnboundedSender<Command>);

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link").finish_non_exhaustive()
    }
}

/// What a [`Link`] tells the window, in order.
pub struct Updates<E>(UnboundedReceiver<Message<E>>);

impl<E> fmt::Debug for Updates<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Updates").finish_non_exhaustive()
    }
}

impl<E> Updates<E> {
    /// The next update. `None` once the link has ended. Any executor can await it.
    ///
    /// **This also gives the calls their answers**, each after the updates that came before it. So don't
    /// await a call in the loop that calls this, but in another task: its answer would never come.
    pub async fn next(&mut self) -> Option<Update<E>> {
        loop {
            match self.0.recv().await? {
                Message::Update(update) => return Some(update),
                Message::Answer(give) => give(),
            }
        }
    }
}

impl Link {
    /// Connects from a new thread, starting the daemon if it isn't running, and keeps connecting after a loss.
    ///
    /// # Errors
    ///
    /// Fails when the thread or its tokio runtime can't be made.
    pub fn open<C: Connector + Send + 'static>(
        connector: C,
    ) -> io::Result<(Link, Updates<C::Event>)> {
        Self::open_with(connector, drive::Timing::DEFAULT)
    }

    fn open_with<C: Connector + Send + 'static>(
        connector: C,
        timing: drive::Timing,
    ) -> io::Result<(Link, Updates<C::Event>)> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (commands, received) = unbounded_channel();
        let (out, updates) = unbounded_channel();
        std::thread::Builder::new()
            .name("daemon-link".to_owned())
            .spawn(move || runtime.block_on(drive::run(connector, received, out, timing)))?;
        Ok((Link(commands), Updates(updates)))
    }

    /// Makes a call that changes something. Changes go one at a time, in the order of these calls.
    ///
    /// `call` runs on the link's thread, so it mustn't block, and a panic in it ends the link. It can make several calls: to read the
    /// state again after the change, say, so that the answer brings it along. The change is sent whether
    /// or not the future is awaited, and dropping that doesn't take it back.
    ///
    /// # Errors
    ///
    /// The future gives a [`CallError`]: at once [`CallError::Offline`] when there is no connection.
    pub fn change<T, F, Fut>(
        &self,
        call: F,
    ) -> impl Future<Output = Result<T, CallError>> + Send + use<T, F, Fut>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Client>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, ClientError>> + 'static,
    {
        self.send(true, async move |client| Ok((call(client).await?, None)))
    }

    /// [`change`](Self::change) for a daemon that numbers its states: the answer also waits for the event
    /// that brings the state to the revision that `call` gives with it, or beyond. The daemon may
    /// write the two in either order.
    ///
    /// Only for a [`Connector`] with a [`revision`](Connector::revision): without one, no answer comes
    /// before the connection ends.
    pub fn change_at_revision<T, F, Fut>(
        &self,
        call: F,
    ) -> impl Future<Output = Result<T, CallError>> + Send + use<T, F, Fut>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Client>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(T, u64), ClientError>> + 'static,
    {
        self.send(true, async move |client| {
            let (value, revision) = call(client).await?;
            Ok((value, Some(revision)))
        })
    }

    /// Makes a call that changes nothing. It goes beside the changes and other reads, and may take its time.
    ///
    /// # Errors
    ///
    /// As [`change`](Self::change).
    pub fn read<T, F, Fut>(
        &self,
        call: F,
    ) -> impl Future<Output = Result<T, CallError>> + Send + use<T, F, Fut>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Client>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, ClientError>> + 'static,
    {
        self.send(false, async move |client| Ok((call(client).await?, None)))
    }

    fn send<T, F, Fut>(
        &self,
        change: bool,
        call: F,
    ) -> impl Future<Output = Result<T, CallError>> + Send + use<T, F, Fut>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Client>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(T, Option<u64>), ClientError>> + 'static,
    {
        let (slot, answer) = Slot::new();
        let sent = self
            .0
            .send(Command::Call(Call::new(change, slot, call)))
            .is_ok();
        async move {
            if !sent {
                return Err(CallError::Offline);
            }
            // Dropped without an answer: the link ended, or its `Updates` are gone.
            answer.await.unwrap_or(Err(CallError::Lost))
        }
    }

    /// Tries to connect now, because the user asked for it. The result is told, also if it is the one that
    /// was told last. It does nothing during a connection.
    pub fn connect(&self, reach: Reach) {
        // Fails only once the link has ended.
        let _ = self.0.send(Command::Connect(reach));
    }

    /// Ends the link: at once without a connection, else when every change made before this is done. The future
    /// waits for that, and nobody has to take the [`Updates`] meanwhile. A daemon that is slow can take
    /// long, so give up on it after a while. Calls made after this get no answer or [`CallError::Offline`].
    pub fn close(&self) -> impl Future<Output = ()> + Send + use<> {
        let commands = self.0.clone();
        let _ = commands.send(Command::Close);
        async move { commands.closed().await }
    }
}

#[cfg(test)]
mod tests;
