//! The link against a made-up daemon on a real endpoint.

use super::drive::Timing;
use super::*;
use crate::rpc::{EventSource, Hooks, RpcDaemon, connect, send_events, serve};
use crate::testing::{TestEndpoint, unique_endpoint};
use crate::{CONNECT_TIMEOUT, bind_async};
use beals_instance::{App, Home, Instance};
use futures_lite::future::poll_once;
use jsonrpsee::RpcModule;
use jsonrpsee::core::client::{ClientT, SubscriptionClientT};
use jsonrpsee::core::rpc_params;
use jsonrpsee::types::ErrorObjectOwned;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, watch};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

const PROTOCOL: &str = "1.0.0";
/// Long enough that only a hang reaches it.
const LONG: Duration = Duration::from_secs(10);
const QUICK: Timing = Timing {
    retry: Duration::from_millis(20),
    patience: LONG,
    renew: Duration::from_millis(20),
};

/// A revision and what happened. "lag" ends the subscription.
type Event = (u64, String);

/// What the made-up daemon does, and what it was asked. It outlives the servers that it runs.
struct State {
    endpoint: TestEndpoint,
    runtime: Handle,
    /// The attempts, in order.
    reached: Mutex<Vec<Reach>>,
    /// The changes made, in order.
    done: Mutex<Vec<String>>,
    /// The daemon can't be started, and says so.
    broken: Mutex<Option<&'static str>>,
    protocol: Mutex<&'static str>,
    /// It answers nothing while this is true.
    hung: watch::Sender<bool>,
    events: broadcast::Sender<Event>,
    revision: AtomicU64,
    /// How many calls it runs at once for a connection.
    slots: AtomicUsize,
    server: Mutex<Option<(CancellationToken, TaskTracker)>>,
    /// Runs as an attempt is about to succeed.
    connecting: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap()
}

#[derive(Clone)]
struct Fake(Arc<State>);

impl Hooks for Fake {
    fn calls_per_connection(&self) -> usize {
        self.0.slots.load(Ordering::SeqCst)
    }
}

struct Lagging(broadcast::Receiver<Event>);

impl EventSource for Lagging {
    type Event = Event;

    async fn next(&mut self) -> Result<Event, broadcast::error::RecvError> {
        let event = self.0.recv().await?;
        match event.1.as_str() {
            "lag" => Err(broadcast::error::RecvError::Lagged(1)),
            _ => Ok(event),
        }
    }
}

impl Fake {
    fn new() -> Fake {
        Fake(Arc::new(State {
            endpoint: unique_endpoint(),
            runtime: Handle::current(),
            reached: Mutex::default(),
            done: Mutex::default(),
            broken: Mutex::default(),
            protocol: Mutex::new(PROTOCOL),
            hung: watch::Sender::new(false),
            events: broadcast::channel(16).0,
            revision: AtomicU64::new(0),
            slots: AtomicUsize::new(16),
            server: Mutex::default(),
            connecting: Mutex::default(),
        }))
    }

    async fn answers(&self) {
        let mut hung = self.0.hung.subscribe();
        hung.wait_for(|hung| !hung).await.unwrap();
    }

    fn done(&self) -> Vec<String> {
        lock(&self.0.done).clone()
    }

    fn reached(&self) -> Vec<Reach> {
        lock(&self.0.reached).clone()
    }

    /// Makes a change, and gives its revision. Its event is sent by the caller.
    fn note(&self, what: &str) -> Event {
        lock(&self.0.done).push(what.to_owned());
        let revision = self.0.revision.fetch_add(1, Ordering::SeqCst) + 1;
        (revision, what.to_owned())
    }

    fn say(&self, event: Event) {
        // Nobody may be listening.
        let _ = self.0.events.send(event);
    }

    fn start(&self) {
        let mut server = lock(&self.0.server);
        if server.is_some() {
            return;
        }
        let _runtime = self.0.runtime.enter();
        let (stop, running) = (CancellationToken::new(), TaskTracker::new());
        let listener = bind_async(&self.0.endpoint.endpoint, None).unwrap();
        let module = self.module(&stop);
        running.spawn(serve(
            listener,
            module,
            stop.clone(),
            Arc::new(self.clone()),
        ));
        running.close();
        *server = Some((stop, running));
    }

    async fn stop(&self) {
        let server = lock(&self.0.server).take();
        if let Some((stop, running)) = server {
            stop.cancel();
            running.wait().await;
        }
    }

    fn module(&self, stop: &CancellationToken) -> RpcModule<()> {
        let mut module = RpcModule::new(());
        let fake = self.clone();
        module
            .register_async_method("daemon.info", move |_, _, _| {
                let fake = fake.clone();
                async move {
                    fake.answers().await;
                    serde_json::json!({ "protocol_version": *lock(&fake.0.protocol) })
                }
            })
            .unwrap();
        // Takes `ms`, and answers `late` ms before the event goes out.
        let fake = self.clone();
        module
            .register_async_method("set", move |params, _, _| {
                let fake = fake.clone();
                async move {
                    let (what, ms, late) = params.parse::<(String, u64, u64)>()?;
                    fake.answers().await;
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    let event = fake.note(&what);
                    let revision = event.0;
                    if late == 0 {
                        fake.say(event);
                    } else {
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(late)).await;
                            fake.say(event);
                        });
                    }
                    Ok::<_, ErrorObjectOwned>(revision)
                }
            })
            .unwrap();
        module
            .register_async_method("stuck", |_, _, _| std::future::pending::<()>())
            .unwrap();
        module
            .register_method("refuse", |_, _, _| {
                Err::<(), _>(ErrorObjectOwned::owned(-32005, "no", None::<()>))
            })
            .unwrap();
        let (fake, shutdown) = (self.clone(), stop.clone());
        module
            .register_subscription(
                "subscribe",
                "event",
                "unsubscribe",
                move |_, pending, _, _| {
                    let (fake, shutdown) = (fake.clone(), shutdown.clone());
                    async move {
                        fake.answers().await;
                        let live = Lagging(fake.0.events.subscribe());
                        let mut sink = pending.accept().await?;
                        let now = (fake.0.revision.load(Ordering::SeqCst), "now".to_owned());
                        send_events(&mut sink, vec![now], live, &shutdown).await?;
                        Ok(())
                    }
                },
            )
            .unwrap();
        module
    }
}

/// `LIMIT`: [`Connector::CHANGE_LIMIT`] in ms, or 0.
struct Reacher<const LIMIT: u64>(Fake);

impl<const LIMIT: u64> Connector for Reacher<LIMIT> {
    type Event = Event;

    const CHANGE_LIMIT: Option<Duration> = match LIMIT {
        0 => None,
        ms => Some(Duration::from_millis(ms)),
    };

    async fn connect(&mut self, reach: Reach) -> Result<Client, Down> {
        lock(&self.0.0.reached).push(reach);
        if reach == Reach::Restart {
            self.0.stop().await;
            *lock(&self.0.0.protocol) = PROTOCOL;
        }
        if reach > Reach::Connect {
            if let Some(why) = *lock(&self.0.0.broken) {
                return Err(Down::failed(why));
            }
            self.0.start();
        }
        let app = App::new("beals-ipc-test", "bealsipctest", "BEALSIPCTEST");
        let home = Home::at(app, &std::env::temp_dir().join("beals-ipc-test")).unwrap();
        let daemon = RpcDaemon::at(&home, self.0.0.endpoint.endpoint.clone());
        let client = daemon.connect(&Instance::default_instance()).await?;
        check(&daemon, client, PROTOCOL).await
    }

    async fn subscribe(&self, client: &Client) -> Result<Subscription<Event>, ClientError> {
        let events = client
            .subscribe("subscribe", rpc_params![], "unsubscribe")
            .await;
        if let Some(connecting) = lock(&self.0.0.connecting).take() {
            connecting();
        }
        events
    }

    fn revision(event: &Event) -> Option<u64> {
        Some(event.0)
    }
}

struct Window {
    fake: Fake,
    link: Link,
    updates: Updates<Event>,
}

fn open_with<const LIMIT: u64>(fake: Fake, timing: Timing) -> Window {
    let (link, updates) = Link::open_with(Reacher::<LIMIT>(fake.clone()), timing).unwrap();
    Window {
        fake,
        link,
        updates,
    }
}

/// A window whose link is up, with the first updates taken.
async fn connected<const LIMIT: u64>(timing: Timing) -> Window {
    let mut window = open_with::<LIMIT>(Fake::new(), timing);
    window.expect_connected().await;
    window
}

impl Window {
    async fn next(&mut self) -> Update<Event> {
        let next = tokio::time::timeout(LONG * 2, self.updates.next()).await;
        next.expect("no update came").expect("the link ended")
    }

    async fn expect_connected(&mut self) {
        assert_eq!(self.next().await, Update::Connected);
        assert_eq!(self.next().await, Update::Subscribed);
        let now = self.next().await;
        assert!(
            matches!(&now, Update::Event((_, what)) if what == "now"),
            "{now:?}"
        );
    }

    /// Nothing is told for `ms`.
    async fn expect_quiet(&mut self, ms: u64) {
        let next = tokio::time::timeout(Duration::from_millis(ms), self.updates.next()).await;
        assert!(next.is_err(), "{next:?}");
    }

    /// Waits for `call` while the updates are taken, and gives both.
    async fn answer<T>(&mut self, call: impl Future<Output = T>) -> (T, Vec<Update<Event>>) {
        let mut call = pin!(call);
        let mut told = Vec::new();
        loop {
            tokio::select! {
                biased;
                answer = &mut call => return (answer, told),
                update = self.next() => told.push(update),
            }
        }
    }

    /// The change `what`, which takes `ms`.
    fn set(&self, what: &str, ms: u64) -> impl Future<Output = Result<u64, CallError>> + use<> {
        let what = what.to_owned();
        self.link
            .change(async move |c| c.request("set", rpc_params![what, ms, 0]).await)
    }

    fn stuck(&self) -> impl Future<Output = Result<(), CallError>> + use<> {
        self.link
            .change(async |c| c.request("stuck", rpc_params![]).await)
    }

    async fn until(&self, mut done: impl FnMut(&Fake) -> bool) {
        let wait = async {
            while !done(&self.fake) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        tokio::time::timeout(LONG, wait).await.expect("not done");
    }
}

#[tokio::test]
async fn only_the_first_and_an_asked_for_attempt_start_the_daemon() {
    let mut window = connected::<0>(QUICK).await;
    window.fake.stop().await;
    assert_eq!(window.next().await, Update::Down(Down::Lost));
    assert_eq!(window.next().await, Update::Down(Down::NotRunning));
    window.until(|fake| fake.reached().len() > 4).await;
    window.expect_quiet(50).await;
    let reached = window.fake.reached();
    assert_eq!(reached[0], Reach::Start);
    assert!(
        reached[1..].iter().all(|r| *r == Reach::Connect),
        "{reached:?}"
    );

    window.link.connect(Reach::Start);
    assert_eq!(window.next().await, Update::Connecting);
    window.expect_connected().await;
}

#[tokio::test]
async fn a_daemon_that_comes_back_is_found() {
    let mut window = connected::<0>(QUICK).await;
    window.fake.stop().await;
    assert_eq!(window.next().await, Update::Down(Down::Lost));
    window.fake.start();
    // It may have been looked for in between.
    let mut next = window.next().await;
    if next == Update::Down(Down::NotRunning) {
        next = window.next().await;
    }
    assert_eq!(next, Update::Connected);
}

/// Only the reason of a failed start stays when nothing runs any more.
#[tokio::test]
async fn that_nothing_runs_is_told_after_a_failed_attempt() {
    let mut window = connected::<0>(QUICK).await;
    window.fake.stop().await;
    assert_eq!(window.next().await, Update::Down(Down::Lost));
    // A daemon that closes the connection before it answers.
    let listener = bind_async(&window.fake.0.endpoint.endpoint, None).unwrap();
    let closes = async {
        let stream = listener.accept().await.unwrap();
        drop((stream, listener));
    };
    tokio::time::timeout(LONG, closes).await.unwrap();
    let mut told = window.next().await;
    // It may have been looked for before the listener was there.
    if told == Update::Down(Down::NotRunning) {
        told = window.next().await;
    }
    assert!(matches!(told, Update::Down(Down::Failed(_))), "{told:?}");
    assert_eq!(window.next().await, Update::Down(Down::NotRunning));
}

#[tokio::test]
async fn why_the_start_failed_is_told_once_and_again_when_asked() {
    let fake = Fake::new();
    *lock(&fake.0.broken) = Some("it broke");
    let mut window = open_with::<0>(fake, QUICK);
    let broke = Update::Down(Down::Failed("it broke".into()));
    assert_eq!(window.next().await, broke);
    // The retries find nothing running, which is no news.
    window.until(|fake| fake.reached().len() > 3).await;
    window.expect_quiet(50).await;

    window.link.connect(Reach::Start);
    assert_eq!(window.next().await, Update::Connecting);
    assert_eq!(window.next().await, broke);
    // "Check again" tells what it finds.
    window.link.connect(Reach::Connect);
    assert_eq!(window.next().await, Update::Down(Down::NotRunning));
}

#[tokio::test]
async fn calls_without_a_connection_are_refused_and_not_kept() {
    let fake = Fake::new();
    *lock(&fake.0.broken) = Some("it broke");
    let mut window = open_with::<0>(fake, QUICK);
    let early = window.set("early", 0);
    let (early, _) = window.answer(early).await;
    assert!(matches!(early, Err(CallError::Offline)), "{early:?}");
    window.fake.start();
    while window.next().await != Update::Connected {}
    let late = window.set("late", 0);
    window.answer(late).await.0.unwrap();
    assert_eq!(window.fake.done(), ["late"]);
}

/// The window still showed that there is no connection.
#[tokio::test]
async fn a_call_made_as_the_connection_comes_is_refused_too() {
    let fake = Fake::new();
    *lock(&fake.0.broken) = Some("it broke");
    let mut window = open_with::<0>(fake, QUICK);
    window.next().await;
    let (told, asked) = tokio::sync::oneshot::channel();
    let link = window.link.clone();
    *lock(&window.fake.0.connecting) = Some(Box::new(move || {
        let _ = told.send(
            link.change(async |c| c.request::<u64, _>("set", rpc_params!["late", 0, 0]).await),
        );
    }));
    window.fake.start();
    let call = window.answer(asked).await.0.unwrap();
    let refused = window.answer(call).await.0;
    assert!(matches!(refused, Err(CallError::Offline)), "{refused:?}");
}

#[tokio::test]
async fn changes_go_in_order_and_reads_beside_them() {
    let mut window = connected::<0>(QUICK).await;
    let slow = window.set("slow", 200);
    let quick = window.set("quick", 0);
    let read = window.link.read(async |c| {
        c.request::<serde_json::Value, _>("daemon.info", rpc_params![])
            .await
    });
    let (read, _) = window.answer(read).await;
    read.unwrap();
    assert!(window.fake.done().is_empty(), "the read waited");
    // The answer of the first comes first, too.
    let mut slow = pin!(slow);
    let (quick, _) = window.answer(quick).await;
    assert_eq!(quick.unwrap(), 2);
    assert_eq!(poll_once(&mut slow).await.unwrap().unwrap(), 1);
    assert_eq!(window.fake.done(), ["slow", "quick"]);
}

/// More reads than may go at once: they all get their turn, and a change doesn't wait for them.
#[tokio::test]
async fn many_reads_hold_up_no_change() {
    let mut window = connected::<0>(QUICK).await;
    let reads: Vec<_> = (0..20)
        .map(|n| {
            window.link.read(async move |c| {
                c.request::<u64, _>("set", rpc_params![format!("r{n}"), 100, 0])
                    .await
            })
        })
        .collect();
    let change = window.set("change", 0);
    window.answer(change).await.0.unwrap();
    assert_eq!(window.fake.done(), ["change"]);
    for read in reads {
        window.answer(read).await.0.unwrap();
    }
}

#[tokio::test]
async fn an_error_of_the_daemon_is_passed_on() {
    let mut window = connected::<0>(QUICK).await;
    let refused = window
        .link
        .change(async |c| c.request::<(), _>("refuse", rpc_params![]).await);
    let error = window.answer(refused).await.0.unwrap_err();
    assert!(
        matches!(&error, CallError::Failed(ClientError::Call(e)) if e.code() == -32005),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "no");
}

#[tokio::test]
async fn a_loss_is_told_before_what_fails_with_it() {
    let mut window = connected::<0>(QUICK).await;
    // Its end is what it asks for.
    let stopped = window.link.read(async |c| {
        let stopped: Result<(), _> = c.request("stuck", rpc_params![]).await;
        assert!(matches!(stopped, Err(ClientError::RestartNeeded(_))));
        Ok("stopped")
    });
    let (sent, queued) = (window.stuck(), window.set("queued", 0));
    let (mut stopped, mut sent, mut queued) = (pin!(stopped), pin!(sent), pin!(queued));
    // Until both have been sent.
    window.expect_quiet(50).await;
    window.fake.stop().await;
    assert_eq!(window.next().await, Update::Down(Down::Lost));
    assert_eq!(poll_once(&mut stopped).await.unwrap().unwrap(), "stopped");
    assert!(poll_once(&mut sent).await.is_none());
    assert!(poll_once(&mut queued).await.is_none());
    window.next().await;
    assert!(matches!(
        poll_once(&mut sent).await,
        Some(Err(CallError::Lost))
    ));
    assert!(matches!(
        poll_once(&mut queued).await,
        Some(Err(CallError::Offline))
    ));
    assert!(window.fake.done().is_empty());
}

#[tokio::test]
async fn events_that_the_daemon_ends_are_asked_for_again() {
    let mut window = connected::<0>(QUICK).await;
    for _ in 0..2 {
        window.fake.say((0, "lag".into()));
        assert_eq!(window.next().await, Update::Subscribed);
        assert_eq!(window.next().await, Update::Event((0, "now".into())));
    }
    window.fake.say((7, "more".into()));
    assert_eq!(window.next().await, Update::Event((7, "more".into())));
}

#[tokio::test]
async fn a_daemon_that_answers_nothing_is_noticed() {
    let timing = Timing {
        patience: Duration::from_millis(100),
        ..QUICK
    };
    let mut window = connected::<0>(timing).await;
    window.fake.0.hung.send_replace(true);
    let (sent, queued) = (window.set("sent", 0), window.set("queued", 0));
    assert_eq!(window.next().await, Update::Down(Down::NotAnswering));
    window.fake.0.hung.send_replace(false);
    window.expect_connected().await;
    assert!(matches!(sent.await, Err(CallError::NoAnswer)));
    assert!(matches!(queued.await, Err(CallError::Offline)));

    // Killing it is the way out of a hang.
    window.fake.0.hung.send_replace(true);
    let _sent = window.set("sent", 0);
    assert_eq!(window.next().await, Update::Down(Down::NotAnswering));
    window.fake.stop().await;
    assert_eq!(window.next().await, Update::Down(Down::NotRunning));
}

/// Nothing else would tell: no call waits for an answer.
#[tokio::test]
async fn a_renewed_subscription_without_an_answer_is_noticed() {
    let timing = Timing {
        patience: Duration::from_millis(100),
        ..QUICK
    };
    let mut window = connected::<0>(timing).await;
    window.fake.0.hung.send_replace(true);
    window.fake.say((0, "lag".into()));
    assert_eq!(window.next().await, Update::Down(Down::NotAnswering));
    window.fake.0.hung.send_replace(false);
    window.expect_connected().await;
}

#[tokio::test]
async fn a_slow_call_is_waited_for_while_the_daemon_answers() {
    let timing = Timing {
        patience: Duration::from_millis(300),
        ..QUICK
    };
    let mut window = connected::<0>(timing).await;
    let slow = window.set("slow", 1000);
    let (slow, told) = window.answer(slow).await;
    assert_eq!(slow.unwrap(), 1);
    // Its event may come before the answer or after it.
    assert!(
        told.iter().all(|u| matches!(u, Update::Event(_))),
        "{told:?}"
    );
}

#[tokio::test]
async fn a_change_that_takes_too_long_lets_the_next_one_go() {
    let mut window = connected::<200>(QUICK).await;
    let (stuck, next) = (window.stuck(), window.set("next", 0));
    let (stuck, told) = window.answer(stuck).await;
    assert!(matches!(stuck, Err(CallError::NoAnswer)), "{stuck:?}");
    assert_eq!(told, []);
    window.answer(next).await.0.unwrap();
    assert_eq!(window.fake.done(), ["next"]);
}

/// One that was given up counts only until the daemon has answered it: then a slow read, and not that change,
/// keeps the ping waiting.
#[tokio::test]
async fn a_change_that_was_given_up_but_ended_is_forgotten() {
    let timing = Timing {
        patience: Duration::from_millis(200),
        ..QUICK
    };
    for (ends, down) in [(true, Down::NotAnswering), (false, Down::Lost)] {
        let fake = Fake::new();
        fake.0.slots.store(2, Ordering::SeqCst);
        let mut window = open_with::<50>(fake, timing);
        window.expect_connected().await;
        let change = match ends {
            true => window.answer(window.set("late", 100)).await.0.map(drop),
            false => window.answer(window.stuck()).await.0,
        };
        assert!(matches!(change, Err(CallError::NoAnswer)), "{change:?}");
        if ends {
            window.until(|fake| fake.done() == ["late"]).await;
        }
        let read = || {
            window
                .link
                .read(async |c| c.request::<(), _>("stuck", rpc_params![]).await)
        };
        let _reads = (read(), read());
        let told = loop {
            match window.next().await {
                Update::Down(told) => break told,
                _ => continue,
            }
        };
        assert_eq!(told, down);
    }
}

/// The attempt that follows says so.
#[tokio::test]
async fn a_daemon_that_hangs_with_a_change_given_up_is_noticed() {
    let timing = Timing {
        patience: Duration::from_millis(100),
        ..QUICK
    };
    let mut window = connected::<50>(timing).await;
    window.fake.0.hung.send_replace(true);
    let change = window.set("sent", 0);
    let (change, _) = window.answer(change).await;
    assert!(matches!(change, Err(CallError::NoAnswer)), "{change:?}");
    assert_eq!(window.next().await, Update::Down(Down::Lost));
    // [`check`] waits for 5 s.
    assert_eq!(window.next().await, Update::Down(Down::NotAnswering));
}

/// The daemon is still at them, but it doesn't look hung, and the changes get through again.
#[tokio::test]
async fn changes_that_were_given_up_free_their_slots() {
    let timing = Timing {
        patience: Duration::from_millis(100),
        ..QUICK
    };
    let mut window = connected::<50>(timing).await;
    for _ in 0..16 {
        let stuck = window.stuck();
        let (stuck, told) = window.answer(stuck).await;
        assert!(matches!(stuck, Err(CallError::NoAnswer)), "{stuck:?}");
        assert_eq!(told, []);
    }
    let mut told = Vec::new();
    let again = async {
        loop {
            let next = window.set("next", 0);
            let (next, more) = window.answer(next).await;
            told.extend(more);
            if next.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(LONG, again)
        .await
        .expect("no change got through");
    let downs: Vec<_> = told
        .iter()
        .filter(|u| matches!(u, Update::Down(_)))
        .collect();
    assert_eq!(downs, [&Update::Down(Down::Lost)]);
}

/// The daemon answers before it sends the event.
#[tokio::test]
async fn an_answer_waits_for_the_event_with_its_revision() {
    let mut window = connected::<0>(QUICK).await;
    let change = window.link.change_at_revision(async |c| {
        let revision = c.request("set", rpc_params!["it", 0, 100]).await?;
        Ok(("done", revision))
    });
    let (answer, told) = window.answer(change).await;
    assert_eq!(answer.unwrap(), "done");
    assert_eq!(told, [Update::Event((1, "it".into()))]);

    // A snapshot brings it just as well.
    let change = window.link.change_at_revision(async |c| {
        let revision = c.request("set", rpc_params!["it", 0, 10_000]).await?;
        Ok(((), revision))
    });
    window.until(|fake| fake.done().len() == 2).await;
    window.fake.say((0, "lag".into()));
    let (answer, told) = window.answer(change).await;
    answer.unwrap();
    assert_eq!(told, [Update::Subscribed, Update::Event((2, "now".into()))]);

    // Nor is it waited for once it can't come.
    let change = window.link.change_at_revision(async |c| {
        let revision = c.request("set", rpc_params!["it", 0, 10_000]).await?;
        Ok(((), revision))
    });
    window.until(|fake| fake.done().len() == 3).await;
    window.fake.stop().await;
    let (answer, _) = window.answer(change).await;
    assert!(matches!(answer, Err(CallError::Lost)), "{answer:?}");
}

#[tokio::test]
async fn closing_waits_for_the_last_changes() {
    for close in [true, false] {
        let window = connected::<0>(QUICK).await;
        let _slow_read = window
            .link
            .read(async |c| c.request::<(), _>("stuck", rpc_params![]).await);
        for n in 0..3 {
            drop(window.set(&n.to_string(), 20));
        }
        if close {
            // Nobody takes the updates any more.
            tokio::time::timeout(LONG, window.link.close())
                .await
                .expect("closed");
            assert_eq!(window.fake.done(), ["0", "1", "2"]);
            let late = window.set("late", 0).await;
            assert!(matches!(late, Err(CallError::Offline)), "{late:?}");
        } else {
            let Window {
                fake,
                link,
                mut updates,
            } = window;
            drop(link);
            while updates.next().await.is_some() {}
            assert_eq!(fake.done(), ["0", "1", "2"]);
        }
    }
}

#[tokio::test]
async fn closing_without_a_connection_is_quick() {
    let fake = Fake::new();
    *lock(&fake.0.broken) = Some("it broke");
    let window = open_with::<0>(fake, QUICK);
    let closed = tokio::time::timeout(LONG, window.link.close()).await;
    closed.expect("closed");
}

#[tokio::test]
async fn an_incompatible_daemon_is_told_once_and_can_be_restarted() {
    let fake = Fake::new();
    *lock(&fake.0.protocol) = "9.0.0";
    let mut window = open_with::<0>(fake, QUICK);
    let old = Down::Incompatible {
        daemon: "9.0.0".into(),
    };
    assert_eq!(window.next().await, Update::Down(old));
    window.until(|fake| fake.reached().len() > 3).await;
    window.expect_quiet(50).await;
    window.link.connect(Reach::Restart);
    assert_eq!(window.next().await, Update::Connecting);
    window.expect_connected().await;
}

/// Events on their own, as a tray uses them.
#[tokio::test]
async fn events_without_a_link() {
    let fake = Fake::new();
    fake.start();
    let client = connect(&fake.0.endpoint.endpoint, CONNECT_TIMEOUT, None)
        .await
        .unwrap();
    let subscribe = || client.subscribe::<Event, _>("subscribe", rpc_params![], "unsubscribe");
    let mut events = Events::new(&client, subscribe).await.unwrap();
    assert_eq!(events.next().await, Some(News::Subscribed));
    assert_eq!(events.next().await, Some(News::Event((0, "now".into()))));
    fake.stop().await;
    assert_eq!(events.next().await, None);
}

/// A loop beside it that drops `next` again and again doesn't push the limit back.
#[tokio::test]
async fn events_without_a_link_have_a_limit_too() {
    let fake = Fake::new();
    fake.start();
    let client = connect(&fake.0.endpoint.endpoint, CONNECT_TIMEOUT, None)
        .await
        .unwrap();
    let subscribe = || client.subscribe::<Event, _>("subscribe", rpc_params![], "unsubscribe");
    let mut events = Events::new(&client, subscribe).await.unwrap();
    (events.pause, events.patience) = (QUICK.renew, Duration::from_millis(100));
    events.next().await.unwrap();
    events.next().await.unwrap();
    fake.0.hung.send_replace(true);
    fake.say((0, "lag".into()));
    let ended = async {
        loop {
            let next = tokio::time::timeout(Duration::from_millis(30), events.next()).await;
            if let Ok(next) = next {
                return next;
            }
        }
    };
    let ended = tokio::time::timeout(Duration::from_secs(2), ended).await;
    assert_eq!(ended.expect("no end within 2 s"), None);
}
