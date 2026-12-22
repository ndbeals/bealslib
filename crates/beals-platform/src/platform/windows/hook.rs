//! The `WinEvent` hook: window events from every process, on a thread that pumps messages (alt-tab
//! `list/thread.rs`, lghub-rs `focus_hook_win.rs`).
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::marker::PhantomData;
use std::rc::Rc;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    COINIT, COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MOVESIZEEND, GA_ROOT, GetAncestor, OBJID_WINDOW, PostQuitMessage,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::core::Owned;

use super::msgloop::{Stop, quit, spawn_loop_then};
use super::{io_error, window_id};
use crate::backend::WINDOWS;
use crate::watch::guarded;
use crate::{Unsupported, Watch, WindowEvent, WindowId};

/// The window events `WindowEvent` covers, as ranges.
const EVENTS: [(u32, u32); 6] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];

/// A hook's callback, and the events that arrived while it ran.
struct Delivery {
    on: RefCell<Box<dyn FnMut(u32, WindowId)>>,
    /// `None` once nothing more may be delivered: the callback panicked, or its hook was dropped.
    waiting: RefCell<Option<VecDeque<(u32, WindowId)>>>,
}

impl Delivery {
    fn new(on: Box<dyn FnMut(u32, WindowId)>) -> Rc<Delivery> {
        Rc::new(Delivery {
            on: RefCell::new(on),
            waiting: RefCell::new(Some(VecDeque::new())),
        })
    }

    /// Calls the callback with the event and then with those that arrive meanwhile, in order. While
    /// the callback runs it only queues the event, for the call that runs it. False once the
    /// callback has panicked.
    fn deliver(&self, event: u32, window: WindowId) -> bool {
        if let Some(waiting) = &mut *self.waiting.borrow_mut() {
            // A repeat takes the place of the one waiting, so a callback that pumps messages for a
            // long time comes back to each change once, and the queue grows only with new windows.
            waiting.retain(|&queued| queued != (event, window));
            waiting.push_back((event, window));
        }
        let Ok(mut on) = self.on.try_borrow_mut() else {
            return true;
        };
        // Known limit: while every call lets in another event, this doesn't return to the message
        // loop. Going on from a posted message instead could lose events: an app's own loop may
        // drop it.
        loop {
            // A statement of its own, so the queue isn't borrowed while the callback runs.
            let next = self
                .waiting
                .borrow_mut()
                .as_mut()
                .and_then(VecDeque::pop_front);
            let Some((event, window)) = next else {
                return true;
            };
            if guarded(|| on(event, window)).is_none() {
                self.stop();
                return false;
            }
        }
    }

    /// Drops what is queued, and every later event.
    fn stop(&self) {
        *self.waiting.borrow_mut() = None;
    }
}

thread_local! {
    /// The callback of each hook installed on this thread, by the hook's handle.
    static CALLBACKS: RefCell<HashMap<usize, Rc<Delivery>>> = RefCell::new(HashMap::new());
}

/// The `WindowEvent` a `WinEvent` becomes, or `None` for one it doesn't cover.
pub(crate) fn translate(event: u32) -> Option<fn(WindowId) -> WindowEvent> {
    let make: fn(WindowId) -> WindowEvent = match event {
        EVENT_SYSTEM_FOREGROUND => WindowEvent::Focused,
        EVENT_OBJECT_DESTROY | EVENT_OBJECT_HIDE => WindowEvent::Gone,
        EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW | EVENT_OBJECT_CLOAKED | EVENT_OBJECT_UNCLOAKED => {
            WindowEvent::Appeared
        }
        EVENT_OBJECT_NAMECHANGE => WindowEvent::TitleChanged,
        EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND | EVENT_SYSTEM_MOVESIZEEND => {
            WindowEvent::DetailsChanged
        }
        _ => return None,
    };
    Some(make)
}

/// Hooks each event range on the calling thread, which must pump messages; `on` runs there, from
/// its message loop, with each event of a top-level window (and a destroy of any window, and a
/// foreground change to no window, whose id is 0), and never re-entered: see
/// `WindowEventHook::install`. Out of context, so no code is loaded into other processes.
/// `skip_own` leaves out this process's windows. A panic in `on` posts `WM_QUIT` to this thread and
/// drops `on`'s later events.
pub(crate) fn install_hook(
    ranges: &[(u32, u32)],
    skip_own: bool,
    on: Box<dyn FnMut(u32, WindowId)>,
) -> io::Result<WindowEventHook> {
    let mut flags = WINEVENT_OUTOFCONTEXT;
    if skip_own {
        flags |= WINEVENT_SKIPOWNPROCESS;
    }
    let mut hooks = Vec::new();
    for &(first, last) in ranges {
        // SAFETY: out of context, so no module; `on_event` is a plain function that lives as long
        // as the process; 0, 0 asks for every process and thread.
        let hook = unsafe { SetWinEventHook(first, last, None, Some(on_event), 0, 0, flags) };
        if hook.is_invalid() {
            // The hooks so far unhook as `hooks` drops.
            return Err(io::Error::other("SetWinEventHook failed"));
        }
        // SAFETY: a new hook that only this `Owned` removes.
        hooks.push(unsafe { Owned::new(hook) });
    }
    // Out-of-context events only arrive while this thread pumps messages, so none came before now.
    Ok(WindowEventHook::of(hooks, on))
}

fn key(hook: &Owned<HWINEVENTHOOK>) -> usize {
    (**hook).0 as usize
}

/// Out of context, so Windows calls it on the hooking thread, from its message loop.
///
/// # Safety
/// Only Windows calls it, as a `WINEVENTPROC`.
unsafe extern "system" fn on_event(
    hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    // SAFETY: a plain query; a window closed since gives null, which drops the event.
    let top_level = || unsafe { GetAncestor(window, GA_ROOT) } == window;
    if !wanted(event, object, child, window, top_level) {
        return;
    }
    if !dispatch(hook.0 as usize, event, window_id(window.0 as isize)) {
        // SAFETY: plain call; posts WM_QUIT to this thread, which ends its message loop.
        unsafe { PostQuitMessage(0) };
    }
}

/// Whether an event reaches the callback: one about a window itself, not one of its parts, and
/// of a top-level window. Two events name no such window: a change of the foreground can name no
/// window (nothing is in front), and a destroyed window has no ancestor any more, so it isn't
/// checked. `top_level` is only asked when the rest doesn't decide.
fn wanted(
    event: u32,
    object: i32,
    child: i32,
    window: HWND,
    top_level: impl FnOnce() -> bool,
) -> bool {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF.cast_signed() {
        return false;
    }
    if window.is_invalid() {
        return event == EVENT_SYSTEM_FOREGROUND;
    }
    event == EVENT_OBJECT_DESTROY || top_level()
}

/// Gives the event to the callback of `hook`, if it still has one. False when app code panicked: the
/// thread's message loop should end. Never panics itself, since `on_event` can't let one through.
fn dispatch(hook: usize, event: u32, window: WindowId) -> bool {
    // As the thread ends its locals may be gone already: then there is nothing to call.
    let Some(delivery) = CALLBACKS
        .try_with(|callbacks| callbacks.borrow().get(&hook).cloned())
        .ok()
        .flatten()
    else {
        return true;
    };
    // `delivery` moves in, so it is dropped in there too: after a panic, or if the callback dropped
    // its own hook, that drops the callback, and what it captured is app code that can panic.
    guarded(move || {
        let fine = delivery.deliver(event, window);
        if !fine {
            let _ = CALLBACKS.try_with(|callbacks| {
                callbacks
                    .borrow_mut()
                    .retain(|_, d| !Rc::ptr_eq(d, &delivery));
            });
        }
        fine
    }) == Some(true)
}

/// Window events on the thread that installed it, until dropped. Not `Send`: the hook belongs to
/// that thread.
pub struct WindowEventHook(Vec<Owned<HWINEVENTHOOK>>, PhantomData<*const ()>);

impl WindowEventHook {
    /// Hooks every `WindowEvent` on the calling thread, which must pump messages; `on` runs there,
    /// from its message loop. Only top-level windows, never this process's own. A panic in `on`
    /// posts `WM_QUIT` to this thread, and `on` gets no more events.
    ///
    /// Windows can send events while `on` runs, if it pumps messages (a COM call on an STA thread
    /// does). They wait, and `on` gets them in order once it returns. An event that comes again
    /// while it waits is delivered once, at its latest place.
    ///
    /// # Errors
    /// The OS error when Windows refuses to install an event hook.
    pub fn install(mut on: impl FnMut(WindowEvent) + 'static) -> io::Result<WindowEventHook> {
        let on = move |event, window: WindowId| {
            if window.0 == 0 {
                return; // nothing in front: only the focus watch cares
            }
            if let Some(make) = translate(event) {
                on(make(window));
            }
        };
        install_hook(&EVENTS, true, Box::new(on))
    }

    /// Gives the events of `hooks`, new hooks of this thread, to `on`.
    fn of(hooks: Vec<Owned<HWINEVENTHOOK>>, on: Box<dyn FnMut(u32, WindowId)>) -> WindowEventHook {
        let delivery = Delivery::new(on);
        CALLBACKS.with_borrow_mut(|callbacks| {
            for hook in &hooks {
                callbacks.insert(key(hook), Rc::clone(&delivery));
            }
        });
        WindowEventHook(hooks, PhantomData)
    }
}

impl Drop for WindowEventHook {
    fn drop(&mut self) {
        // As the thread ends its locals may be gone already, and the callbacks with them. The
        // removed callbacks are dropped only after the borrow ends: they are the app's code, which
        // may own another hook.
        let removed = CALLBACKS.try_with(|callbacks| {
            let mut callbacks = callbacks.borrow_mut();
            let removed = self
                .0
                .iter()
                .filter_map(|hook| callbacks.remove(&key(hook)));
            removed.collect::<Vec<_>>()
        });
        // Dropped from inside its own callback, the hook still has events queued.
        for delivery in removed.iter().flatten() {
            delivery.stop();
        }
    }
}

/// Uninitializes COM on drop. The raw pointer marker makes it `!Send`: COM must be uninitialized on
/// the thread that initialized it.
pub(super) struct Com(PhantomData<*const ()>);

impl Com {
    pub(super) fn init(model: COINIT) -> io::Result<Com> {
        // SAFETY: plain arguments; `Com`, which can't leave this thread, undoes it.
        unsafe { CoInitializeEx(None, model) }
            .ok()
            .map_err(io_error)?;
        Ok(Com(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: matches the successful `CoInitializeEx` in `Com::init`, on the same thread, since
        // `Com` is `!Send`.
        unsafe { CoUninitialize() };
    }
}

/// A `WindowEventHook` on thread `beals-windows`, with COM (STA) there for the callback's reads.
pub(crate) fn watch_windows(
    on: impl FnMut(WindowEvent) + Send + 'static,
) -> Result<Watch, Unsupported> {
    let backend = WINDOWS.get_or_probe(&[("winevent", &|| Ok(()))])?;
    start(backend, on, WindowEventHook::install, || ()).map_err(|e| Unsupported {
        tried: vec![(backend, e.to_string())],
    })
}

/// `watch_windows` with the hook that `install` makes (a test's own calls nothing real), running
/// `first` before the first message.
fn start(
    backend: &'static str,
    mut on: impl FnMut(WindowEvent) + Send + 'static,
    install: impl FnOnce(Box<dyn FnMut(WindowEvent)>) -> io::Result<WindowEventHook> + Send + 'static,
    first: impl FnOnce() + Send + 'static,
) -> io::Result<Watch> {
    let stop = Stop::default();
    let stopped = stop.clone();
    let setup = move || {
        let com = Com::init(COINIT_APARTMENTTHREADED)?;
        let on = move |event| stopped.unless_stopped(|| on(event));
        // Unhooked, and `on` dropped, before COM ends: a tuple drops its fields in order.
        Ok((install(Box::new(on))?, com))
    };
    let (thread_id, thread) = spawn_loop_then("beals-windows", setup, first)?;
    Ok(Watch::new(
        backend,
        vec![],
        Box::new(move || stop.stop(|| quit(thread_id))),
        thread,
    ))
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::mpsc;

    use windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_CAPTURESTART;

    use super::super::list::own_com;
    use super::super::msgloop::spawn_loop;
    use super::super::msgloop::tests::{
        drop_thread_messages, drops_during_the_callback, drops_itself_in_the_callback,
    };
    use super::*;

    /// Says on drop whether its thread still has COM.
    pub(in super::super) struct ComOnDrop(pub(in super::super) mpsc::Sender<bool>);

    impl Drop for ComOnDrop {
        fn drop(&mut self) {
            let _ = self.0.send(own_com().is_some());
        }
    }

    /// The window watch on a null hook, sent one event once it runs.
    fn started(on: impl FnMut(WindowEvent) + Send + 'static) -> Watch {
        let install = |mut on: Box<dyn FnMut(WindowEvent)>| {
            Ok(null_hook(move |_, window| on(WindowEvent::Gone(window))))
        };
        start("test", on, install, || assert!(send(1))).unwrap()
    }

    #[test]
    fn a_window_watch_stops_though_its_callback_drops_the_quit_message() {
        let (tx, running) = mpsc::channel();
        let watch = started(move |_| drop_thread_messages(&tx));
        drops_during_the_callback(watch, &running);
    }

    #[test]
    fn a_window_watch_dropped_from_its_own_callback_ends_its_thread() {
        drops_itself_in_the_callback(|mut call| started(move |_| call()));
    }

    /// The callback may hold interface pointers, so COM ends only after it is dropped.
    #[test]
    fn the_window_thread_has_com_until_its_callback_is_dropped() {
        let (tx, rx) = mpsc::channel();
        let captured = ComOnDrop(tx);
        drop(started(move |_| {
            let _ = &captured;
        }));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true]);
    }

    /// An app's callback may own another hook, whose drop needs the callbacks too.
    #[test]
    fn a_callback_is_dropped_after_the_callbacks_are_released() {
        struct OwnsAHook;
        impl Drop for OwnsAHook {
            fn drop(&mut self) {
                CALLBACKS.with_borrow_mut(|_| {});
            }
        }
        let owned = OwnsAHook;
        let hook = null_hook(move |_, _| {
            let _ = &owned;
        });
        drop(hook);
        assert!(CALLBACKS.with_borrow(HashMap::is_empty));
    }

    /// `on` under the null hook, which Windows never calls and never unhooks: tests `send` to it.
    pub(in super::super) fn null_hook(on: impl FnMut(u32, WindowId) + 'static) -> WindowEventHook {
        // SAFETY: a null hook, which is never unhooked.
        let hook = unsafe { Owned::new(HWINEVENTHOOK::default()) };
        WindowEventHook::of(vec![hook], Box::new(on))
    }

    /// An event of window `n`, as `on_event` passes it on.
    pub(in super::super) fn send(n: isize) -> bool {
        dispatch(0, EVENT_OBJECT_DESTROY, window_id(n))
    }

    type Log = Rc<RefCell<Vec<u64>>>;

    #[test]
    fn events_that_arrive_during_a_call_follow_it_in_order() {
        let log = Log::default();
        let seen = Rc::clone(&log);
        let _hook = null_hook(move |_, window| {
            seen.borrow_mut().push(window.0);
            match window.0 {
                1 => assert!(send(2) && send(3)),
                // Arrives while the waiting ones are delivered.
                2 => assert!(send(4)),
                _ => {}
            }
            // Never re-entered: an event's own log entries stay together.
            seen.borrow_mut().push(window.0);
        });
        assert!(send(1));
        assert_eq!(*log.borrow(), [1, 1, 2, 2, 3, 3, 4, 4]);
        assert!(send(5));
        assert_eq!(log.borrow()[8..], [5, 5]);
    }

    #[test]
    fn a_repeat_replaces_the_one_waiting() {
        let log = Log::default();
        let seen = Rc::clone(&log);
        let _hook = null_hook(move |_, window| {
            seen.borrow_mut().push(window.0);
            if window.0 == 1 {
                assert!([2, 3, 2].into_iter().all(send));
            }
        });
        assert!(send(1));
        assert_eq!(*log.borrow(), [1, 3, 2]);
    }

    #[test]
    fn nothing_is_delivered_after_a_panic() {
        let log = Log::default();
        let seen = Rc::clone(&log);
        let _hook = null_hook(move |_, window| {
            seen.borrow_mut().push(window.0);
            assert!(send(2));
            panic!("the app's callback");
        });
        assert!(!send(1), "the loop should end");
        assert!(send(3));
        assert_eq!(*log.borrow(), [1]);
        assert_eq!(Rc::strong_count(&log), 1, "the callback should be gone");
    }

    #[test]
    fn a_hook_dropped_in_its_own_callback_delivers_nothing_more() {
        let log = Log::default();
        let seen = Rc::clone(&log);
        let slot: Rc<RefCell<Option<WindowEventHook>>> = Rc::default();
        let own = Rc::clone(&slot);
        let hook = null_hook(move |_, window| {
            seen.borrow_mut().push(window.0);
            assert!(send(2));
            drop(own.take());
            assert!(send(3));
        });
        *slot.borrow_mut() = Some(hook);
        assert!(send(1) && send(4));
        assert_eq!(*log.borrow(), [1]);
        assert_eq!(Rc::strong_count(&log), 1, "the callback should be gone");
    }

    /// Such a callback is dropped inside the call Windows made, where a panic would abort.
    #[test]
    fn a_panic_as_the_callback_is_dropped_is_caught() {
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("the app's drop");
            }
        }
        let slot: Rc<RefCell<Option<WindowEventHook>>> = Rc::default();
        let own = Rc::clone(&slot);
        let owned = PanicsOnDrop;
        let hook = null_hook(move |_, _| {
            let _ = &owned;
            drop(own.take());
        });
        *slot.borrow_mut() = Some(hook);
        assert!(!send(1), "the loop should end");
    }

    /// The panic reaches the thread's message loop through `on_event`, as Windows calls it, and ends
    /// the loop; the null hook means no real event hook is installed.
    #[test]
    fn a_panicking_callback_ends_the_hook_thread() {
        let (_, thread) = spawn_loop("beals-test-hook", || {
            let hook = null_hook(|_, _| panic!("the app's callback"));
            // SAFETY: the call Windows makes, on the hooking thread; a destroy of a made-up window
            // needs no ancestor lookup, and the null hook is the one installed above.
            unsafe {
                on_event(
                    HWINEVENTHOOK::default(),
                    EVENT_OBJECT_DESTROY,
                    HWND(1 as _),
                    OBJID_WINDOW.0,
                    CHILDID_SELF.cast_signed(),
                    0,
                    0,
                );
            }
            Ok(hook)
        })
        .unwrap();
        let watch = Watch::new("test", vec![], Box::new(|| {}), thread);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while watch.is_running() {
            assert!(
                std::time::Instant::now() < deadline,
                "the thread still runs"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        drop(watch);
    }

    /// Each rule of `on_event`'s filter, with `top_level` asked only when the rest doesn't decide.
    #[test]
    fn the_filter_passes_top_level_windows_and_two_special_cases() {
        let window = HWND(1 as _);
        let null = HWND::default();
        let (win, own) = (OBJID_WINDOW.0, CHILDID_SELF.cast_signed());
        let never = || -> bool { panic!("top_level should not be asked") };
        let show = EVENT_OBJECT_SHOW;
        assert!(wanted(show, win, own, window, || true));
        assert!(!wanted(show, win, own, window, || false), "a child window");
        assert!(
            !wanted(show, win + 1, own, window, never),
            "not the window itself"
        );
        assert!(!wanted(show, win, own + 1, window, never), "a part of it");
        assert!(!wanted(show, win, own, null, never), "no window");
        assert!(
            wanted(EVENT_SYSTEM_FOREGROUND, win, own, null, never),
            "nothing in front"
        );
        assert!(wanted(EVENT_SYSTEM_FOREGROUND, win, own, window, || true));
        assert!(
            wanted(EVENT_OBJECT_DESTROY, win, own, window, never),
            "gone has no ancestor"
        );
        assert!(!wanted(EVENT_OBJECT_DESTROY, win, own, null, never));
        assert!(!wanted(EVENT_SYSTEM_FOREGROUND, win + 1, own, null, never));
    }

    #[test]
    fn each_window_event_translates() {
        use WindowEvent::*;
        let id = window_id(0x1234);
        let as_event = |event| translate(event).map(|f| f(id));
        assert_eq!(as_event(EVENT_SYSTEM_FOREGROUND), Some(Focused(id)));
        assert_eq!(as_event(EVENT_OBJECT_DESTROY), Some(Gone(id)));
        assert_eq!(as_event(EVENT_OBJECT_HIDE), Some(Gone(id)));
        assert_eq!(as_event(EVENT_OBJECT_CREATE), Some(Appeared(id)));
        assert_eq!(as_event(EVENT_OBJECT_SHOW), Some(Appeared(id)));
        assert_eq!(as_event(EVENT_OBJECT_CLOAKED), Some(Appeared(id)));
        assert_eq!(as_event(EVENT_OBJECT_UNCLOAKED), Some(Appeared(id)));
        assert_eq!(as_event(EVENT_OBJECT_NAMECHANGE), Some(TitleChanged(id)));
        assert_eq!(
            as_event(EVENT_SYSTEM_MINIMIZESTART),
            Some(DetailsChanged(id))
        );
        assert_eq!(as_event(EVENT_SYSTEM_MINIMIZEEND), Some(DetailsChanged(id)));
        assert_eq!(as_event(EVENT_SYSTEM_MOVESIZEEND), Some(DetailsChanged(id)));
        assert_eq!(as_event(EVENT_SYSTEM_CAPTURESTART), None);
    }
}
