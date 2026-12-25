//! The loop behind a [`Link`](super::Link).

use super::call::{Call, Ended, Fail, How, Running};
use super::events::RENEW;
use super::{
    CallError, Command, Connector, Down, Events, Message, News, PATIENCE, Reach, Update, reached,
};
use crate::rpc::{Answer, Client, INFO_METHOD};
use jsonrpsee::core::client::{ClientT, Subscription};
use jsonrpsee::core::rpc_params;
use serde::de::IgnoredAny;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::{pending, poll_fn};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::time::{Instant, sleep_until, timeout_at};

/// How many reads are under way at once, so that many of them don't hold up the changes for long.
const READS: usize = 8;

/// How long calls may take to notice that the connection has ended. Each should at once.
const PART: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
pub(super) struct Timing {
    /// From a loss, or a failed attempt, to the next attempt.
    pub(super) retry: Duration,
    /// See [`PATIENCE`].
    pub(super) patience: Duration,
    /// See [`RENEW`].
    pub(super) renew: Duration,
}

impl Timing {
    pub(super) const DEFAULT: Timing = Timing {
        retry: Duration::from_secs(1),
        patience: PATIENCE,
        renew: RENEW,
    };
}

/// The window's end. Sending fails only once that is gone, and then the commands end too.
struct Out<E>(UnboundedSender<Message<E>>);

impl<E> Out<E> {
    fn tell(&self, update: Update<E>) {
        let _ = self.0.send(Message::Update(update));
    }

    fn answer(&self, give: Box<dyn FnOnce() + Send>) {
        let _ = self.0.send(Message::Answer(give));
    }

    fn fail(&self, slot: Arc<dyn Fail>, error: CallError) {
        self.answer(Box::new(move || slot.fail(error)));
    }
}

/// What a command means while there is no connection.
enum Offline {
    /// A call: it was refused.
    Refused,
    Attempt(Reach),
    Close,
}

fn offline<E>(command: Option<Command>, out: &Out<E>) -> Offline {
    match command {
        Some(Command::Call(call)) => {
            out.fail(call.slot, CallError::Offline);
            Offline::Refused
        }
        Some(Command::Connect(reach)) => Offline::Attempt(reach),
        Some(Command::Close) | None => Offline::Close,
    }
}

/// Whether a background attempt's failure is worth telling after `shown`, which came of the attempt `Reach`.
fn is_news(shown: Option<&(Down, Reach)>, down: &Down) -> bool {
    match (shown, down) {
        // Why the start failed says more than that nothing runs now.
        (Some((Down::Failed(_), reach)), Down::NotRunning) => *reach == Reach::Connect,
        // One reason is enough. After `NotAnswering` it still runs, as far as anyone knows.
        (Some((Down::Failed(_) | Down::NotAnswering, _)), Down::Failed(_)) => false,
        (shown, down) => shown.is_none_or(|(shown, _)| shown != down),
    }
}

pub(super) async fn run<C: Connector>(
    connector: C,
    mut commands: UnboundedReceiver<Command>,
    out: UnboundedSender<Message<C::Event>>,
    timing: Timing,
) {
    let out = Out(out);
    let mut reach = Reach::Start;
    // Whether the attempt's failure is told in any case: the first one, or one that the user asked for.
    let mut asked = true;
    let mut shown = None;
    loop {
        let opened = {
            let mut attempt = pin!(open(&connector, reach, timing.patience));
            loop {
                tokio::select! {
                    opened = &mut attempt => break Some(opened),
                    command = commands.recv() => match offline(command, &out) {
                        Offline::Refused => {}
                        Offline::Close => return,
                        Offline::Attempt(wanted) => {
                            asked = true;
                            if wanted > reach {
                                reach = wanted;
                                break None;
                            }
                        }
                    }
                }
            }
        };
        let down = match opened {
            // The user asked for more than this attempt does.
            None => {
                out.tell(Update::Connecting);
                continue;
            }
            Some(Ok((client, events))) => {
                // Asked of a daemon that wasn't there: never sent on.
                while let Ok(command) = commands.try_recv() {
                    if let Offline::Close = offline(Some(command), &out) {
                        return;
                    }
                }
                tracing::info!("connected to the daemon");
                out.tell(Update::Connected);
                let link = (client, events);
                match serve(&connector, link, &mut commands, &out, timing).await {
                    End::Closed => return,
                    // Nothing was started to get here.
                    End::Down(down, None) => (down, Reach::Connect),
                    End::Down(_, Some(wanted)) => {
                        (reach, asked) = (wanted, true);
                        if reach > Reach::Connect {
                            out.tell(Update::Connecting);
                        }
                        continue;
                    }
                }
            }
            Some(Err(down)) => {
                if asked || is_news(shown.as_ref(), &down) {
                    tracing::info!(?down, "not connected to the daemon");
                    out.tell(Update::Down(down.clone()));
                    (down, reach)
                } else {
                    tracing::debug!(?down, "still not connected to the daemon");
                    shown.unwrap_or((down, reach))
                }
            }
        };
        shown = Some(down);
        // One deadline per wait: calls that come in don't push it back.
        let next = Instant::now() + timing.retry;
        (reach, asked) = loop {
            tokio::select! {
                () = sleep_until(next) => break (Reach::Connect, false),
                command = commands.recv() => match offline(command, &out) {
                    Offline::Refused => {}
                    Offline::Close => return,
                    Offline::Attempt(wanted) => {
                        if wanted > Reach::Connect {
                            out.tell(Update::Connecting);
                        }
                        break (wanted, true);
                    }
                }
            }
        };
    }
}

async fn open<C: Connector>(
    connector: &C,
    reach: Reach,
    patience: Duration,
) -> Result<(Client, Subscription<C::Event>), Down> {
    let client = connector.connect(reach).await?;
    let deadline = Instant::now() + patience;
    let events = Answer::by(&client, deadline, connector.subscribe(&client)).await;
    Ok((client, reached(events)?))
}

/// Why a connection was given up.
enum End {
    /// The link was closed, and what it had to do is done.
    Closed,
    /// Told already. The user asked for this attempt as the connection went.
    Down(Down, Option<Reach>),
}

struct Started {
    change: bool,
    /// When it is given up.
    limit: Option<Instant>,
    slot: Arc<dyn Fail>,
    call: Running,
}

/// The first of `calls` to end, which leaves them. Dropping the future stops none of them.
async fn next_ended(calls: &mut Vec<Started>) -> Ended {
    poll_fn(|cx| {
        for ix in 0..calls.len() {
            if let Poll::Ready(ended) = calls[ix].call.as_mut().poll(cx) {
                drop(calls.swap_remove(ix));
                return Poll::Ready(ended);
            }
        }
        Poll::Pending
    })
    .await
}

/// Holds an answer until the event with its revision was told.
#[derive(Default)]
struct Held {
    /// The revision of the latest event.
    reached: Option<u64>,
    waiting: Vec<(u64, Ended)>,
}

impl Held {
    fn answer<E>(&mut self, ended: Ended, out: &Out<E>) {
        match ended.revision {
            Some(revision) if Some(revision) > self.reached => self.waiting.push((revision, ended)),
            _ => out.answer(ended.give),
        }
    }

    fn reached<E>(&mut self, revision: u64, out: &Out<E>) {
        self.reached = self.reached.max(Some(revision));
        for (_, ended) in self.waiting.extract_if(.., |(at, _)| *at <= revision) {
            out.answer(ended.give);
        }
    }
}

/// Where a ping was answered.
enum Pong {
    /// On the link's own connection.
    Here,
    /// Only on a new one: the calls under way hold this one up.
    Elsewhere,
    Nowhere,
}

/// Asks the daemon whether it still answers. How many calls it runs at once for a connection is its own choice, and
/// slow ones may take them all. So it is asked on a second connection as well.
async fn ping<C: Connector>(connector: &C, client: Arc<Client>, patience: Duration) -> Pong {
    let end = Instant::now() + patience;
    let here = client.request::<IgnoredAny, _>(INFO_METHOD, rpc_params![]);
    let elsewhere = async {
        let other = timeout_at(end, connector.connect(Reach::Connect)).await;
        // Not before the time is up for the other.
        sleep_until(end).await;
        matches!(other, Ok(Ok(_)))
    };
    tokio::select! {
        // An error is an answer too. A lost connection is noticed by the events.
        Ok(_) = timeout_at(end, here) => Pong::Here,
        answered = elsewhere => match answered {
            true => Pong::Elsewhere,
            false => Pong::Nowhere,
        },
    }
}

/// Notices that the daemon answers nothing.
struct Watch<'a> {
    patience: Duration,
    /// Since when an answer is overdue: from the first call, or the last answer.
    waiting: Option<Instant>,
    ping: Option<Pin<Box<dyn Future<Output = Pong> + 'a>>>,
    /// The daemon may still be at a call that nobody waits for.
    gave_up: bool,
}

impl<'a> Watch<'a> {
    /// An answer came, and calls are still under way or not.
    fn answered(&mut self, busy: bool) {
        self.ping = None;
        self.waiting = busy.then(Instant::now);
    }

    /// Ends when the daemon hasn't answered a call and then a ping, or when this connection is used up. `busy`:
    /// whether calls are under way. Dropping it forgets nothing.
    async fn hung<C: Connector>(
        &mut self,
        connector: &'a C,
        client: &Arc<Client>,
        busy: bool,
    ) -> Down {
        loop {
            if let Some(ping) = &mut self.ping {
                match ping.await {
                    Pong::Nowhere => return Down::NotAnswering,
                    // The calls that were given up may never end. A new connection is rid of them.
                    Pong::Elsewhere if self.gave_up => return Down::Lost,
                    Pong::Here | Pong::Elsewhere => self.answered(busy),
                }
            } else if let Some(since) = self.waiting {
                sleep_until(since + self.patience).await;
                let ping = ping(connector, client.clone(), self.patience);
                self.ping = Some(Box::pin(ping));
            } else {
                pending::<()>().await;
            }
        }
    }
}

async fn serve<C: Connector>(
    connector: &C,
    (client, events): (Client, Subscription<C::Event>),
    commands: &mut UnboundedReceiver<Command>,
    out: &Out<C::Event>,
    timing: Timing,
) -> End {
    let client = Arc::new(client);
    let held = RefCell::new(Held::default());
    let mut events = Events::over(&client, || connector.subscribe(&client), events);
    events.pause = timing.renew;
    events.patience = timing.patience;
    // Ends with the connection, and says why.
    let mut feed = pin!(async {
        loop {
            let news = match events.news().await {
                Ok(news) => news,
                Err(down) => return down,
            };
            match news {
                News::Subscribed => {
                    // The snapshot that follows says where it stands.
                    held.borrow_mut().reached = None;
                    out.tell(Update::Subscribed);
                }
                News::Event(event) => {
                    let revision = C::revision(&event);
                    out.tell(Update::Event(event));
                    if let Some(revision) = revision {
                        held.borrow_mut().reached(revision, out);
                    }
                }
            }
        }
    });
    let (mut changes, mut reads) = (VecDeque::new(), VecDeque::new());
    let mut calls: Vec<Started> = Vec::new();
    let mut watch = Watch {
        patience: timing.patience,
        waiting: None,
        ping: None,
        gave_up: false,
    };
    let mut closing = false;
    // What the user asked for as the connection went, and a call that noticed that.
    let (mut wanted, mut cut) = (None, None);
    let down = loop {
        let changing = calls.iter().filter(|call| call.change).count();
        let mut start = Vec::new();
        if changing == 0 {
            start.extend(changes.pop_front());
        }
        let room = READS.saturating_sub(calls.len() - changing);
        start.extend(reads.drain(..room.min(reads.len())));
        for call in start {
            let Call {
                change,
                slot,
                start,
            } = call;
            calls.push(Started {
                change,
                limit: C::CHANGE_LIMIT
                    .filter(|_| change)
                    .map(|limit| Instant::now() + limit),
                slot,
                call: start(client.clone()),
            });
            watch.waiting.get_or_insert_with(Instant::now);
        }
        let changing = calls.iter().any(|call| call.change);
        if closing && !changing {
            return End::Closed;
        }
        let (busy, limit) = (!calls.is_empty(), calls.iter().find_map(|call| call.limit));
        tokio::select! {
            // The events first: an answer read after an event is told after it.
            biased;
            down = &mut feed => break down,
            ended = next_ended(&mut calls), if busy => {
                match ended.how {
                    How::Answered => watch.answered(!calls.is_empty()),
                    How::Unanswered => watch.gave_up = true,
                    How::Cut => {
                        cut = Some(ended);
                        break Down::Lost;
                    }
                }
                held.borrow_mut().answer(ended, out);
            }
            command = commands.recv(), if !closing => match command {
                Some(Command::Call(call)) if call.change => changes.push_back(call),
                Some(Command::Call(call)) => reads.push_back(call),
                Some(Command::Connect(reach)) if !client.is_connected() => {
                    wanted = Some(reach);
                    break Down::Lost;
                }
                Some(Command::Connect(_)) => {}
                Some(Command::Close) | None => closing = true,
            },
            () = async { sleep_until(limit.expect("checked")).await }, if limit.is_some() => {
                let late = calls.iter().position(|call| call.limit == limit);
                if let Some(late) = late {
                    watch.gave_up = true;
                    out.fail(calls.swap_remove(late).slot, CallError::NoAnswer);
                }
            }
            down = watch.hung(connector, &client, busy) => break down,
        }
    };

    // Without a connection each call ends at once. One that asked the daemon to stop has done it, and that
    // is told before the loss.
    let mut failed: Vec<Arc<dyn Fail>> = cut.into_iter().map(|cut: Ended| cut.slot).collect();
    if down == Down::Lost {
        let deadline = Instant::now() + PART;
        while !calls.is_empty()
            && let Ok(ended) = timeout_at(deadline, next_ended(&mut calls)).await
        {
            match ended.how {
                How::Cut => failed.push(ended.slot),
                _ => held.borrow_mut().answer(ended, out),
            }
        }
    }
    tracing::info!(?down, "no longer connected to the daemon");
    out.tell(Update::Down(down.clone()));
    // What it did can't be shown any more: the events that say so won't come.
    let held = std::mem::take(&mut held.borrow_mut().waiting);
    failed.extend(held.into_iter().map(|(_, ended)| ended.slot));
    failed.extend(calls.drain(..).map(|call| call.slot));
    for slot in failed {
        let error = match down {
            Down::NotAnswering => CallError::NoAnswer,
            _ => CallError::Lost,
        };
        out.fail(slot, error);
    }
    for call in changes.into_iter().chain(reads) {
        out.fail(call.slot, CallError::Offline);
    }
    match closing {
        true => End::Closed,
        false => End::Down(down, wanted),
    }
}
