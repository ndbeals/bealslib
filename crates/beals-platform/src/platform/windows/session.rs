//! Lock, sleep, wake, the display and the end of the session, from a hidden window on thread
//! `beals-session` (PCPanel-rs `system_win.rs` and `session_win.rs`, lghub-rs's suspend wait).
//! A top-level window that is never shown: message-only windows get no power broadcasts and no
//! end of the session.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::marker::PhantomData;
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::StationsAndDesktops::{
    DESKTOP_CONTROL_FLAGS, DESKTOP_SWITCHDESKTOP, OpenInputDesktop,
};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, KillTimer,
    PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, PostMessageW, PostQuitMessage,
    RegisterClassW, SetTimer, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_ENDSESSION, WM_POWERBROADCAST,
    WM_QUERYENDSESSION, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WNDPROC, WS_OVERLAPPED,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::{Owned, PCWSTR, w};

use super::io_error;
use super::msgloop::{Stop, spawn_loop};
use crate::backend::SESSION;
use crate::watch::guarded;
use crate::{
    ENDING_HOLD_LIMIT, EventKind, Hold, SLEEP_HOLD_LIMIT, SessionEvent, Unsupported, Watch,
};

const TICK_ID: usize = 1;
const TICK: Duration = Duration::from_secs(1);
/// A wall-clock gap between ticks longer than this means the PC slept.
const CLOCK_JUMP: Duration = Duration::from_secs(10);
/// Equal input-desktop readings that make a lock change.
const CONFIRMATIONS: u8 = 3;
/// Ticks after a resume that read the lock state again, in case the first read failed.
const RESUME_RECHECKS: u8 = 5;
/// While polling, session notifications are retried every this many polls.
const RETRY_EVERY: u32 = 5;

static CLASS: Mutex<bool> = Mutex::new(false);

/// A window message the session window acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    Lock,
    Unlock,
    Suspend,
    Resume,
    PowerSetting,
    QueryEnd,
    /// True when the session really ends, false when the end was cancelled.
    End(bool),
    Tick,
}

/// What `msg` with `wparam` means to the session window; `None` leaves it to `DefWindowProcW`.
pub(crate) fn kind_of(msg: u32, wparam: usize) -> Option<Message> {
    use Message::{End, Lock, PowerSetting, QueryEnd, Resume, Suspend, Tick, Unlock};
    Some(match msg {
        WM_WTSSESSION_CHANGE => match u32::try_from(wparam) {
            Ok(WTS_SESSION_LOCK) => Lock,
            Ok(WTS_SESSION_UNLOCK) => Unlock,
            _ => return None,
        },
        WM_POWERBROADCAST => match u32::try_from(wparam) {
            Ok(PBT_APMSUSPEND) => Suspend,
            // On every wake. PBT_APMRESUMESUSPEND follows it when a user is there: not a second one.
            Ok(PBT_APMRESUMEAUTOMATIC) => Resume,
            Ok(PBT_POWERSETTINGCHANGE) => PowerSetting,
            _ => return None,
        },
        WM_QUERYENDSESSION => QueryEnd,
        WM_ENDSESSION => End(wparam != 0),
        WM_TIMER if wparam == TICK_ID => Tick,
        _ => return None,
    })
}

/// The window thread's state; the window procedure reaches it here.
struct Window {
    /// `None` once it has panicked.
    on: Option<Box<dyn FnMut(SessionEvent)>>,
    /// The sleep and ending hold limits.
    limits: (Duration, Duration),
    /// Some while session notifications aren't registered and the input desktop is polled.
    lock_poll: Option<LockPoll>,
    polls: u32,
    display: Option<Owned<HPOWERNOTIFY>>,
    /// Whether the clock told of the last wake: its message, if it still comes, isn't a new one.
    woke_by_clock: bool,
    /// Whether the display state's first message, which only reports the state at registration,
    /// has come.
    display_seen: bool,
    last_tick: SystemTime,
    recheck: Recheck,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// A hidden top-level window of this thread, destroyed on drop. The marker makes it `!Send`: only
/// the thread that made a window can destroy it.
pub(super) struct Hidden(HWND, PhantomData<*const ()>);

impl Hidden {
    /// Creates a window of `class`, which is registered with `proc` unless `registered` says that
    /// it was.
    ///
    /// # Safety
    /// `class` is a NUL-terminated string that lives as long as the process, and `proc` is sound
    /// to call with any message Windows sends to a window of this thread.
    pub(super) unsafe fn create(
        class: PCWSTR,
        registered: &Mutex<bool>,
        proc: WNDPROC,
    ) -> io::Result<Hidden> {
        // SAFETY: a null name asks for this executable's own module; no pointers are passed.
        let instance = unsafe { GetModuleHandleW(None) }.map_err(io_error)?;
        // Held while registering, so a second thread waits for the class instead of failing.
        let mut registered = registered.lock().unwrap_or_else(PoisonError::into_inner);
        if !*registered {
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            };
            // SAFETY: `wc` is a live, initialised WNDCLASSW; the caller vouches for its name and
            // its procedure.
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
        Ok(Hidden(hwnd, PhantomData))
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.0
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        // SAFETY: the thread that made the window drops this, once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Ends the thread of a watch's window. A message of our own: other programs post `WM_CLOSE` to all
/// of an app's windows to close it, and the app may live on.
const STOP: u32 = WM_APP;

/// The watch's stop: asks the thread of window `hwnd` to end. A window message rather than a
/// thread `WM_QUIT`, which a modal loop in the app's callback would drop.
pub(super) fn post_stop(hwnd: isize) {
    // SAFETY: plain call; posting to a window that is gone just fails.
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut c_void)), STOP, WPARAM(0), LPARAM(0)) };
}

/// Ends the thread's message loop on `STOP`, and ignores `WM_CLOSE`, for which `DefWindowProcW`
/// would destroy the window. True when `msg` was one of them: the answer is 0.
pub(super) fn stop_or_close(msg: u32) -> bool {
    if msg == STOP {
        // SAFETY: plain call; sets this thread's quit flag.
        unsafe { PostQuitMessage(0) };
    }
    msg == STOP || msg == WM_CLOSE
}

/// The session window, kept on its thread: dropping it unregisters, then destroys the window.
struct Opened(Hidden);

impl Drop for Opened {
    fn drop(&mut self) {
        let hwnd = self.0.hwnd();
        let window = WINDOW.take();
        // SAFETY: `hwnd` is this thread's live window; a timer it never got just fails.
        let _ = unsafe { KillTimer(Some(hwnd), TICK_ID) };
        let Some(window) = window else { return };
        if window.lock_poll.is_none() {
            // SAFETY: `hwnd` is still alive (M24: unregistered before `Hidden` destroys it).
            let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
        }
        // Unregistered here, also before `Hidden` destroys the window.
        drop(window.display);
    }
}

/// Creates the window and registers for everything; returns it and the kinds it can't deliver.
fn open(
    limits: (Duration, Duration),
    on: Box<dyn FnMut(SessionEvent)>,
) -> io::Result<(Opened, Vec<EventKind>)> {
    // SAFETY: the name is a static literal, and `window_proc` takes any message Windows sends.
    let window =
        unsafe { Hidden::create(w!("beals-platform-session"), &CLASS, Some(window_proc)) }?;
    let opened = Opened(window);
    let hwnd = opened.0.hwnd();
    // Set before registering: the display's first message may come at once.
    WINDOW.set(Some(Window::new(limits, on)));
    let polling = !register_sessions(hwnd);
    let mut missing = Vec::new();
    // SAFETY: `hwnd` is our live window, passed as the recipient DEVICE_NOTIFY_WINDOW_HANDLE asks
    // for; the GUID is a static the call only reads.
    let display = unsafe {
        RegisterPowerSettingNotification(
            HANDLE(hwnd.0),
            &GUID_CONSOLE_DISPLAY_STATE,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
    }
    .ok()
    // SAFETY: the call just returned this registration, and nothing else ends it.
    .map(|handle| unsafe { Owned::new(handle) });
    if display.is_none() {
        missing.push(EventKind::Display);
    }
    with_window(|w| {
        w.display = display;
        w.lock_poll = polling.then(LockPoll::default);
    });
    let tick_ms = u32::try_from(TICK.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: `hwnd` is our live window; no timer procedure, so WM_TIMER comes in the queue.
    let ticking = unsafe { SetTimer(Some(hwnd), TICK_ID, tick_ms, None) } != 0;
    if polling && !ticking {
        missing.push(EventKind::Lock);
    }
    Ok((opened, missing))
}

fn with_window(change: impl FnOnce(&mut Window)) {
    WINDOW.with_borrow_mut(|w| {
        if let Some(w) = w {
            change(w);
        }
    });
}

/// # Safety
/// Only Windows calls it, with a message for a window of this thread: `lparam` is what `msg` says
/// it is.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if stop_or_close(msg) {
        return LRESULT(0);
    }
    // try_borrow: a message sent while the state is borrowed (from inside the app's callback)
    // gets the default handling rather than a panic, which would abort here.
    let handled = kind_of(msg, wparam.0).and_then(|kind| {
        // Read here, so that nothing past this point handles a raw pointer.
        let display_on = if kind == Message::PowerSetting {
            // SAFETY: with PBT_POWERSETTINGCHANGE, lparam points to a setting that stays valid
            // until we return.
            unsafe { display_on(lparam.0 as *const POWERBROADCAST_SETTING) }
        } else {
            None
        };
        WINDOW.with(|cell| {
            let mut window = cell.try_borrow_mut().ok()?;
            Some(window.as_mut()?.handle(hwnd, kind, display_on))
        })
    });
    match handled {
        Some(result) => result,
        // SAFETY: forwarding a message our own window received, with its original arguments.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Whether the display is on, if `setting` is the display state; `None` for any other setting.
///
/// # Safety
/// `setting` is null, or points to an aligned setting whose header and `DataLength` bytes of
/// `Data` are readable during the call.
unsafe fn display_on(setting: *const POWERBROADCAST_SETTING) -> Option<bool> {
    if setting.is_null() {
        return None;
    }
    // Field by field, with no reference to the whole struct: that would also claim its padding
    // after `Data`, which a setting with little data doesn't have.
    // SAFETY: not null, so the caller promises a readable header.
    let guid = unsafe { (*setting).PowerSetting };
    // SAFETY: as above.
    let len = unsafe { (*setting).DataLength };
    if guid != GUID_CONSOLE_DISPLAY_STATE || len == 0 {
        return None;
    }
    // SAFETY: the setting has at least one byte of data.
    let state = unsafe { (*setting).Data[0] };
    // 0 off, 1 on, 2 dimmed.
    Some(state != 0)
}

impl Window {
    fn new(limits: (Duration, Duration), on: Box<dyn FnMut(SessionEvent)>) -> Window {
        Window {
            on: Some(on),
            limits,
            lock_poll: None,
            polls: 0,
            display: None,
            woke_by_clock: false,
            display_seen: false,
            last_tick: SystemTime::now(),
            recheck: Recheck::default(),
        }
    }

    /// `display_on` is what a `PowerSetting` message says about the display, if anything.
    fn handle(&mut self, hwnd: HWND, kind: Message, display_on: Option<bool>) -> LRESULT {
        use Message::{End, Lock, PowerSetting, QueryEnd, Resume, Suspend, Tick, Unlock};
        match kind {
            Lock => self.send(SessionEvent::Locked(true)),
            Unlock => {
                // The sign-in after a locked wake is the unlock the rechecks look for.
                self.recheck = Recheck(0);
                self.send(SessionEvent::Locked(false));
            }
            Suspend => {
                self.woke_by_clock = false;
                self.hold(SessionEvent::Sleeping, self.limits.0);
            }
            Resume => {
                if !std::mem::take(&mut self.woke_by_clock) {
                    self.resumed();
                }
            }
            PowerSetting => {
                if let Some(on) = display_on
                    && std::mem::replace(&mut self.display_seen, true)
                {
                    self.send(SessionEvent::DisplayOn(on));
                }
            }
            QueryEnd | End(false) => {}
            End(true) => self.hold(SessionEvent::Ending, self.limits.1),
            Tick => self.tick(hwnd),
        }
        // TRUE for power broadcasts and to always allow the end of the session; 0 otherwise.
        LRESULT(isize::from(matches!(
            kind,
            Suspend | Resume | PowerSetting | QueryEnd
        )))
    }

    /// Sends `make`'s event with a new hold, then keeps Windows waiting here, in the window
    /// procedure, until the app drops the hold or `limit` has passed since the event was sent
    /// (the callback's own time counts).
    fn hold(&mut self, make: fn(Hold) -> SessionEvent, limit: Duration) {
        let started = Instant::now();
        let (hold, release) = Hold::new();
        self.send(make(hold));
        release.wait(limit.saturating_sub(started.elapsed()));
    }

    /// Once a second: watches for a wall-clock jump (a wake whose message hasn't come), and polls the
    /// lock state while session notifications aren't registered.
    fn tick(&mut self, hwnd: HWND) {
        let now = SystemTime::now();
        let jumped = now
            .duration_since(self.last_tick)
            .is_ok_and(|gap| gap > CLOCK_JUMP);
        self.last_tick = now;
        if jumped {
            self.woke_by_clock = true;
            self.resumed();
        }

        if self.recheck.sample_if_pending(input_desktop_locked) {
            self.send(SessionEvent::Locked(false));
        }
        let Some(poll) = &mut self.lock_poll else {
            return;
        };
        let change = poll.sample(input_desktop_locked());
        let confirmed_locked = poll.confirmed;
        if let Some(locked) = change {
            self.send(SessionEvent::Locked(locked));
        }
        self.polls += 1;
        if self.polls.is_multiple_of(RETRY_EVERY) && register_sessions(hwnd) {
            self.lock_poll = None;
            // Session notifications take over and report only changes from here on, so a change
            // the poll hasn't confirmed yet is reported now.
            let locked = input_desktop_locked();
            if locked != confirmed_locked {
                self.send(SessionEvent::Locked(locked));
            }
        }
    }

    /// The PC woke up. Windows may have locked the session on the way to sleep, so the lock
    /// state is read again rather than assumed to be unchanged.
    fn resumed(&mut self) {
        self.send(SessionEvent::Woke);
        self.lock_read_after_wake(input_desktop_locked());
    }

    /// Reports the lock state `locked` read after a wake. A locked reading may be wrong, so it is
    /// read again on the next ticks; an unlocked one is reported at once and not repeated.
    fn lock_read_after_wake(&mut self, locked: bool) {
        if let Some(poll) = &mut self.lock_poll {
            poll.confirmed = locked;
            poll.streak = 0;
        }
        self.send(SessionEvent::Locked(locked));
        // A newer wake replaces what an older one left pending.
        self.recheck = Recheck(if locked { RESUME_RECHECKS } else { 0 });
        // The time asleep isn't a clock jump for the next tick: this wake has been reported.
        self.last_tick = SystemTime::now();
    }

    fn send(&mut self, event: SessionEvent) {
        let Some(on) = &mut self.on else { return };
        if guarded(|| on(event)).is_none() {
            // The thread ends (and unregisters); dropping the `Watch` still returns. What the
            // callback captured can panic too, as it is dropped.
            let on = self.on.take();
            let _ = guarded(move || drop(on));
            // SAFETY: plain call; sets this thread's quit flag.
            unsafe { PostQuitMessage(0) };
        }
    }
}

fn register_sessions(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` is our live window.
    unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok()
}

/// Whether the input desktop can't be opened, as when the secure lock-screen desktop is up.
fn input_desktop_locked() -> bool {
    // SAFETY: plain call, no pointers.
    match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP) } {
        Ok(desktop) => {
            // SAFETY: the call just returned this open handle, and nothing else closes it.
            drop(unsafe { Owned::new(desktop) });
            false
        }
        Err(_) => true,
    }
}

/// Lock changes from input-desktop readings. The reading also fails for a moment at logon, on
/// desktop switches and under UAC prompts, so a change needs equal readings in a row, and
/// "locked" is never reported before "unlocked" has been read once.
#[derive(Default)]
struct LockPoll {
    seen_unlocked: bool,
    /// The last state reported.
    confirmed: bool,
    streak: u8,
}

impl LockPoll {
    /// Takes one reading; returns the new state when it changes.
    fn sample(&mut self, locked: bool) -> Option<bool> {
        if !self.seen_unlocked {
            if locked {
                return None;
            }
            self.seen_unlocked = true;
        }
        if locked == self.confirmed {
            self.streak = 0;
            return None;
        }
        self.streak += 1;
        if self.streak < CONFIRMATIONS {
            return None;
        }
        self.confirmed = locked;
        self.streak = 0;
        Some(locked)
    }
}

/// After a resume, a few more readings: one unreadable read on an unlocked wake would otherwise
/// keep the lock state wrong until the next real change.
#[derive(Default)]
struct Recheck(u8);

impl Recheck {
    /// Takes one reading; true when it shows unlocked, which ends the rechecks.
    fn sample(&mut self, locked: bool) -> bool {
        if self.0 == 0 {
            return false;
        }
        self.0 -= 1;
        if locked {
            return false;
        }
        self.0 = 0;
        true
    }

    /// `sample` with `read()`, read only while a recheck is pending (M25).
    fn sample_if_pending(&mut self, read: impl FnOnce() -> bool) -> bool {
        self.0 != 0 && self.sample(read())
    }
}

const BACKEND: &str = "window";

/// The session window on thread `beals-session`, with hold limits `limits` (sleep, ending);
/// also returns the window's handle, for tests.
pub(crate) fn start_session(
    limits: (Duration, Duration),
    mut on: impl FnMut(SessionEvent) + Send + 'static,
) -> Result<(Watch, isize), Unsupported> {
    let failed = |e: io::Error| Unsupported {
        tried: vec![(BACKEND, e.to_string())],
    };
    let stop = Stop::default();
    let stopped = stop.clone();
    let (opened_tx, opened) = mpsc::channel();
    let (_, thread) = spawn_loop("beals-session", move || {
        let on = move |event| stopped.unless_stopped(|| on(event));
        let (window, missing) = open(limits, Box::new(on))?;
        let _ = opened_tx.send((window.0.hwnd().0 as isize, missing));
        Ok(window)
    })
    .map_err(failed)?;
    // Sent before the thread reported ready.
    let (hwnd, missing) = opened.recv().map_err(|e| failed(io::Error::other(e)))?;
    let stop = move || stop.stop(|| post_stop(hwnd));
    let watch = Watch::new(BACKEND, missing, Box::new(stop), thread);
    Ok((watch, hwnd))
}

pub(crate) fn watch_session(
    on: impl FnMut(SessionEvent) + Send + 'static,
) -> Result<Watch, Unsupported> {
    SESSION.get_or_probe(&[(BACKEND, &|| Ok(()))])?;
    start_session((SLEEP_HOLD_LIMIT, ENDING_HOLD_LIMIT), on).map(|(watch, _)| watch)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, PBT_APMRESUMESUSPEND, SendMessageW, UnregisterClassW,
    };

    use super::super::msgloop::tests::{
        drop_thread_messages, drops_during_the_callback, drops_itself_in_the_callback,
    };
    use super::*;

    const LIMITS: (Duration, Duration) = (Duration::from_millis(300), Duration::from_millis(300));
    const LOCK: usize = WTS_SESSION_LOCK as usize;

    /// Sends `msg` to a test's session window and returns its answer.
    fn send(hwnd: isize, msg: u32, wparam: usize) -> isize {
        // SAFETY: `hwnd` is a window a test started; SendMessageW waits for its window procedure,
        // and to a window that is gone it just returns 0.
        unsafe {
            SendMessageW(
                HWND(hwnd as *mut c_void),
                msg,
                Some(WPARAM(wparam)),
                Some(LPARAM(0)),
            )
        }
        .0
    }

    fn timed_send(hwnd: isize, msg: u32, wparam: usize) -> Duration {
        let started = Instant::now();
        send(hwnd, msg, wparam);
        started.elapsed()
    }

    /// A session watch whose events go to the returned receiver.
    fn started() -> (Watch, isize, mpsc::Receiver<SessionEvent>) {
        let (tx, rx) = mpsc::channel();
        let (watch, hwnd) = start_session(LIMITS, move |e| {
            let _ = tx.send(e);
        })
        .unwrap();
        (watch, hwnd, rx)
    }

    /// Drops `watch` on another thread; fails if that takes 2 s.
    fn drops_within_2s(watch: Watch) {
        let (done, dropped) = mpsc::channel();
        thread::spawn(move || {
            drop(watch);
            let _ = done.send(());
        });
        dropped
            .recv_timeout(Duration::from_secs(2))
            .expect("dropping the watch took over 2 s");
    }

    #[test]
    fn a_resume_rechecks_until_it_reads_unlocked() {
        let mut r = Recheck::default();
        assert!(!r.sample(false), "no resume, no recheck");
        r = Recheck(RESUME_RECHECKS);
        assert!(!r.sample(true));
        assert!(r.sample(false));
        assert!(!r.sample(false), "it stops once unlocked is reported");
        r = Recheck(RESUME_RECHECKS);
        for _ in 0..RESUME_RECHECKS {
            assert!(!r.sample(true));
        }
        assert!(!r.sample(false), "it gives up after five readings");
    }

    #[test]
    fn the_lock_poll_needs_three_readings_and_an_unlock_first() {
        let mut poll = LockPoll::default();
        for _ in 0..5 {
            assert_eq!(poll.sample(true), None, "never locked before unlocked");
        }
        assert_eq!(poll.sample(false), None);
        assert_eq!(poll.sample(true), None);
        assert_eq!(poll.sample(true), None);
        assert_eq!(poll.sample(false), None, "a blip resets the count");
        assert_eq!(poll.sample(true), None);
        assert_eq!(poll.sample(true), None);
        assert_eq!(poll.sample(true), Some(true));
        assert_eq!(poll.sample(true), None);
        assert_eq!(poll.sample(false), None);
        assert_eq!(poll.sample(false), None);
        assert_eq!(poll.sample(false), Some(false));
    }

    #[test]
    fn a_recheck_is_skipped_when_none_is_pending() {
        let mut reads = 0;
        let mut read = || {
            reads += 1;
            false
        };
        let mut r = Recheck::default();
        assert!(!r.sample_if_pending(&mut read));
        r = Recheck(RESUME_RECHECKS);
        assert!(r.sample_if_pending(&mut read));
        assert!(!r.sample_if_pending(&mut read));
        assert_eq!(reads, 1, "only the pending recheck reads the input desktop");
    }

    #[test]
    fn each_window_message_is_classified() {
        use Message::*;
        let power = |wparam| kind_of(WM_POWERBROADCAST, wparam as usize);
        assert_eq!(kind_of(WM_WTSSESSION_CHANGE, LOCK), Some(Lock));
        assert_eq!(
            kind_of(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize),
            Some(Unlock)
        );
        assert_eq!(power(PBT_APMSUSPEND), Some(Suspend));
        assert_eq!(power(PBT_APMRESUMEAUTOMATIC), Some(Resume));
        assert_eq!(power(PBT_APMRESUMESUSPEND), None, "follows the other one");
        assert_eq!(power(PBT_POWERSETTINGCHANGE), Some(PowerSetting));
        assert_eq!(kind_of(WM_QUERYENDSESSION, 0), Some(QueryEnd));
        assert_eq!(kind_of(WM_ENDSESSION, 0), Some(End(false)));
        assert_eq!(kind_of(WM_ENDSESSION, 1), Some(End(true)));
        assert_eq!(kind_of(WM_TIMER, TICK_ID), Some(Tick));
        assert_eq!(kind_of(WM_TIMER, TICK_ID + 1), None);
        assert_eq!(kind_of(WM_CLOSE, 0), None);
    }

    #[test]
    fn only_a_display_state_with_data_is_read() {
        let read = |guid, len, state| {
            let setting = POWERBROADCAST_SETTING {
                PowerSetting: guid,
                DataLength: len,
                Data: [state],
            };
            // SAFETY: a live setting with its one byte of data.
            unsafe { display_on(&raw const setting) }
        };
        assert_eq!(read(GUID_CONSOLE_DISPLAY_STATE, 1, 0), Some(false));
        assert_eq!(read(GUID_CONSOLE_DISPLAY_STATE, 1, 1), Some(true));
        assert_eq!(read(GUID_CONSOLE_DISPLAY_STATE, 1, 2), Some(true), "dimmed");
        assert_eq!(read(GUID_CONSOLE_DISPLAY_STATE, 0, 1), None);
        assert_eq!(read(Default::default(), 1, 1), None);
        // SAFETY: null is allowed.
        assert_eq!(unsafe { display_on(std::ptr::null()) }, None);
    }

    #[test]
    fn query_end_session_is_always_allowed() {
        let (_watch, hwnd, _events) = started();
        assert_eq!(send(hwnd, WM_QUERYENDSESSION, 0), 1);
    }

    #[test]
    fn a_cancelled_logoff_sends_nothing() {
        let (_watch, hwnd, events) = started();
        send(hwnd, WM_ENDSESSION, 0);
        assert!(events.recv_timeout(Duration::from_millis(200)).is_err());
    }

    /// Sends `msg` from another thread, takes the hold `held` finds in the events and drops it
    /// after 150 ms; the send must take that long and no longer than the limit.
    fn waits_for_the_hold(msg: u32, wparam: usize, held: fn(SessionEvent) -> Option<Hold>) {
        let (_watch, hwnd, events) = started();
        let sender = thread::spawn(move || timed_send(hwnd, msg, wparam));
        let taken = loop {
            let event = events
                .recv_timeout(Duration::from_secs(2))
                .expect("no hold");
            if let Some(found) = held(event) {
                break found;
            }
        };
        thread::sleep(Duration::from_millis(150));
        drop(taken);
        let took = sender.join().unwrap();
        assert!(
            took >= Duration::from_millis(150) && took < LIMITS.0,
            "{took:?}"
        );
    }

    #[test]
    fn logoff_waits_for_the_hold() {
        waits_for_the_hold(WM_ENDSESSION, 1, |e| match e {
            SessionEvent::Ending(hold) => Some(hold),
            _ => None,
        });
    }

    /// Longer than these tests wait, so only dropping the hold can end a wait.
    const PATIENT: (Duration, Duration) = (Duration::from_secs(10), Duration::from_secs(10));
    /// How long a test watches that nothing happens.
    const STILL: Duration = Duration::from_millis(200);

    /// Sends the end of the session to `hwnd` from another thread; the receiver hears once the window
    /// has answered, as Windows would.
    fn end_session(hwnd: isize) -> mpsc::Receiver<()> {
        let (answer, answered) = mpsc::channel();
        thread::spawn(move || {
            send(hwnd, WM_ENDSESSION, 1);
            let _ = answer.send(());
        });
        answered
    }

    /// beals-daemon's `Shutdown` takes the real hold: Windows waits while the daemon stops, and goes
    /// on once it has finished.
    #[test]
    fn a_shutdown_holds_the_end_of_the_session_until_it_has_finished() {
        let shutdown = beals_daemon::Shutdown::<&str>::default();
        let ending = shutdown.clone();
        let (asked, was_asked) = mpsc::channel();
        let (watch, hwnd) = start_session(PATIENT, move |event| {
            if let SessionEvent::Ending(hold) = event {
                ending.request_holding("session ending", hold);
                let _ = asked.send(());
            }
        })
        .unwrap();
        let answered = end_session(hwnd);
        was_asked
            .recv_timeout(Duration::from_secs(2))
            .expect("no shutdown was requested");
        assert!(shutdown.token().is_cancelled());
        assert_eq!(shutdown.reason(), Some("session ending"));
        assert!(
            answered.recv_timeout(STILL).is_err(),
            "Windows went on before the daemon had stopped"
        );
        shutdown.finished();
        answered
            .recv_timeout(Duration::from_secs(2))
            .expect("Windows still waits after the daemon has stopped");
        drops_within_2s(watch);
    }

    /// Why an app drops its hold before its `Watch`: the drop waits for the thread, which waits for
    /// the hold, or for the limit.
    #[test]
    fn dropping_a_watch_waits_for_a_hold_that_is_kept() {
        for (limits, release) in [(PATIENT, true), (LIMITS, false)] {
            let (tx, events) = mpsc::channel();
            let (watch, hwnd) = start_session(limits, move |e| {
                let _ = tx.send(e);
            })
            .unwrap();
            let started = Instant::now();
            let _answered = end_session(hwnd);
            let hold = loop {
                let event = events.recv_timeout(Duration::from_secs(2));
                if let SessionEvent::Ending(hold) = event.expect("no hold") {
                    break hold;
                }
            };
            let (done, dropped) = mpsc::channel();
            thread::spawn(move || {
                drop(watch);
                let _ = done.send(());
            });
            if release {
                assert!(dropped.recv_timeout(STILL).is_err(), "it didn't wait");
                drop(hold);
                dropped
                    .recv_timeout(Duration::from_secs(2))
                    .expect("it still waits without the hold");
            } else {
                dropped
                    .recv_timeout(Duration::from_secs(2))
                    .expect("it waits past the limit");
                assert!(
                    started.elapsed() >= limits.1,
                    "it didn't wait for the limit"
                );
                drop(hold);
            }
        }
    }

    #[test]
    fn sleep_waits_for_the_hold() {
        waits_for_the_hold(WM_POWERBROADCAST, PBT_APMSUSPEND as usize, |e| match e {
            SessionEvent::Sleeping(hold) => Some(hold),
            _ => None,
        });
    }

    #[test]
    fn each_hold_gives_up_at_its_own_limit() {
        let (sleep, ending) = (Duration::from_millis(200), Duration::from_millis(450));
        let mut kept = Vec::new();
        let (_watch, hwnd) = start_session((sleep, ending), move |e| kept.push(e)).unwrap();
        let took = timed_send(hwnd, WM_POWERBROADCAST, PBT_APMSUSPEND as usize);
        assert!(took >= sleep && took < ending, "sleep: {took:?}");
        let took = timed_send(hwnd, WM_ENDSESSION, 1);
        assert!(
            took >= ending && took < ending + Duration::from_millis(300),
            "ending: {took:?}"
        );
    }

    /// The callback's own time counts toward the limit: a callback that takes the whole limit
    /// and keeps the hold doesn't make Windows wait a second limit.
    #[test]
    fn the_callbacks_time_counts_toward_the_limit() {
        let mut kept = Vec::new();
        let (_watch, hwnd) = start_session(LIMITS, move |e| {
            thread::sleep(LIMITS.1);
            kept.push(e);
        })
        .unwrap();
        let took = timed_send(hwnd, WM_ENDSESSION, 1);
        // Without the fix it takes twice the limit (600 ms).
        assert!(
            took >= LIMITS.1 && took < LIMITS.1 + Duration::from_millis(200),
            "{took:?}"
        );
    }

    /// Reads the real lock state, changes nothing.
    #[test]
    fn waking_sends_woke_then_the_lock_state() {
        let (_watch, hwnd, events) = started();
        assert_eq!(
            send(hwnd, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize),
            1
        );
        assert!(matches!(events.try_recv(), Ok(SessionEvent::Woke)));
        assert!(matches!(events.try_recv(), Ok(SessionEvent::Locked(_))));
    }

    /// Sends `kinds` to a window's state alone, with the last tick an hour ago, and returns how many
    /// wakes it reported. Reads the real lock state, changes nothing.
    fn wakes(kinds: &[Message]) -> usize {
        let (tx, rx) = mpsc::channel();
        let on = move |event| {
            if matches!(event, SessionEvent::Woke) {
                let _ = tx.send(());
            }
        };
        let mut window = Window::new(LIMITS, Box::new(on));
        window.last_tick -= Duration::from_hours(1);
        for &kind in kinds {
            window.handle(HWND::default(), kind, None);
        }
        rx.try_iter().count()
    }

    /// A window that took the lock reading `locked` after a wake, and what it has sent.
    fn after_a_wake_reading(locked: bool) -> (Window, Rc<RefCell<Vec<String>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&events);
        let on = move |e| seen.borrow_mut().push(format!("{e:?}"));
        let mut window = Window::new(LIMITS, Box::new(on));
        window.lock_read_after_wake(locked);
        (window, events)
    }

    /// The tick would read the real input desktop if a recheck were pending, and send a second
    /// `Locked(false)` if it were unlocked.
    #[test]
    fn an_unlocked_wake_reports_unlocked_once() {
        let (mut window, events) = after_a_wake_reading(false);
        assert_eq!(window.recheck.0, 0);
        window.handle(HWND::default(), Message::Tick, None);
        assert_eq!(*events.borrow(), ["Locked(false)"]);
    }

    /// A locked wake leaves rechecks pending; the next wake, reading unlocked, ends them.
    #[test]
    fn an_unlocked_wake_ends_the_rechecks_of_a_locked_one() {
        let (mut window, events) = after_a_wake_reading(true);
        window.lock_read_after_wake(false);
        assert_eq!(window.recheck.0, 0);
        window.handle(HWND::default(), Message::Tick, None);
        assert_eq!(*events.borrow(), ["Locked(true)", "Locked(false)"]);
    }

    /// The user signs in while rechecks are pending: the unlock is reported, and the rechecks end.
    #[test]
    fn an_unlock_ends_the_rechecks_of_a_locked_wake() {
        let (mut window, events) = after_a_wake_reading(true);
        window.handle(HWND::default(), Message::Unlock, None);
        window.handle(HWND::default(), Message::Tick, None);
        assert_eq!(*events.borrow(), ["Locked(true)", "Locked(false)"]);
    }

    #[test]
    fn a_locked_wake_is_rechecked() {
        let (window, events) = after_a_wake_reading(true);
        assert_eq!(window.recheck.0, RESUME_RECHECKS);
        assert_eq!(*events.borrow(), ["Locked(true)"]);
    }

    #[test]
    fn a_wake_is_reported_once() {
        use Message::{Resume, Suspend, Tick};
        assert_eq!(
            wakes(&[Suspend, Resume, Tick]),
            1,
            "the message, then a tick"
        );
        assert_eq!(wakes(&[Tick, Tick]), 1, "no message: the clock tells");
        assert_eq!(wakes(&[Tick, Resume, Tick]), 1, "the message comes late");
        assert_eq!(wakes(&[Tick, Suspend, Resume]), 2, "asleep again");
        assert_eq!(
            wakes(&[Tick, Resume, Resume]),
            2,
            "a late one, then a new one"
        );
    }

    /// What another program posts to close an app, which may well live on.
    #[test]
    fn a_close_from_another_program_changes_nothing() {
        let (watch, hwnd, events) = started();
        assert_eq!(send(hwnd, WM_CLOSE, 0), 0);
        send(hwnd, WM_WTSSESSION_CHANGE, LOCK);
        assert!(matches!(events.try_recv(), Ok(SessionEvent::Locked(true))));
        drops_within_2s(watch);
    }

    /// A class of that name exists already: an error, not that class's window procedure.
    #[test]
    fn a_failed_class_registration_is_tried_again() {
        const NAME: PCWSTR = w!("beals-platform-test-class");
        const ERROR_CLASS_ALREADY_EXISTS: i32 = 1410;
        let (other, ours) = (Mutex::new(false), Mutex::new(false));
        // SAFETY: the name is a static literal, and `window_proc` takes any message.
        let create = |registered| unsafe { Hidden::create(NAME, registered, Some(window_proc)) };
        drop(create(&other).unwrap());
        let failed = create(&ours).err().unwrap();
        assert_eq!(failed.raw_os_error(), Some(ERROR_CLASS_ALREADY_EXISTS));
        // SAFETY: the class's only window is gone.
        unsafe { UnregisterClassW(NAME, None) }.unwrap();
        create(&ours).unwrap();
        create(&ours).unwrap();
    }

    #[test]
    fn two_session_watches_run_at_once() {
        let (a, a_hwnd, a_events) = started();
        let (b, b_hwnd, b_events) = started();
        send(a_hwnd, WM_WTSSESSION_CHANGE, LOCK);
        send(b_hwnd, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize);
        assert!(matches!(
            a_events.try_recv(),
            Ok(SessionEvent::Locked(true))
        ));
        assert!(matches!(
            b_events.try_recv(),
            Ok(SessionEvent::Locked(false))
        ));
        assert!(a_events.try_recv().is_err() && b_events.try_recv().is_err());
        drops_within_2s(a);
        drops_within_2s(b);
        let (c, _, _) = started();
        drops_within_2s(c);
    }

    #[test]
    fn a_panicking_callback_ends_only_its_watch() {
        let (watch, hwnd) = start_session(LIMITS, |_| panic!("the app's callback")).unwrap();
        assert!(watch.is_running());
        send(hwnd, WM_WTSSESSION_CHANGE, LOCK);
        let deadline = Instant::now() + Duration::from_secs(2);
        while watch.is_running() {
            assert!(Instant::now() < deadline, "the watch still runs");
            thread::sleep(Duration::from_millis(10));
        }
        drops_within_2s(watch);
    }

    /// What the callback captured is the app's code too, and no panic may leave the window procedure.
    #[test]
    fn a_panic_while_dropping_a_panicked_callback_ends_only_its_watch() {
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("the captured value's drop");
            }
        }
        let captured = PanicsOnDrop;
        let on = move |_| {
            let _ = &captured;
            panic!("the app's callback")
        };
        let (watch, hwnd) = start_session(LIMITS, on).unwrap();
        send(hwnd, WM_WTSSESSION_CHANGE, LOCK);
        drops_within_2s(watch);
    }

    #[test]
    fn a_session_watch_stops_though_its_callback_drops_the_quit_message() {
        let (tx, running) = mpsc::channel();
        let (watch, hwnd) = start_session(LIMITS, move |_| drop_thread_messages(&tx)).unwrap();
        thread::spawn(move || send(hwnd, WM_WTSSESSION_CHANGE, LOCK));
        drops_during_the_callback(watch, &running);
    }

    #[test]
    fn a_session_watch_dropped_from_its_own_callback_ends_its_thread() {
        drops_itself_in_the_callback(|mut call| {
            let (watch, hwnd) = start_session(LIMITS, move |_| call()).unwrap();
            thread::spawn(move || send(hwnd, WM_WTSSESSION_CHANGE, LOCK));
            watch
        });
    }

    #[test]
    fn a_watch_dropped_from_its_own_callback_stops() {
        let slot: Arc<Mutex<Option<Watch>>> = Arc::default();
        let in_callback = Arc::clone(&slot);
        let (called, was_called) = mpsc::channel();
        let (watch, hwnd) = start_session(LIMITS, move |_| {
            drop(in_callback.lock().unwrap().take());
            let _ = called.send(());
        })
        .unwrap();
        *slot.lock().unwrap() = Some(watch);
        send(hwnd, WM_WTSSESSION_CHANGE, LOCK);
        was_called
            .recv_timeout(Duration::from_secs(2))
            .expect("the callback deadlocked");
        let deadline = Instant::now() + Duration::from_secs(2);
        // SAFETY: a plain query; a window that is gone gives false.
        while unsafe { IsWindow(Some(HWND(hwnd as *mut c_void))) }.as_bool() {
            assert!(
                Instant::now() < deadline,
                "the watch's window is still open"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
