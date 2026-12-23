//! Linux: a `timerfd` on the monotonic clock.
#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
    timerfd_settime,
};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

pub(crate) struct NativeTimer {
    fd: AsyncFd<OwnedFd>,
}

impl NativeTimer {
    pub(crate) fn new() -> io::Result<Self> {
        let fd = timerfd_create(
            TimerfdClockId::Monotonic,
            TimerfdFlags::NONBLOCK | TimerfdFlags::CLOEXEC,
        )?;
        // SAFETY: an `OwnedFd` keeps its one descriptor open until it is dropped, and nothing here
        // swaps it for another.
        let fd = unsafe { AsyncFd::register_with_interest(fd, Interest::READABLE) }?;
        Ok(NativeTimer { fd })
    }

    pub(crate) async fn sleep_for(&mut self, duration: Duration) -> io::Result<()> {
        let _disarm = Disarm(self.fd.as_fd());
        set(self.fd.as_fd(), duration)?;
        let mut expirations = [0; size_of::<u64>()];
        // Tokio may still think the descriptor readable from an earlier wait: the read then says
        // `WouldBlock`, and `async_io` waits on.
        self.fd
            .async_io(Interest::READABLE, |fd| {
                Ok(rustix::io::read(fd, &mut expirations)?)
            })
            .await?;
        Ok(())
    }
}

/// Fires once after `duration`, or never if it is zero. Also forgets an expiry nobody read.
fn set(fd: BorrowedFd<'_>, duration: Duration) -> io::Result<()> {
    let once = Itimerspec {
        it_interval: Timespec::default(),
        it_value: Timespec::try_from(duration).map_err(io::Error::other)?,
    };
    timerfd_settime(fd, TimerfdTimerFlags::empty(), &once)?;
    Ok(())
}

/// Stops the timer when the wait ends or is dropped.
struct Disarm<'a>(BorrowedFd<'a>);

impl Drop for Disarm<'_> {
    fn drop(&mut self) {
        let _ = set(self.0, Duration::ZERO);
    }
}
