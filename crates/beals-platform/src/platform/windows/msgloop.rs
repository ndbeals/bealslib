//! A thread that runs a message loop: `spawn_loop` starts it, `quit` stops it.
#![allow(unsafe_code)]

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostQuitMessage,
    PostThreadMessageW, TranslateMessage, WM_QUIT, WM_USER,
};

/// Spawns thread `name`, runs `setup` on it and returns its error, or the thread's id and handle
/// once it is ready; the thread then pumps messages until `quit`, and drops what `setup` returned
/// (hooks, COM) only after that.
#[cfg_attr(
    not(any(test, feature = "focus", feature = "session")),
    expect(dead_code, reason = "the window watch uses `spawn_loop_then`")
)]
pub(crate) fn spawn_loop<T>(
    name: &str,
    setup: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<(u32, JoinHandle<()>)> {
    spawn_loop_then(name, setup, || ())
}

/// `spawn_loop`, which runs `first` on the thread before its first message. The caller doesn't wait
/// for it; messages do.
pub(crate) fn spawn_loop_then<T>(
    name: &str,
    setup: impl FnOnce() -> io::Result<T> + Send + 'static,
    first: impl FnOnce() + Send + 'static,
) -> io::Result<(u32, JoinHandle<()>)> {
    let (ready_tx, ready) = mpsc::channel();
    let thread = thread::Builder::new().name(name.into()).spawn(move || {
        let mut msg = MSG::default();
        // SAFETY: `msg` is a live local the call fills in. Peeking creates this thread's message
        // queue, so a `quit` posted as soon as the caller has the id is not lost.
        let _ = unsafe { PeekMessageW(&raw mut msg, None, WM_USER, WM_USER, PM_NOREMOVE) };
        let kept = match setup() {
            Ok(kept) => kept,
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        // SAFETY: plain call, no arguments.
        let _ = ready_tx.send(Ok(unsafe { GetCurrentThreadId() }));
        first();
        pump_messages();
        drop(kept);
    })?;
    match ready.recv() {
        Ok(Ok(id)) => Ok((id, thread)),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            let _ = thread.join();
            Err(io::Error::other(format!(
                "{name}: the thread ended during setup"
            )))
        }
    }
}

/// Asks the loop on thread `id` to end. Harmless if it already has, as long as the thread's
/// `JoinHandle` is still held: until it is dropped, Windows can't give the id to another thread.
#[cfg_attr(
    not(any(test, feature = "windows-list")),
    expect(
        dead_code,
        reason = "the session and flash watches post a message to their window instead"
    )
)]
pub(crate) fn quit(id: u32) {
    // SAFETY: plain call; posting to a thread that has ended just fails.
    let _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM::default(), LPARAM::default()) };
}

/// Stops a watch: the message that asks its thread to end, and a flag for when that gets lost. The
/// `Watch` keeps one, the callback on the thread the other.
#[derive(Clone, Default)]
pub(super) struct Stop(Arc<AtomicBool>);

impl Stop {
    /// Asks with `ask`, which posts the message that ends the thread's loop.
    pub(super) fn stop(&self, ask: impl FnOnce()) {
        self.0.store(true, Ordering::SeqCst); // first: `unless_stopped` relies on it
        ask();
    }

    /// Whether the watch is stopped, for a callback that did slow work before it calls the app.
    #[cfg_attr(
        not(feature = "focus"),
        expect(dead_code, reason = "the focus watch asks Explorer first")
    )]
    pub(super) fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Runs `call`, which calls the app, on the watch's thread. Skipped once the watch is stopped, so
    /// a backlog of events doesn't delay the stop much. A message loop of the app's inside `call` may
    /// take that message, or the `WM_QUIT` it leads to, and drop it: so a stop during `call` ends the
    /// thread's loop again.
    pub(super) fn unless_stopped(&self, call: impl FnOnce()) {
        if self.0.load(Ordering::SeqCst) {
            return;
        }
        call();
        if self.0.load(Ordering::SeqCst) {
            // SAFETY: plain call; sets this thread's quit flag.
            unsafe { PostQuitMessage(0) };
        }
    }
}

fn pump_messages() {
    let mut msg = MSG::default();
    // SAFETY: `msg` is a live local the call fills in; a null window means every message of
    // this thread. It returns 0 on WM_QUIT and -1 on error, which both end the loop.
    while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        // SAFETY: `msg` was just filled in by GetMessageW.
        let _ = unsafe { TranslateMessage(&raw const msg) };
        // SAFETY: as above.
        unsafe { DispatchMessageW(&raw const msg) };
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::{Mutex, mpsc};
    use std::time::{Duration, Instant};

    use windows::Win32::UI::WindowsAndMessaging::PM_REMOVE;

    use super::*;
    use crate::Watch;

    /// What an app's callback may do: says which thread it runs on, then runs a message loop that
    /// drops thread messages, until it has dropped a `WM_QUIT`.
    pub(in super::super) fn drop_thread_messages(running: &mpsc::Sender<u32>) {
        // SAFETY: plain call, no arguments.
        let _ = running.send(unsafe { GetCurrentThreadId() });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut msg = MSG::default();
        while msg.message != WM_QUIT && Instant::now() < deadline {
            // SAFETY: `msg` is a live local the call fills in.
            if !unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                thread::sleep(Duration::from_millis(5));
            } else if !msg.hwnd.is_invalid() {
                // SAFETY: `msg` was just filled in by PeekMessageW.
                unsafe { DispatchMessageW(&raw const msg) };
            }
        }
    }

    /// Drops `watch` on another thread; fails if that takes 2 s.
    #[cfg(feature = "session")]
    pub(in super::super) fn drops_within_2s(watch: Watch) {
        let (done, dropped) = mpsc::channel();
        thread::spawn(move || {
            drop(watch);
            let _ = done.send(());
        });
        dropped
            .recv_timeout(Duration::from_secs(2))
            .expect("dropping the watch took over 2 s");
    }

    /// Drops `watch` while its callback is in `drop_thread_messages`; fails if that takes 2 s.
    pub(in super::super) fn drops_during_the_callback(watch: Watch, running: &mpsc::Receiver<u32>) {
        let id = running
            .recv_timeout(Duration::from_secs(2))
            .expect("the callback was not called");
        let (done, dropped) = mpsc::channel();
        thread::spawn(move || {
            drop(watch);
            let _ = done.send(());
        });
        let ended = dropped.recv_timeout(Duration::from_secs(2)).is_ok();
        if !ended {
            quit(id); // so that a failure leaves no thread behind
        }
        assert!(ended, "dropping the watch took over 2 s");
    }

    /// Starts a watch whose callback is `call`, which drops that watch from inside the callback, and
    /// waits for the thread to end: the callback is dropped only after the loop has.
    pub(in super::super) fn drops_itself_in_the_callback(
        start: impl FnOnce(Box<dyn FnMut() + Send>) -> Watch,
    ) {
        struct SendsOnDrop(mpsc::Sender<()>);
        impl Drop for SendsOnDrop {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let slot: Arc<Mutex<Option<Watch>>> = Arc::default();
        let in_callback = Arc::clone(&slot);
        let (go, wait) = mpsc::channel::<()>();
        let (tx, ended) = mpsc::channel();
        let captured = SendsOnDrop(tx);
        let watch = start(Box::new(move || {
            let _ = &captured;
            let _ = wait.recv(); // the watch is in the slot by now
            drop(in_callback.lock().unwrap().take());
        }));
        *slot.lock().unwrap() = Some(watch);
        go.send(()).unwrap();
        ended
            .recv_timeout(Duration::from_secs(2))
            .expect("the watch's thread did not end");
    }

    #[test]
    fn nothing_is_called_once_the_watch_is_stopped() {
        let stop = Stop::default();
        let mut calls = 0;
        stop.unless_stopped(|| calls += 1);
        stop.stop(|| ());
        stop.unless_stopped(|| calls += 1);
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_loop_starts_and_stops() {
        let (id, thread) = spawn_loop("beals-test-loop", || Ok(())).unwrap();
        quit(id);
        let (done, joined) = mpsc::channel();
        std::thread::spawn(move || done.send(thread.join().is_ok()).unwrap());
        assert_eq!(joined.recv_timeout(Duration::from_secs(2)), Ok(true));
    }

    #[test]
    fn what_runs_first_does_not_delay_the_caller() {
        let (go, wait) = mpsc::channel();
        let (done, went) = mpsc::channel();
        let first = move || {
            let _ = done.send(wait.recv_timeout(Duration::from_secs(5)));
        };
        let (id, thread) = spawn_loop_then("beals-test-loop", || Ok(()), first).unwrap();
        go.send(()).unwrap();
        assert_eq!(went.recv(), Ok(Ok(())));
        quit(id);
        thread.join().unwrap();
    }

    #[test]
    fn a_failed_setup_is_returned() {
        let e = spawn_loop("beals-test-loop", || Err::<(), _>(io::Error::other("x"))).unwrap_err();
        assert_eq!(e.to_string(), "x");
    }
}
