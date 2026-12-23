//! macOS: a one-shot `kqueue` timer. `libc` and not `rustix` for the events, as `rustix` can't set
//! `NOTE_CRITICAL`.
#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::ptr;
use std::time::Duration;

use rustix::io::{FdFlags, fcntl_setfd};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

pub(crate) struct NativeTimer {
    kq: AsyncFd<OwnedFd>,
}

impl NativeTimer {
    pub(crate) fn new() -> io::Result<Self> {
        let kq = rustix::event::kqueue::kqueue()?;
        fcntl_setfd(&kq, FdFlags::CLOEXEC)?;
        // Readable only: a kqueue refuses to be watched for writing, and registering would fail.
        // SAFETY: an `OwnedFd` keeps its one descriptor open until it is dropped, and nothing here
        // swaps it for another.
        let kq = unsafe { AsyncFd::register_with_interest(kq, Interest::READABLE) }?;
        Ok(NativeTimer { kq })
    }

    pub(crate) async fn sleep_for(&mut self, duration: Duration) -> io::Result<()> {
        let _disarm = Disarm(self.kq.as_fd());
        let nanos = i64::try_from(duration.as_nanos()).map_err(io::Error::other)?;
        change(
            self.kq.as_fd(),
            libc::EV_ADD | libc::EV_ENABLE | libc::EV_ONESHOT,
            nanos,
        )?;
        // Tokio may still think the kqueue readable from an earlier wait: `take_expiry` then says
        // `WouldBlock`, and `async_io` waits on.
        self.kq
            .async_io(Interest::READABLE, |kq| take_expiry(kq.as_fd()))
            .await
    }
}

/// The one timer in the kqueue.
fn timer_event(flags: u16, nanos: i64) -> libc::kevent64_s {
    libc::kevent64_s {
        ident: 1,
        filter: libc::EVFILT_TIMER,
        flags,
        // Critical: the least delay for firing together with other timers. `NOTE_LEEWAY` could only add
        // to it.
        fflags: libc::NOTE_NSECONDS | libc::NOTE_CRITICAL,
        data: nanos,
        udata: 0,
        ext: [0, 0],
    }
}

fn change(kq: BorrowedFd<'_>, flags: u16, nanos: i64) -> io::Result<()> {
    let event = timer_event(flags, nanos);
    // SAFETY: `kq` is an open kqueue, `event` is one initialised change, and there is no room for
    // events, so nothing is written and the call doesn't wait.
    let rc = unsafe {
        libc::kevent64(
            kq.as_raw_fd(),
            &event,
            1,
            ptr::null_mut(),
            0,
            0,
            ptr::null(),
        )
    };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Takes the timer's expiry, or fails with `WouldBlock` if it hasn't fired.
fn take_expiry(kq: BorrowedFd<'_>) -> io::Result<()> {
    let mut event = timer_event(0, 0);
    let now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `kq` is an open kqueue, there are no changes, `event` has room for the one event asked
    // for, and `now` lives through the call, which it keeps from waiting.
    let count = unsafe { libc::kevent64(kq.as_raw_fd(), ptr::null(), 0, &mut event, 1, 0, &now) };
    match count {
        0 => Err(io::ErrorKind::WouldBlock.into()),
        1.. => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Removes the timer when the wait ends or is dropped, with an expiry nobody took.
struct Disarm<'a>(BorrowedFd<'a>);

impl Drop for Disarm<'_> {
    fn drop(&mut self) {
        // Fails with ENOENT after a wait that ended: a one-shot timer removes itself.
        let _ = change(self.0, libc::EV_DELETE, 0);
    }
}
