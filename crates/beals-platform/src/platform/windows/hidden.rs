//! A hidden window on a thread of its own, for the watches whose events come as window messages
//! (session, flash). It owns what they share: the window and its thread's state, the stop, a panic
//! in the app's callback, and a message that arrives while that callback runs. A watch supplies
//! what it registers the window for and what a message means (`Messages`).
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::marker::PhantomData;
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread::LocalKey;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, PostMessageW, PostQuitMessage, RegisterClassW,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::PCWSTR;

use super::io_error;
use super::msgloop::{Stop, spawn_loop};
use crate::watch::guarded;
use crate::{EventKind, Unsupported, Watch};

/// What a watch makes of its hidden window: its state on the window's thread. It calls the app
/// only through the `Callback` it was made with.
pub(super) trait Messages: Sized + 'static {
    /// Where a thread keeps this state: a `thread_local!` of the watch's own, since one can't be
    /// generic. Only this module reads or changes it, so a thread has one such window at a time.
    fn slot() -> &'static LocalKey<RefCell<Option<Self>>>;

    /// Handles a message that can't wait for the state, which is borrowed while the app's callback
    /// runs. True when it did: the answer is 0.
    fn always(_hwnd: HWND, _msg: u32) -> bool {
        false
    }

    /// The answer to a message, or `None` to leave it to `DefWindowProcW`.
    ///
    /// # Safety
    /// The arguments are a message that Windows sent to `hwnd`, a window of this thread: `lparam`
    /// is what `msg` says it is.
    unsafe fn message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT>;

    /// Ends what the watch registered for its window `hwnd`, which is destroyed right after.
    fn unregister(&mut self, hwnd: HWND);
}

/// The app's callback, on the window's thread.
pub(super) struct Callback<E>(
    /// `None` once it has panicked.
    Option<Box<dyn FnMut(E)>>,
);

impl<E> Callback<E> {
    pub(super) fn new(on: impl FnMut(E) + 'static) -> Callback<E> {
        Callback(Some(Box::new(on)))
    }

    /// Calls the app, unless it has panicked before.
    pub(super) fn call(&mut self, event: E) {
        let Some(on) = &mut self.0 else { return };
        if guarded(|| on(event)).is_none() {
            // The thread ends (and unregisters); dropping the `Watch` still returns. What the
            // callback captured can panic too, as it is dropped.
            let on = self.0.take();
            let _ = guarded(move || drop(on));
            // SAFETY: plain call; sets this thread's quit flag.
            unsafe { PostQuitMessage(0) };
        }
    }
}

/// A hidden top-level window of this thread, whose messages go to the state `S`. Dropping it
/// unregisters, drops the state, and with it the app's callback, then destroys the window. The
/// marker makes it `!Send`: only the thread that made a window can destroy it.
pub(super) struct Hidden<S: Messages>(HWND, PhantomData<*const S>);

impl<S: Messages> Hidden<S> {
    /// Creates a window of `class`, which is registered unless `registered` says that it was,
    /// and puts `state` in its slot: so before the watch registers the window for anything.
    ///
    /// # Safety
    /// `class` is a NUL-terminated string that lives as long as the process.
    pub(super) unsafe fn create(
        class: PCWSTR,
        registered: &Mutex<bool>,
        state: S,
    ) -> io::Result<Hidden<S>> {
        // SAFETY: a null name asks for this executable's own module; no pointers are passed.
        let instance = unsafe { GetModuleHandleW(None) }.map_err(io_error)?;
        // Held while registering, so a second thread waits for the class instead of failing.
        let mut registered = registered.lock().unwrap_or_else(PoisonError::into_inner);
        if !*registered {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(window_proc::<S>),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            };
            // SAFETY: `wc` is a live, initialised WNDCLASSW; the caller vouches for its name, and
            // `window_proc` takes any message Windows sends.
            if unsafe { RegisterClassW(&raw const wc) } == 0 {
                // Also when the name is taken: that class has another window procedure.
                return Err(io::Error::last_os_error());
            }
            *registered = true;
        }
        drop(registered);
        // SAFETY: the class is registered; the caller vouches for the string; no parent, menu or
        // creation parameter. The window is never shown.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                class,
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
        }
        .map_err(io_error)?;
        let window = Hidden(hwnd, PhantomData);
        S::slot().set(Some(state));
        Ok(window)
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.0
    }

    /// Changes the state, with what a registration gave. Not from inside `Messages::message`,
    /// where the state is borrowed.
    pub(super) fn with(&self, change: impl FnOnce(&mut S)) {
        S::slot().with_borrow_mut(|state| {
            if let Some(state) = state {
                change(state);
            }
        });
    }
}

impl<S: Messages> Drop for Hidden<S> {
    fn drop(&mut self) {
        /// Destroys the window as it is dropped: also if what the app's callback captured panics.
        struct Destroy(HWND);
        impl Drop for Destroy {
            fn drop(&mut self) {
                // SAFETY: the thread that made the window drops this, once.
                let _ = unsafe { DestroyWindow(self.0) };
            }
        }
        let _destroy = Destroy(self.0);
        // Out of the slot first: unregistering or dropping the app's callback may pump messages,
        // which then find no state and get the default handling.
        if let Some(mut state) = S::slot().take() {
            state.unregister(self.0);
        }
    }
}

/// Ends the thread of a watch's window. A message of our own: other programs post `WM_CLOSE` to all
/// of an app's windows to close it, and the app may live on.
const STOP: u32 = WM_APP;

/// The watch's stop: asks the thread of window `hwnd` to end. A window message rather than a
/// thread `WM_QUIT`, which a modal loop in the app's callback would drop.
fn post_stop(hwnd: isize) {
    // SAFETY: plain call; posting to a window that is gone just fails.
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut c_void)), STOP, WPARAM(0), LPARAM(0)) };
}

/// Ends the thread's message loop on `STOP`, and ignores `WM_CLOSE`, for which `DefWindowProcW`
/// would destroy the window. True when `msg` was one of them: the answer is 0.
fn stop_or_close(msg: u32) -> bool {
    if msg == STOP {
        // SAFETY: plain call; sets this thread's quit flag.
        unsafe { PostQuitMessage(0) };
    }
    msg == STOP || msg == WM_CLOSE
}

/// # Safety
/// Only Windows calls it, with a message for a window of this thread: `lparam` is what `msg` says
/// it is.
unsafe extern "system" fn window_proc<S: Messages>(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if stop_or_close(msg) || S::always(hwnd, msg) {
        return LRESULT(0);
    }
    // try_borrow: a message sent while the state is borrowed (from inside the app's callback)
    // gets the default handling rather than a panic, which would abort here.
    let handled = S::slot().with(|cell| {
        let mut state = cell.try_borrow_mut().ok()?;
        let state = state.as_mut()?;
        // SAFETY: the message is the one Windows called this procedure with.
        unsafe { state.message(hwnd, msg, wparam, lparam) }
    });
    match handled {
        Some(result) => result,
        // SAFETY: forwarding a message our own window received, with its original arguments.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Starts thread `thread` with the hidden window that `open` makes on it; `open` gets the app's
/// callback `on`, registers the window, and returns it with the kinds of event it can't deliver.
/// Gives the `Watch` that ends the thread and, for tests, the window's handle.
pub(super) fn start<S: Messages, E>(
    thread: &str,
    backend: &'static str,
    mut on: impl FnMut(E) + Send + 'static,
    open: impl FnOnce(Callback<E>) -> io::Result<(Hidden<S>, Vec<EventKind>)> + Send + 'static,
) -> Result<(Watch, isize), Unsupported> {
    let failed = |e: io::Error| Unsupported {
        tried: vec![(backend, e.to_string())],
    };
    let stop = Stop::default();
    let stopped = stop.clone();
    let (opened_tx, opened) = mpsc::channel();
    let (_, thread) = spawn_loop(thread, move || {
        let on = move |event| stopped.unless_stopped(|| on(event));
        let (window, missing) = open(Callback::new(on))?;
        let _ = opened_tx.send((window.hwnd().0 as isize, missing));
        Ok(window)
    })
    .map_err(failed)?;
    // Sent before the thread reported ready.
    let (hwnd, missing) = opened.recv().map_err(|e| failed(io::Error::other(e)))?;
    let stop = move || stop.stop(|| post_stop(hwnd));
    let watch = Watch::new(backend, missing, Box::new(stop), thread);
    Ok((watch, hwnd))
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::{Duration, Instant};

    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendMessageW, UnregisterClassW};
    use windows::core::w;

    use super::super::msgloop::tests::{
        drop_thread_messages, drops_during_the_callback, drops_itself_in_the_callback,
        drops_within_2s,
    };
    use super::*;

    /// Makes a test's window call the app, with the window's handle.
    const CALL: u32 = WM_APP + 1;
    /// What a test's window answers to `CALL`.
    const ANSWER: isize = 7;

    static CLASS: Mutex<bool> = Mutex::new(false);

    /// A watch that registers for nothing: what is left is what every hidden window does.
    struct Plain(Callback<isize>);

    thread_local! {
        static PLAIN: RefCell<Option<Plain>> = const { RefCell::new(None) };
    }

    impl Messages for Plain {
        fn slot() -> &'static LocalKey<RefCell<Option<Plain>>> {
            &PLAIN
        }

        unsafe fn message(
            &mut self,
            hwnd: HWND,
            msg: u32,
            _: WPARAM,
            _: LPARAM,
        ) -> Option<LRESULT> {
            if msg != CALL {
                return None;
            }
            self.0.call(hwnd.0 as isize);
            Some(LRESULT(ANSWER))
        }

        fn unregister(&mut self, _: HWND) {}
    }

    /// A plain hidden window on a thread of its own; also returns the window's handle.
    fn started(on: impl FnMut(isize) + Send + 'static) -> (Watch, isize) {
        start("beals-test-hidden", "test", on, |on| {
            // SAFETY: the name is a static literal.
            let window =
                unsafe { Hidden::create(w!("beals-platform-test-hidden"), &CLASS, Plain(on)) }?;
            Ok((window, vec![]))
        })
        .unwrap()
    }

    /// Sends `msg` to a test's window and returns its answer.
    fn send(hwnd: isize, msg: u32) -> isize {
        // SAFETY: `hwnd` is a window a test started; SendMessageW waits for its window procedure,
        // and to a window that is gone it just returns 0.
        unsafe { SendMessageW(HWND(hwnd as *mut c_void), msg, None, None) }.0
    }

    #[test]
    fn a_watch_stops_though_its_callback_drops_the_quit_message() {
        let (tx, running) = mpsc::channel();
        let (watch, hwnd) = started(move |_| drop_thread_messages(&tx));
        thread::spawn(move || send(hwnd, CALL));
        drops_during_the_callback(watch, &running);
    }

    /// What the callback captured is the app's code too, and no panic may leave the window procedure.
    #[test]
    fn a_callback_that_panics_ends_only_its_watch_though_what_it_captured_panics_too() {
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("the captured value's drop");
            }
        }
        let captured = PanicsOnDrop;
        let (watch, hwnd) = started(move |_| {
            let _ = &captured;
            panic!("the app's callback")
        });
        assert!(watch.is_running());
        assert_eq!(send(hwnd, CALL), ANSWER);
        let deadline = Instant::now() + Duration::from_secs(2);
        while watch.is_running() {
            assert!(Instant::now() < deadline, "the watch still runs");
            thread::sleep(Duration::from_millis(10));
        }
        drops_within_2s(watch);
    }

    #[test]
    fn a_watch_dropped_from_its_own_callback_ends_its_thread_and_its_window() {
        let mut window = 0;
        drops_itself_in_the_callback(|mut call| {
            let (watch, hwnd) = started(move |_| call());
            window = hwnd;
            thread::spawn(move || send(hwnd, CALL));
            watch
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        // SAFETY: a plain query; a window that is gone gives false.
        while unsafe { IsWindow(Some(HWND(window as *mut c_void))) }.as_bool() {
            assert!(
                Instant::now() < deadline,
                "the watch's window is still open"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The state is borrowed while the callback runs, so a message that arrives then isn't the
    /// watch's: a callback must return quickly.
    #[test]
    fn a_message_sent_while_the_callback_runs_gets_default_handling() {
        let (tx, nested) = mpsc::channel();
        let (_watch, hwnd) = started(move |hwnd| {
            let _ = tx.send(send(hwnd, CALL));
        });
        assert_eq!(send(hwnd, CALL), ANSWER);
        assert_eq!(nested.try_iter().collect::<Vec<_>>(), [0]);
    }

    /// What another program posts to close an app, which may well live on.
    #[test]
    fn a_close_from_another_program_changes_nothing() {
        let (watch, hwnd) = started(|_| {});
        assert_eq!(send(hwnd, WM_CLOSE), 0);
        assert_eq!(send(hwnd, CALL), ANSWER, "the window is gone");
        drops_within_2s(watch);
    }

    /// A class of that name exists already: an error, not that class's window procedure.
    #[test]
    fn a_failed_class_registration_is_tried_again() {
        const NAME: PCWSTR = w!("beals-platform-test-class");
        const ERROR_CLASS_ALREADY_EXISTS: i32 = 1410;
        let (other, ours) = (Mutex::new(false), Mutex::new(false));
        let create = |registered| {
            // SAFETY: the name is a static literal.
            unsafe { Hidden::create(NAME, registered, Plain(Callback::new(|_| {}))) }
        };
        drop(create(&other).unwrap());
        let failed = create(&ours).err().unwrap();
        assert_eq!(failed.raw_os_error(), Some(ERROR_CLASS_ALREADY_EXISTS));
        // SAFETY: the class's only window is gone.
        unsafe { UnregisterClassW(NAME, None) }.unwrap();
        create(&ours).unwrap();
        create(&ours).unwrap();
    }
}
