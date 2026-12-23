//! Session events from logind (systemd's, or elogind) on the system bus.
//!
//! Each watch has a thread and a connection of its own, so that a callback holds up only itself. It runs
//! outside `zbus::block_on`: with zbus's `tokio` feature, which any crate in the app can turn on, all calls of
//! that share one runtime.

use std::cell::Cell;
use std::future::poll_fn;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::task::{Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use futures_lite::future::or;
use futures_lite::stream::{Boxed, StreamExt, or as either};
use zbus::connection::Builder;
use zbus::{OwnedFd, OwnedObjectPath};

use crate::backend::{Failed, SESSION};
use crate::watch::guarded;
use crate::{
    ENDING_HOLD_LIMIT, EventKind, Hold, SLEEP_HOLD_LIMIT, SessionEvent, Unsupported, Watch,
};

const NAME: &str = "logind";

/// How long a call waits for a bus or a logind that doesn't answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(1);

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    async fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;
    async fn get_session(&self, id: &str) -> zbus::Result<OwnedObjectPath>;
    #[zbus(property)]
    fn preparing_for_sleep(&self) -> zbus::Result<bool>;
    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool);
    #[zbus(signal)]
    fn prepare_for_shutdown(&self, start: bool);
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;
}

/// What logind tells of.
#[derive(Clone, Copy)]
enum Signal {
    Locked(bool),
    /// About to sleep, or awake again.
    Sleep(bool),
    /// About to shut down or restart, or not after all.
    Shutdown(bool),
}

/// The drop of the `Watch`, for its thread to wait on.
#[derive(Default)]
struct Stop(Mutex<(bool, Option<Waker>)>);

impl Stop {
    fn set(&self) {
        let waker = {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            state.0 = true;
            state.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    fn is_set(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    /// Runs `work` on this thread; `None` if the stop came first.
    fn or<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let stopped = poll_fn(|cx| {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if state.0 {
                return Poll::Ready(None);
            }
            state.1 = Some(cx.waker().clone());
            Poll::Pending
        });
        zbus::block_on(or(stopped, async { Some(work.await) }))
    }
}

struct Logind {
    connection: zbus::Connection,
    manager: ManagerProxy<'static>,
    /// `None` if this process has no session, so no lock either.
    session: Option<SessionProxy<'static>>,
    signals: Boxed<Signal>,
    /// The last lock state told, or read at the start.
    locked: bool,
    /// While these are open, logind waits before it sleeps or shuts down.
    sleep_lock: Option<OwnedFd>,
    shutdown_lock: Option<OwnedFd>,
}

impl Logind {
    async fn open(bus: Builder<'_>) -> zbus::Result<Logind> {
        let connection = bus.method_timeout(ANSWER_LIMIT).build().await?;
        let manager = ManagerProxy::new(&connection).await?;
        // Whether there is a logind at all.
        manager.preparing_for_sleep().await?;
        let sleep = manager.receive_prepare_for_sleep().await?;
        let shutdown = manager.receive_prepare_for_shutdown().await?;
        let mut signals = either(
            sleep.filter_map(|signal| Some(Signal::Sleep(signal.args().ok()?.start))),
            shutdown.filter_map(|signal| Some(Signal::Shutdown(signal.args().ok()?.start))),
        )
        .boxed();
        let session = this_session(&connection, &manager).await;
        let mut locked = false;
        if let Some((session, now)) = &session {
            locked = *now;
            let changes = session.receive_locked_hint_changed().await;
            let changes = changes.then(async |change| change.get().await.ok());
            signals = either(signals, changes.filter_map(|now| now.map(Signal::Locked))).boxed();
        }
        Ok(Logind {
            sleep_lock: lock(&manager, "sleep").await,
            shutdown_lock: lock(&manager, "shutdown").await,
            session: session.map(|(session, _)| session),
            connection,
            manager,
            signals,
            locked,
        })
    }

    /// `None` once the bus is gone.
    async fn next(&mut self) -> Option<Signal> {
        or(self.signals.next(), async {
            self.connection.closed().await;
            None
        })
        .await
    }

    fn handle(&mut self, signal: Signal, stop: &Stop, on: &mut impl FnMut(SessionEvent)) {
        let mut send = |event| {
            if !stop.is_set() {
                on(event);
            }
        };
        match signal {
            Signal::Locked(now) => {
                if std::mem::replace(&mut self.locked, now) != now {
                    send(SessionEvent::Locked(now));
                }
            }
            Signal::Sleep(true) => {
                hold(send, SessionEvent::Sleeping, SLEEP_HOLD_LIMIT);
                self.sleep_lock = None;
            }
            Signal::Sleep(false) => {
                // Before the app's code, which may take until the next sleep.
                self.sleep_lock = stop.or(lock(&self.manager, "sleep")).flatten();
                send(SessionEvent::Woke);
                if let Some(session) = &self.session {
                    if let Some(Ok(now)) = stop.or(session.locked_hint()) {
                        self.locked = now;
                    }
                    send(SessionEvent::Locked(self.locked));
                }
            }
            Signal::Shutdown(true) => {
                hold(send, SessionEvent::Ending, ENDING_HOLD_LIMIT);
                self.shutdown_lock = None;
            }
            Signal::Shutdown(false) => {
                self.shutdown_lock = stop.or(lock(&self.manager, "shutdown")).flatten();
            }
        }
    }
}

/// The session this process is in, or else the user's graphical one: a desktop starts its apps as
/// services of the user, outside any session. With it, whether it is locked.
async fn this_session(
    connection: &zbus::Connection,
    manager: &ManagerProxy<'_>,
) -> Option<(SessionProxy<'static>, bool)> {
    let path = manager.get_session("auto").await.ok()?;
    let session = SessionProxy::builder(connection).path(path).build().await;
    let session = session.ok()?;
    // Not the signals `Lock` and `Unlock`: they ask for it, and a lock screen needn't follow.
    let locked = session.locked_hint().await.ok()?;
    Some((session, locked))
}

/// Has logind wait before `what`. `None` if it refuses: the signals still come, but nothing waits.
async fn lock(manager: &ManagerProxy<'_>, what: &str) -> Option<OwnedFd> {
    let who = std::env::current_exe().ok();
    let who = who.as_deref().and_then(|exe| exe.file_name()?.to_str());
    let why = "finishing its work";
    let lock = manager.inhibit(what, who.unwrap_or("an app"), why, "delay");
    lock.await.ok()
}

/// Sends `make`'s event with a new hold and waits until the app drops it, or until `limit` has passed since
/// the event was sent.
fn hold(mut send: impl FnMut(SessionEvent), make: fn(Hold) -> SessionEvent, limit: Duration) {
    let started = Instant::now();
    let (hold, release) = Hold::new();
    send(make(hold));
    release.wait(limit.saturating_sub(started.elapsed()));
}

fn start(
    bus: Builder<'static>,
    mut on: impl FnMut(SessionEvent) + Send + 'static,
) -> Result<Watch, Failed> {
    let stop = Arc::new(Stop::default());
    let (ready, opened) = mpsc::channel();
    let thread = thread::Builder::new().name("beals-session".into()).spawn({
        let stop = Arc::clone(&stop);
        move || {
            let mut logind = match stop.or(Logind::open(bus)) {
                Some(Ok(logind)) => logind,
                Some(Err(e)) => return drop(ready.send(Err(e.to_string()))),
                None => return,
            };
            let _ = ready.send(Ok(logind.session.is_some()));
            while let Some(Some(signal)) = stop.or(logind.next()) {
                if guarded(|| logind.handle(signal, &stop, &mut on)).is_none() {
                    break;
                }
            }
        }
    });
    let thread = thread.map_err(|e| Failed::Now(e.to_string()))?;
    match opened.recv_timeout(ANSWER_LIMIT) {
        Ok(Ok(has_session)) => {
            let mut missing = vec![EventKind::Display];
            if !has_session {
                missing.push(EventKind::Lock);
            }
            let stop = Box::new(move || stop.set());
            Ok(Watch::new(NAME, missing, stop, thread))
        }
        Ok(Err(why)) => Err(Failed::Now(why)),
        Err(_) => {
            stop.set();
            Err(Failed::Now("the bus doesn't answer".into()))
        }
    }
}

pub(crate) fn watch_session(
    on: impl FnMut(SessionEvent) + Send + 'static,
) -> Result<Watch, Unsupported> {
    // The start is the probe. A choice that is kept isn't probed again, so then it starts below.
    let on = Cell::new(Some(on));
    let started = Cell::new(None);
    let start = || {
        if let Some(on) = on.take() {
            started.set(Some(start(Builder::system(), on)?));
        }
        Ok(())
    };
    SESSION.get_or_probe(&[(NAME, &start)])?;
    start().map_err(|failed| Unsupported {
        tried: vec![(NAME, failed.why())],
    })?;
    started.take().ok_or(Unsupported { tried: vec![] })
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn a_bus_that_hangs_costs_the_limit() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let started = Instant::now();
        let hangs = start(Builder::unix_stream(ours), |_| {}).err();
        assert_eq!(hangs, Some(Failed::Now("the bus doesn't answer".into())));
        let took = started.elapsed();
        assert!(took >= ANSWER_LIMIT && took < ANSWER_LIMIT * 3, "{took:?}");
        // The thread isn't left behind: it lets go of its end.
        theirs.set_read_timeout(Some(ANSWER_LIMIT)).unwrap();
        std::io::copy(&mut &theirs, &mut std::io::sink()).unwrap();
    }

    #[test]
    fn a_missing_bus_is_said() {
        let bus = Builder::address("unix:path=no-such-socket");
        assert!(matches!(start(bus, |_| {}), Err(Failed::Now(_))));
    }
}
