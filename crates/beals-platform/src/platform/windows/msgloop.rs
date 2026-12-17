//! A thread that runs a message loop: `spawn_loop` starts it, `quit` stops it.
#![allow(unsafe_code)]

use std::io;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_QUIT, WM_USER,
};

/// Spawns thread `name`, runs `setup` on it and returns its error, or the thread's id and handle
/// once it is ready; the thread then pumps messages until `quit`, and drops what `setup` returned
/// (hooks, COM) only after that.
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
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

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
