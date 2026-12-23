//! Windows: a high-resolution waitable timer, and a threadpool wait that wakes the task.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CloseThreadpoolWait,
    CreateThreadpoolWait, CreateWaitableTimerExW, DisassociateCurrentThreadFromCallback,
    PTP_CALLBACK_INSTANCE, PTP_WAIT, SetThreadpoolWait, SetWaitableTimerEx, TIMER_ALL_ACCESS,
    WaitForThreadpoolWaitCallbacks,
};
use windows::core::PCWSTR;

/// Not a `Notify`: that would wake a leaked sleep, still in its queue, instead of the current one.
#[derive(Default)]
struct WaitState {
    fired: bool,
    waker: Option<Waker>,
}

fn lock(state: &Mutex<WaitState>) -> MutexGuard<'_, WaitState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct NativeTimer {
    handle: HANDLE,
    wait: PTP_WAIT,
    /// From `Box::into_raw`, shared with `on_wait`. Freed in `Drop`, once no callback can run.
    state: *mut Mutex<WaitState>,
}

// SAFETY: any thread may use and close the timer and the wait object, and the state is `Send` and
// `Sync`.
unsafe impl Send for NativeTimer {}

unsafe extern "system" fn on_wait(
    instance: PTP_CALLBACK_INSTANCE,
    context: *mut c_void,
    _wait: PTP_WAIT,
    _wait_result: u32,
) {
    // SAFETY: `context` is `NativeTimer::state`, which `Drop` frees only after the last callback has
    // returned or left with the call below. Nobody makes a `&mut` to it before that.
    let state = unsafe { &*context.cast::<Mutex<WaitState>>() };
    let waker = {
        let mut state = lock(state);
        state.fired = true;
        state.waker.take()
    };
    // From here on `disarm` doesn't wait for this callback, so a waker that polls or drops the sleep
    // right here can't deadlock.
    // SAFETY: `instance` is this callback's own, and `state` isn't used after this.
    unsafe { DisassociateCurrentThreadFromCallback(instance) };
    if let Some(waker) = waker {
        waker.wake();
    }
}

impl NativeTimer {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name, so no pointer has to stay valid.
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, // auto-reset, as the manual flag is off
                TIMER_ALL_ACCESS.0,
            )
        }?;

        let state = Box::into_raw(Box::new(Mutex::new(WaitState::default())));

        // SAFETY: `on_wait` has the callback's signature, and `state` outlives the wait object (see
        // `Drop`).
        match unsafe { CreateThreadpoolWait(Some(on_wait), Some(state.cast()), None) } {
            Ok(wait) => Ok(NativeTimer {
                handle,
                wait,
                state,
            }),
            Err(err) => {
                // SAFETY: the handle was made above, and nothing else has it.
                let _ = unsafe { CloseHandle(handle) };
                // SAFETY: from `Box::into_raw` above. There is no wait object, so no callback has it.
                drop(unsafe { Box::from_raw(state) });
                Err(err.into())
            }
        }
    }

    pub(crate) async fn sleep_for(&mut self, duration: Duration) -> io::Result<()> {
        // In units of 100 ns, rounded up; negative means from now.
        let ticks = i64::try_from(duration.as_nanos().div_ceil(100)).map_err(io::Error::other)?;
        let due_time = -ticks;

        let armed = Armed(self);
        // For a sleep that was leaked: its callback must not end this one.
        armed.0.disarm();
        // SAFETY: `state` is freed only when the `NativeTimer` is dropped, and `armed` borrows it.
        let state = unsafe { &*armed.0.state };
        *lock(state) = WaitState::default();

        // Before the wait below: setting the timer also clears an expiry that a cancelled sleep left
        // unseen, which the wait would take for this one.
        // SAFETY: `handle` is our open timer, and `due_time` lives through the call.
        unsafe { SetWaitableTimerEx(armed.0.handle, &due_time, 0, None, None, None, 0) }?;
        // SAFETY: both are open, and `Armed` ends the wait before `Drop` can close either.
        unsafe { SetThreadpoolWait(armed.0.wait, Some(armed.0.handle), None) };

        std::future::poll_fn(|cx| {
            let mut state = lock(state);
            if state.fired {
                return Poll::Ready(());
            }
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await;
        Ok(())
    }

    /// Stops the timer. Afterwards no callback touches the state until the next `SetThreadpoolWait`.
    ///
    /// Blocks while a callback stores its flag, but not while it wakes the task.
    fn disarm(&self) {
        // SAFETY: the wait object is open until `Drop` closes it.
        unsafe { SetThreadpoolWait(self.wait, None, None) };
        // SAFETY: as above.
        unsafe { WaitForThreadpoolWaitCallbacks(self.wait, true) };
        // SAFETY: the timer is open until `Drop` closes it.
        let _ = unsafe { CancelWaitableTimer(self.handle) };
    }
}

/// Stops the timer when the wait ends or is dropped.
struct Armed<'a>(&'a mut NativeTimer);

impl Drop for Armed<'_> {
    fn drop(&mut self) {
        self.0.disarm();
    }
}

impl Drop for NativeTimer {
    fn drop(&mut self) {
        // Again, for a sleep that was leaked and so never dropped its `Armed`.
        self.disarm();
        // SAFETY: no callback is queued or still tied to the wait object, and nothing uses it after
        // this.
        unsafe { CloseThreadpoolWait(self.wait) };
        // SAFETY: no wait is left on the timer, and nothing uses the handle after this.
        let _ = unsafe { CloseHandle(self.handle) };
        // SAFETY: from `Box::into_raw` in `new`, and no callback can read it any more.
        drop(unsafe { Box::from_raw(self.state) });
    }
}
