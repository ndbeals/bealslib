//! The `WinEvent` hook: window events from every process, on a thread that pumps messages (alt-tab
//! `list/thread.rs`, lghub-rs `focus_hook_win.rs`).
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::marker::PhantomData;
use std::rc::Rc;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MOVESIZEEND, GA_ROOT, GetAncestor, OBJID_WINDOW, PostQuitMessage,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::core::Owned;

use super::msgloop::{quit, spawn_loop};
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

type Callback = Rc<RefCell<Box<dyn FnMut(u32, WindowId)>>>;

thread_local! {
    /// The callback of each hook installed on this thread, by the hook's handle.
    static CALLBACKS: RefCell<HashMap<usize, Callback>> = RefCell::new(HashMap::new());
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
/// foreground change to no window, whose id is 0). Out of
/// context, so no code is loaded into other processes. `skip_own` leaves out this process's
/// windows. Dropping the hooks unhooks them. A panic in `on` posts `WM_QUIT` to this thread and
/// drops `on`'s later events.
pub(crate) fn install_hook(
    ranges: &[(u32, u32)],
    skip_own: bool,
    on: Box<dyn FnMut(u32, WindowId)>,
) -> io::Result<Vec<Owned<HWINEVENTHOOK>>> {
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
    let on: Callback = Rc::new(RefCell::new(on));
    CALLBACKS.with_borrow_mut(|callbacks| {
        for hook in &hooks {
            callbacks.insert(key(hook), Rc::clone(&on));
        }
    });
    Ok(hooks)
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
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF.cast_signed() {
        return;
    }
    // A change of the foreground can name no window: nothing is in front. Any other event needs
    // one, and only top-level windows count. A destroyed window has no ancestor any more, so
    // it isn't checked.
    let nothing_in_front = window.is_invalid() && event == EVENT_SYSTEM_FOREGROUND;
    // SAFETY: a plain query; a window closed since gives null, which drops the event.
    let top_level =
        || event == EVENT_OBJECT_DESTROY || unsafe { GetAncestor(window, GA_ROOT) } == window;
    if !nothing_in_front && (window.is_invalid() || !top_level()) {
        return;
    }
    // As the thread ends its locals may be gone already: then there is nothing to call.
    let Some(on) = CALLBACKS
        .try_with(|callbacks| callbacks.borrow().get(&(hook.0 as usize)).cloned())
        .ok()
        .flatten()
    else {
        return;
    };
    // An event that arrives while `on` runs (if it pumps messages itself) is dropped.
    let Ok(mut f) = on.try_borrow_mut() else {
        return;
    };
    let window = window_id(window.0 as isize);
    if guarded(|| (*f)(event, window)).is_none() {
        drop(f);
        let _ = CALLBACKS
            .try_with(|callbacks| callbacks.borrow_mut().retain(|_, c| !Rc::ptr_eq(c, &on)));
        // SAFETY: plain call; posts WM_QUIT to this thread, which ends its message loop.
        unsafe { PostQuitMessage(0) };
    }
}

/// Window events on the thread that installed it, until dropped. Not `Send`: the hook belongs to
/// that thread.
pub struct WindowEventHook(Vec<Owned<HWINEVENTHOOK>>);

impl WindowEventHook {
    /// Hooks every `WindowEvent` on the calling thread, which must pump messages; `on` runs there,
    /// from its message loop. Only top-level windows, never this process's own. A panic in `on`
    /// posts `WM_QUIT` to this thread, and `on` gets no more events.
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
        install_hook(&EVENTS, true, Box::new(on)).map(WindowEventHook)
    }
}

impl Drop for WindowEventHook {
    fn drop(&mut self) {
        // As the thread ends its locals may be gone already, and the callbacks with them. The
        // removed callbacks are dropped only after the borrow ends: they are the app's code, which
        // may own another hook.
        let _removed = CALLBACKS.try_with(|callbacks| {
            let mut callbacks = callbacks.borrow_mut();
            let removed = self.0.iter().map(|hook| callbacks.remove(&key(hook)));
            removed.collect::<Vec<_>>()
        });
    }
}

/// Uninitializes COM on drop. The raw pointer marker makes it `!Send`: COM must be uninitialized on
/// the thread that initialized it.
struct Com(PhantomData<*const ()>);

impl Com {
    fn init() -> io::Result<Com> {
        // SAFETY: plain arguments; `Com`, which can't leave this thread, undoes it.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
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
    let backend = WINDOWS.get_or_probe(&[("winevent", &|| Ok("winevent"))])?;
    let started = spawn_loop("beals-windows", move || {
        let com = Com::init()?;
        // Unhooked before COM ends: a tuple drops its fields in order.
        Ok((WindowEventHook::install(on)?, com))
    });
    let (thread_id, thread) = started.map_err(|e| Unsupported {
        tried: vec![(backend, e.to_string())],
    })?;
    Ok(Watch::new(
        backend,
        vec![],
        Box::new(move || quit(thread_id)),
        thread,
    ))
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_CAPTURESTART;

    use super::*;

    /// An app's callback may own another hook, whose drop needs the callbacks too.
    #[test]
    fn a_callback_is_dropped_after_the_callbacks_are_released() {
        struct OwnsAHook;
        impl Drop for OwnsAHook {
            fn drop(&mut self) {
                CALLBACKS.with_borrow_mut(|_| {});
            }
        }
        // SAFETY: a null hook, which is never unhooked.
        let hook = WindowEventHook(vec![unsafe { Owned::new(HWINEVENTHOOK::default()) }]);
        let owned = OwnsAHook;
        let on: Box<dyn FnMut(u32, WindowId)> = Box::new(move |_, _| {
            let _ = &owned;
        });
        CALLBACKS.with_borrow_mut(|c| c.insert(key(&hook.0[0]), Rc::new(RefCell::new(on))));
        drop(hook);
        assert!(CALLBACKS.with_borrow(HashMap::is_empty));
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
