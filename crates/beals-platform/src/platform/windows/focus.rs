//! The window in front: the foreground read, the filter's Windows side, and the two backends (lghub-rs
//! `focus_win.rs`, `focus_hook_win.rs` and its poll fallback).
#![allow(unsafe_code)]

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::Duration;

use windows::Win32::System::Com::COINIT_MULTITHREADED;
use windows::Win32::UI::WindowsAndMessaging::{EVENT_SYSTEM_FOREGROUND, GetForegroundWindow};

use super::com::Com;
use super::hook::{WindowEventHook, install_hook};
use super::list::{app_of_window, listed_now, root_owner};
use super::msgloop::{Stop, quit, spawn_loop, spawn_loop_then};
use super::window_id;
use crate::backend::{FOCUS, Failed};
use crate::focus::apply_filter;
use crate::watch::guarded;
use crate::{FocusFilter, Focused, Unsupported, Urgency, Watch, WindowId, make_thread_urgent};

const WINEVENT: &str = "winevent";
const POLL_BACKEND: &str = "poll";

/// How often the poll backend asks.
const POLL: Duration = Duration::from_secs(1);

/// The window in front; `None` when there is none.
pub(super) fn foreground() -> Option<WindowId> {
    // SAFETY: takes no arguments; a null handle means no window is in front.
    let window = unsafe { GetForegroundWindow() };
    (!window.is_invalid()).then(|| window_id(window.0 as isize))
}

fn focused_window(window: WindowId) -> Focused {
    Focused {
        window: Some(window),
        app: app_of_window(window),
    }
}

pub(crate) fn focused() -> Option<Focused> {
    foreground().map(focused_window)
}

/// What a focus watch does with a change.
#[derive(Debug, PartialEq, Eq)]
enum Change {
    /// The filter drops the change.
    Skip,
    /// Report this: `None` when no window is in front.
    To(Option<Focused>),
}

/// What `filter` reports for a change to `window` (`None`: no window in front).
fn report(filter: FocusFilter, window: Option<WindowId>) -> Change {
    let Some(window) = window else {
        return if filter == FocusFilter::All {
            Change::To(None)
        } else {
            Change::Skip
        };
    };
    match apply_filter(filter, window, listed_now, root_owner) {
        Some(window) => Change::To(Some(focused_window(window))),
        None => Change::Skip,
    }
}

/// Whether the hook can be installed here, tried on a thread that ends at once.
fn probe_hook() -> Result<(), Failed> {
    let (thread_id, thread) = spawn_loop("beals-focus-probe", || hook(Box::new(|_, _| {})))
        .map_err(|e| Failed::Now(e.to_string()))?;
    quit(thread_id);
    let _ = thread.join();
    Ok(())
}

fn hook(on: Box<dyn FnMut(u32, WindowId)>) -> io::Result<WindowEventHook> {
    // Not skipped: lghub-rs follows its own windows too.
    install_hook(
        &[(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND)],
        false,
        on,
    )
}

/// COM for a watch's thread, which app ids and desktops are read with. Multithreaded, because an STA
/// pumps messages while it waits for another process, which would let in the next event. `None` if
/// it can't start: the watch works without it.
fn com() -> Option<Com> {
    Com::init(COINIT_MULTITHREADED).ok()
}

/// Foreground changes from the `WinEvent` hook, on thread `beals-focus`, which runs urgent.
fn start_hook(
    filter: FocusFilter,
    on: impl FnMut(Option<Focused>) + Send + 'static,
) -> io::Result<Watch> {
    // The first app id read after COM starts is slow (7 ms, far more on a busy PC), so it is done
    // here rather than at the first change.
    start_hook_with(filter, on, hook, || drop(focused()))
}

/// `start_hook` with the hook that `install` makes (a test's own calls nothing real), running
/// `first` before the first message.
fn start_hook_with(
    filter: FocusFilter,
    mut on: impl FnMut(Option<Focused>) + Send + 'static,
    install: impl FnOnce(Box<dyn FnMut(u32, WindowId)>) -> io::Result<WindowEventHook> + Send + 'static,
    first: impl FnOnce() + Send + 'static,
) -> io::Result<Watch> {
    let stop = Stop::default();
    let stopped = stop.clone();
    let setup = move || {
        // The report has nowhere to go from here; a slower focus thread still works.
        let _ = make_thread_urgent(Urgency::Throttled);
        let com = com();
        let hook = install(Box::new(move |_, window| {
            // Around `report` too, which can wait for Explorer.
            stopped.unless_stopped(|| {
                // A null id is a change to no window.
                let window = (window.0 != 0).then_some(window);
                // `report` may have waited for Explorer while the watch was dropped.
                if let Change::To(change) = report(filter, window)
                    && !stopped.is_stopped()
                {
                    on(change);
                }
            });
        }))?;
        // Unhooked, and `on` dropped, before COM ends: a tuple drops its fields in order.
        Ok((hook, com))
    };
    let (thread_id, thread) = spawn_loop_then("beals-focus", setup, first)?;
    Ok(Watch::new(
        WINEVENT,
        vec![],
        Box::new(move || stop.stop(|| quit(thread_id))),
        thread,
    ))
}

/// Asks for the foreground once a second, on thread `beals-focus`, and reports changes only.
fn start_poll(
    filter: FocusFilter,
    on: impl FnMut(Option<Focused>) + Send + 'static,
) -> io::Result<Watch> {
    // Dropping the sender (the watch's stop) ends the wait at once, so a drop doesn't wait out the
    // second.
    let (stop, stopped) = mpsc::channel::<()>();
    let thread = thread::Builder::new()
        .name("beals-focus".into())
        .spawn(move || {
            let _com = com();
            // A local, so that it drops before COM ends: the app may hold interface pointers in it.
            let mut on = on;
            let mut last = None;
            loop {
                if let Change::To(change) = report(filter, foreground())
                    && last.as_ref() != Some(&change)
                    // `report` may have waited for Explorer while the watch was dropped.
                    && stopped.try_recv() != Err(TryRecvError::Disconnected)
                {
                    last = Some(change.clone());
                    if guarded(|| on(change)).is_none() {
                        return;
                    }
                }
                if stopped.recv_timeout(POLL) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        })?;
    Ok(Watch::new(
        POLL_BACKEND,
        vec![],
        Box::new(move || drop(stop)),
        thread,
    ))
}

pub(crate) fn watch_focus(
    filter: FocusFilter,
    on: impl FnMut(Option<Focused>) + Send + 'static,
) -> Result<Watch, Unsupported> {
    let backend = FOCUS.get_or_probe(&[(WINEVENT, &probe_hook), (POLL_BACKEND, &|| Ok(()))])?;
    let started = if backend == WINEVENT {
        start_hook(filter, on)
    } else {
        start_poll(filter, on)
    };
    started.map_err(|e| Unsupported {
        tried: vec![(backend, e.to_string())],
    })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SetForegroundWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
        WS_VISIBLE,
    };
    use windows::core::w;

    use super::super::hook::tests::{ComOnDrop, null_hook, send};
    use super::super::list::own_com;
    use super::super::msgloop::tests::{
        drop_thread_messages, drops_during_the_callback, drops_itself_in_the_callback,
    };
    use super::*;

    /// Destroys its window on drop, on the thread that made it.
    struct Shown(HWND);

    impl Drop for Shown {
        fn drop(&mut self) {
            // SAFETY: the thread that made the window drops this, once.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn a_change_to_no_window_follows_the_filter() {
        assert_eq!(report(FocusFilter::All, None), Change::To(None));
        assert_eq!(report(FocusFilter::AppWindows, None), Change::Skip);
    }

    #[test]
    fn the_poll_backend_reports_the_first_reading_and_stops_at_once() {
        let (tx, rx) = mpsc::channel();
        let watch = start_poll(FocusFilter::All, move |f| {
            let _ = tx.send(f);
        })
        .unwrap();
        assert_eq!(watch.backend(), POLL_BACKEND);
        // The first reading is sent whatever is in front.
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
        let started = std::time::Instant::now();
        drop(watch);
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn a_panicking_callback_ends_the_poll_watch() {
        let watch = start_poll(FocusFilter::All, |_| panic!("the app's callback")).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while watch.is_running() {
            assert!(std::time::Instant::now() < deadline, "the watch still runs");
            thread::sleep(Duration::from_millis(10));
        }
        let started = std::time::Instant::now();
        drop(watch);
        assert!(started.elapsed() < Duration::from_millis(500));
    }

    /// The callback may hold interface pointers, so COM ends only after it is dropped.
    #[test]
    fn the_poll_thread_has_com_until_its_callback_is_dropped() {
        let (tx, rx) = mpsc::channel();
        let sender = ComOnDrop(tx);
        let watch = start_poll(FocusFilter::All, move |_| {
            let _ = sender.0.send(own_com().is_some());
        })
        .unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(true));
        drop(watch);
        assert_eq!(rx.iter().last(), Some(true));
    }

    /// The focus watch on a null hook, sent a change to no window once it runs: that reads nothing.
    fn started_hook(on: impl FnMut(Option<Focused>) + Send + 'static) -> Watch {
        let first = || assert!(send(0));
        start_hook_with(FocusFilter::All, on, |on| Ok(null_hook(on)), first).unwrap()
    }

    #[test]
    fn a_focus_watch_stops_though_its_callback_drops_the_quit_message() {
        let (tx, running) = mpsc::channel();
        let watch = started_hook(move |_| drop_thread_messages(&tx));
        drops_during_the_callback(watch, &running);
    }

    #[test]
    fn a_focus_watch_dropped_from_its_own_callback_ends_its_thread() {
        drops_itself_in_the_callback(|mut call| started_hook(move |_| call()));
    }

    /// A callback that doesn't return: the drop gives up at its limit, and the thread left behind
    /// ends once the call returns, dropping the callback while it still has COM.
    #[test]
    fn a_drop_leaves_a_blocked_callback_behind() {
        let (release, blocked) = mpsc::channel::<()>();
        let (running, started) = mpsc::channel();
        let (tx, dropped) = mpsc::channel();
        let captured = ComOnDrop(tx);
        let limit = Duration::from_millis(200);
        let watch = started_hook(move |_| {
            let _ = &captured;
            let _ = running.send(());
            let _ = blocked.recv();
        })
        .with_drop_limit(limit);
        started.recv_timeout(Duration::from_secs(2)).unwrap();
        let began = std::time::Instant::now();
        drop(watch);
        let took = began.elapsed();
        assert!(took >= limit && took < Duration::from_secs(1), "{took:?}");
        assert!(dropped.try_recv().is_err(), "dropped during the call");
        release.send(()).unwrap();
        assert_eq!(dropped.recv_timeout(Duration::from_secs(2)), Ok(true));
    }

    /// As for the poll thread: the callback may hold interface pointers.
    #[test]
    fn the_hook_thread_has_com_until_its_callback_is_dropped() {
        let (tx, rx) = mpsc::channel();
        let captured = ComOnDrop(tx);
        drop(started_hook(move |_| {
            let _ = captured.0.send(own_com().is_some());
        }));
        let seen: Vec<_> = rx.try_iter().collect();
        assert_eq!(seen.last(), Some(&true), "{seen:?}");
        assert!(seen.iter().all(|&com| com), "{seen:?}");
    }

    /// Takes focus: a person runs it with `BEALS_LIVE_FOCUS=1`. Shows a window of its own, brings
    /// it to the front and expects the watch to name this process.
    #[test]
    #[ignore = "live: takes focus (needs BEALS_LIVE_FOCUS=1)"]
    fn live_focus_follows_a_window_the_test_shows() {
        if std::env::var("BEALS_LIVE_FOCUS").as_deref() != Ok("1") {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let pid = Some(std::process::id());
        let _watch = watch_focus(FocusFilter::All, move |f| {
            if f.is_some_and(|f| f.app.is_some_and(|a| a.pid == pid)) {
                let _ = tx.send(());
            }
        })
        .unwrap();
        // The window lives on a thread that pumps messages, as a window needs.
        let (thread_id, thread) = spawn_loop("beals-test-window", || {
            // SAFETY: a built-in class and plain arguments; `Shown` destroys it on this thread.
            let window = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!("beals-platform focus test"),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    0,
                    0,
                    200,
                    100,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .map_err(super::super::io_error)?;
            let shown = Shown(window);
            // SAFETY: a plain call on the window this thread made.
            let _ = unsafe { SetForegroundWindow(window) };
            Ok(shown)
        })
        .unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5));
        quit(thread_id);
        thread.join().unwrap();
        got.expect("no focus event for this process within 5 s");
    }
}
