//! `Watch`, `Hold`, the hold limits, and `guarded`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::EventKind;

/// How long the OS waits for a `Sleeping` hold before the PC sleeps anyway.
pub const SLEEP_HOLD_LIMIT: Duration = Duration::from_millis(1500);
/// How long the OS waits for an `Ending` hold: below Windows' 5 s "apps are preventing sign-out"
/// screen, and equal to `beals-daemon`'s `LOGOFF_LIMIT` (keep them equal).
pub const ENDING_HOLD_LIMIT: Duration = Duration::from_millis(4500);

/// How long dropping a `Watch` waits for its thread. Longer than `ENDING_HOLD_LIMIT`, so a hold
/// the app keeps never makes the drop give up.
const DROP_LIMIT: Duration = Duration::from_secs(5);

/// A running watch: its backend's thread calls the app's callback. Dropping it stops the thread
/// and waits for it, at most 5 s, unless it is dropped on that thread (from inside the callback),
/// where it only asks the thread to stop.
///
/// Once the drop has begun, the callback isn't called again. A call that was running goes on, and
/// the drop waits for it. If it hasn't returned after 5 s (it waits for something the dropping
/// thread holds, or for a hung Explorer: on Windows a focus watch with `FocusFilter::AppWindows`
/// asks Explorer about some windows), the drop returns and leaves the thread behind. That thread
/// finishes the call, then drops the callback, and with it what it captured, on itself, and ends.
/// If the process exits first, none of that runs.
pub struct Watch {
    backend: &'static str,
    missing: Vec<EventKind>,
    stop: Option<Box<dyn FnOnce() + Send + Sync>>,
    thread: Option<JoinHandle<()>>,
    /// How long the drop waits for the thread: `DROP_LIMIT`, shorter in tests.
    limit: Duration,
}

#[cfg_attr(
    not(any(
        test,
        all(
            any(windows, target_os = "linux"),
            any(feature = "session", feature = "windows-list")
        )
    )),
    expect(dead_code, reason = "only a backend's watches make one")
)]
impl Watch {
    pub(crate) fn new(
        backend: &'static str,
        missing: Vec<EventKind>,
        stop: Box<dyn FnOnce() + Send + Sync>,
        thread: JoinHandle<()>,
    ) -> Watch {
        Watch {
            backend,
            missing,
            stop: Some(stop),
            thread: Some(thread),
            limit: DROP_LIMIT,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_drop_limit(mut self, limit: Duration) -> Watch {
        self.limit = limit;
        self
    }
}

impl Watch {
    /// The backend this watch runs on ("winevent", "poll", ...), for logs.
    #[must_use]
    pub fn backend(&self) -> &'static str {
        self.backend
    }

    /// Whether the watch can still deliver events. One that ended by itself doesn't start again: drop
    /// it and make a new one. That happens when the app's callback panics, on Wayland when the
    /// compositor ends, on Linux when the system bus does (a session watch), or on Windows when the callback ends the thread's message loop
    /// (`PostQuitMessage`).
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }

    /// The kinds of event this watch can't deliver here.
    #[must_use]
    pub fn missing(&self) -> &[EventKind] {
        &self.missing
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // A thread that already ended has nothing to stop, and its window handle may be reused.
        let ended = self.thread.as_ref().is_some_and(JoinHandle::is_finished);
        if let Some(stop) = self.stop.take()
            && !ended
        {
            stop();
        }
        // Joining our own thread would wait forever; dropping the handle detaches it instead.
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != thread::current().id()
        {
            // A `JoinHandle` has no join with a limit, so this looks every few ms.
            let deadline = Instant::now() + self.limit;
            while !thread.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
            // Otherwise the handle drops here, which leaves the thread behind.
        }
    }
}

type Released = Arc<(Mutex<bool>, Condvar)>;

/// Keeps the OS waiting (before sleep, logoff or shutdown) until it is dropped, or until the
/// limit (`SLEEP_HOLD_LIMIT`, `ENDING_HOLD_LIMIT`), whichever comes first. Send it to whichever
/// thread finishes the work.
#[derive(Debug)]
pub struct Hold(Released);

/// The OS's side of a `Hold`: waits for it to be dropped.
#[cfg_attr(
    not(any(test, all(any(windows, target_os = "linux"), feature = "session"))),
    expect(dead_code, reason = "only the session watch uses it")
)]
pub(crate) struct Release(Released);

#[cfg_attr(
    not(any(test, all(any(windows, target_os = "linux"), feature = "session"))),
    expect(dead_code, reason = "only the session watch uses it")
)]
impl Hold {
    pub(crate) fn new() -> (Hold, Release) {
        let released = Arc::new((Mutex::new(false), Condvar::new()));
        (Hold(released.clone()), Release(released))
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let (released, changed) = &*self.0;
        *released.lock().unwrap_or_else(PoisonError::into_inner) = true;
        changed.notify_all();
    }
}

#[cfg_attr(
    not(any(test, all(any(windows, target_os = "linux"), feature = "session"))),
    expect(dead_code, reason = "only the session watch uses it")
)]
impl Release {
    /// Waits until the `Hold` is dropped (true) or `limit` has passed (false).
    pub(crate) fn wait(&self, limit: Duration) -> bool {
        let (released, changed) = &*self.0;
        let guard = released.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, _) = changed
            .wait_timeout_while(guard, limit, |released| !*released)
            .unwrap_or_else(PoisonError::into_inner);
        *guard
    }
}

/// Runs app code, catching a panic: `None` means it panicked, and the watch's thread ends.
#[cfg_attr(
    not(any(
        test,
        all(
            any(windows, target_os = "linux"),
            any(feature = "session", feature = "windows-list")
        )
    )),
    expect(dead_code, reason = "only a backend's watches call it")
)]
pub(crate) fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    // The panic's payload is leaked: dropping it could run app code that panics again.
    catch_unwind(AssertUnwindSafe(f))
        .map_err(std::mem::forget)
        .ok()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_hold_released_early_returns_true() {
        let (h, r) = Hold::new();
        drop(h);
        assert!(r.wait(Duration::from_secs(5)));
    }

    #[test]
    fn a_hold_never_dropped_times_out_at_the_limit() {
        let (h, r) = Hold::new();
        let t = Instant::now();
        assert!(!r.wait(Duration::from_millis(200)));
        let took = t.elapsed();
        assert!(
            took >= Duration::from_millis(200) && took < Duration::from_millis(600),
            "{took:?}"
        );
        drop(h);
    }

    #[test]
    fn a_hold_sent_to_another_thread_releases_from_there() {
        let (h, r) = Hold::new();
        let t = Instant::now();
        let other = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            drop(h);
        });
        assert!(r.wait(Duration::from_secs(5)));
        assert!(
            t.elapsed() >= Duration::from_millis(100),
            "{:?}",
            t.elapsed()
        );
        other.join().unwrap();
    }

    #[test]
    fn a_watch_dropped_on_its_own_thread_does_not_deadlock() {
        let (give, take) = mpsc::channel::<Watch>();
        let (done, finished) = mpsc::channel();
        let thread = thread::spawn(move || {
            let watch = take.recv().unwrap();
            drop(watch); // the app drops its Watch from inside its own callback
            done.send(()).unwrap();
        });
        give.send(Watch::new("test", vec![], Box::new(|| {}), thread))
            .unwrap();
        finished
            .recv_timeout(Duration::from_secs(2))
            .expect("the watch's thread joined itself");
    }

    #[test]
    fn dropping_a_watch_stops_and_joins_its_thread() {
        let (stop, stopped) = mpsc::channel::<()>();
        let finished = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let finished = Arc::clone(&finished);
            move || {
                let _ = stopped.recv();
                // Long enough that a drop which didn't join would check the flag first.
                thread::sleep(Duration::from_millis(100));
                finished.store(true, Ordering::SeqCst);
            }
        });
        let watch = Watch::new(
            "test",
            vec![EventKind::Display],
            Box::new(move || drop(stop)),
            thread,
        );
        assert_eq!(watch.backend(), "test");
        assert_eq!(watch.missing(), [EventKind::Display]);
        assert!(watch.is_running());
        drop(watch); // would hang if stop were not called before the join
        assert!(
            finished.load(Ordering::SeqCst),
            "the drop returned before the thread ended"
        );
    }

    #[test]
    fn a_drop_gives_up_on_a_thread_that_does_not_end() {
        let (release, blocked) = mpsc::channel::<()>();
        let (done, ended) = mpsc::channel();
        let thread = thread::spawn(move || {
            let _ = blocked.recv(); // a callback that ignores the stop
            let _ = done.send(());
        });
        let limit = Duration::from_millis(200);
        let watch = Watch::new("test", vec![], Box::new(|| {}), thread).with_drop_limit(limit);
        let started = Instant::now();
        drop(watch);
        let took = started.elapsed();
        assert!(took >= limit && took < Duration::from_secs(1), "{took:?}");
        release.send(()).unwrap();
        ended
            .recv_timeout(Duration::from_secs(2))
            .expect("the thread left behind never ended");
    }

    #[test]
    fn the_drop_waits_longer_than_a_kept_hold() {
        assert!(DROP_LIMIT > ENDING_HOLD_LIMIT && DROP_LIMIT > SLEEP_HOLD_LIMIT);
    }

    #[test]
    fn a_watch_whose_thread_ended_is_not_stopped() {
        let thread = thread::spawn(|| {});
        while !thread.is_finished() {
            thread::sleep(Duration::from_millis(5));
        }
        let watch = Watch::new(
            "test",
            vec![],
            Box::new(|| panic!("stopped a thread that had ended")),
            thread,
        );
        assert!(!watch.is_running());
        drop(watch);
    }

    #[test]
    fn the_hold_limits_are_1_5_s_and_4_5_s() {
        assert_eq!(SLEEP_HOLD_LIMIT, Duration::from_millis(1500));
        assert_eq!(ENDING_HOLD_LIMIT, Duration::from_millis(4500));
    }

    #[test]
    fn a_watch_is_sync() {
        fn assert_sync<T: Sync>() {}
        assert_sync::<Watch>();
    }

    #[test]
    fn guarded_catches_a_panic() {
        assert_eq!(guarded(|| -> u8 { panic!("x") }), None);
        assert_eq!(guarded(|| 1), Some(1));
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("the payload's drop");
            }
        }
        assert_eq!(guarded(|| std::panic::panic_any(PanicsOnDrop)), None::<()>);
    }
}
