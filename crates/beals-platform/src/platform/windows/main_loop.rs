//! The message loop of an app's own thread, for a tray icon.
#![allow(unsafe_code)]

use std::io;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_APP,
};

/// The message loop of the thread that made it. A tray icon needs one on its thread, and the `tray-icon`
/// crate doesn't bring it.
///
/// Make it first, then the icon, then [`run`](Self::run) it. Other threads reach it through a
/// [`LoopHandle`].
#[derive(Debug)]
pub struct MessageLoop {
    handle: LoopHandle,
    /// `!Send`: the messages are those of the thread that made it.
    _thread: PhantomData<*const ()>,
}

/// Wakes or ends a [`MessageLoop`] from any thread. Does nothing once the loop is gone.
#[derive(Debug, Clone)]
pub struct LoopHandle(Arc<Mutex<State>>);

#[derive(Debug)]
struct State {
    /// `None` once the loop is gone: Windows may give the id to another thread, also of another program.
    thread: Option<u32>,
    quit: bool,
}

impl LoopHandle {
    /// Makes the loop call its `on_wake` soon.
    pub fn wake(&self) {
        self.post(false);
    }

    /// Ends the loop. While the icon's menu is open, that waits until the menu closes.
    pub fn quit(&self) {
        self.post(true);
    }

    fn post(&self, quit: bool) {
        // Held while posting, so that the thread's id is still its own.
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Not a `WM_QUIT`: the menu's own loop takes the thread's messages and can drop them. What was
        // asked for is seen in here when the menu is closed.
        state.quit |= quit;
        if let Some(thread) = state.thread {
            // SAFETY: posts a message with no pointers in it. It fails only when the queue is full, and the
            // loop is awake then.
            let _ = unsafe { PostThreadMessageW(thread, WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }

    fn is_quit(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).quit
    }
}

impl MessageLoop {
    /// A loop for the calling thread. A wake or quit that comes before [`run`](Self::run) isn't lost.
    #[must_use]
    #[expect(
        clippy::new_without_default,
        reason = "it belongs to the calling thread"
    )]
    pub fn new() -> Self {
        let mut msg = MSG::default();
        // SAFETY: `msg` is a live local the call may fill in. Peeking is what makes Windows create the
        // thread's message queue; PM_NOREMOVE leaves what is in it.
        let _ = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE) };
        // SAFETY: plain call, no arguments.
        let thread = unsafe { GetCurrentThreadId() };
        MessageLoop {
            handle: LoopHandle(Arc::new(Mutex::new(State {
                thread: Some(thread),
                quit: false,
            }))),
            _thread: PhantomData,
        }
    }

    #[must_use]
    pub fn handle(&self) -> LoopHandle {
        self.handle.clone()
    }

    /// Handles the thread's messages until [`LoopHandle::quit`] or a `WM_QUIT`. Calls `on_wake` at the start
    /// and after every message, so it should only look whether there is something to do, such as an event of
    /// the icon or its menu, or a new tooltip in a channel.
    ///
    /// # Errors
    ///
    /// Fails when Windows can't give the next message.
    pub fn run(self, mut on_wake: impl FnMut()) -> io::Result<()> {
        let mut msg = MSG::default();
        loop {
            // Read first, so that `on_wake` still sees what was sent before the quit.
            let quit = self.handle.is_quit();
            on_wake();
            if quit {
                return Ok(());
            }
            // SAFETY: `msg` is a live local the call fills in; a null window means every message of
            // this thread.
            match unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 {
                0 => return Ok(()),
                -1 => return Err(io::Error::last_os_error()),
                _ => {}
            }
            // SAFETY: `msg` was just filled in by GetMessageW.
            let _ = unsafe { TranslateMessage(&raw const msg) };
            // SAFETY: as above.
            unsafe { DispatchMessageW(&raw const msg) };
        }
    }
}

impl Drop for MessageLoop {
    fn drop(&mut self) {
        let state = &self.handle.0;
        state.lock().unwrap_or_else(PoisonError::into_inner).thread = None;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// Runs `test` on a thread of its own and fails if that takes 5 s.
    fn ends(test: impl FnOnce() + Send + 'static) {
        let (done, ended) = mpsc::channel();
        let thread = thread::spawn(move || {
            test();
            let _ = done.send(());
        });
        match ended.recv_timeout(Duration::from_secs(5)) {
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("the loop did not end"),
            _ => thread.join().unwrap(),
        }
    }

    #[test]
    fn a_wake_from_another_thread_is_seen_and_quit_ends_the_loop() {
        ends(|| {
            let main = MessageLoop::new();
            let handle = main.handle();
            let (sender, received) = mpsc::channel();
            let other = thread::spawn(move || {
                for i in 0..3 {
                    sender.send(i).unwrap();
                    handle.wake();
                }
                handle.quit();
                handle
            });
            let mut got = Vec::new();
            main.run(|| got.extend(received.try_iter())).unwrap();
            assert_eq!(got, [0, 1, 2]);
            // The thread's id may be another program's by now.
            let handle = other.join().unwrap();
            assert_eq!(handle.0.lock().unwrap().thread, None);
            handle.quit();
        });
    }

    #[test]
    fn a_quit_before_the_start_or_from_on_wake_counts() {
        ends(|| {
            let main = MessageLoop::new();
            main.handle().quit();
            main.run(|| {}).unwrap();

            let main = MessageLoop::new();
            let handle = main.handle();
            main.run(|| handle.quit()).unwrap();
        });
    }
}
