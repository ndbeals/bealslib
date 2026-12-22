//! Reads and writes on a named pipe that end at a deadline: overlapped ones, cancelled when it passes.
//! interprocess has no timeouts for pipes, and in its nonblocking mode an empty pipe reads like a
//! closed one.
#![allow(unsafe_code)]

use interprocess::local_socket::Stream as ServerStream;
use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::os::windows::io::{
    AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle, RawHandle,
};
use std::time::Instant;

/// `OVERLAPPED`.
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: RawHandle,
}

// By hand, because five functions aren't worth another dependency.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(
        attributes: *const c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> RawHandle;
    fn ReadFile(
        file: RawHandle,
        buffer: *mut u8,
        len: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        file: RawHandle,
        buffer: *const u8,
        len: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResultEx(
        file: RawHandle,
        overlapped: *const Overlapped,
        transferred: *mut u32,
        milliseconds: u32,
        alertable: i32,
    ) -> i32;
    fn CancelIoEx(file: RawHandle, overlapped: *const Overlapped) -> i32;
}

const ERROR_BROKEN_PIPE: i32 = 109;
const ERROR_PIPE_NOT_CONNECTED: i32 = 233;
const WAIT_TIMEOUT: i32 = 258;
const ERROR_IO_PENDING: i32 = 997;
const INFINITE: u32 = u32::MAX;
/// One write takes at most this much, so that a long message needs no large system buffer.
const MAX_WRITE: usize = 64 << 10;

pub(crate) struct Timed<'a> {
    pipe: BorrowedHandle<'a>,
    /// Set when an operation ends. Only one runs at a time.
    event: OwnedHandle,
    deadline: Instant,
}

impl<'a> Timed<'a> {
    pub(crate) fn client(stream: &'a crate::Stream, deadline: Instant) -> io::Result<Timed<'a>> {
        Timed::new(stream.as_handle(), deadline)
    }

    pub(crate) fn server(stream: &'a ServerStream, deadline: Instant) -> io::Result<Timed<'a>> {
        let ServerStream::NamedPipe(pipe) = stream;
        Timed::new(pipe.as_handle(), deadline)
    }

    /// `pipe` must be open for overlapped I/O, as both ends that interprocess makes are.
    fn new(pipe: BorrowedHandle<'a>, deadline: Instant) -> io::Result<Timed<'a>> {
        // SAFETY: no attributes and no name are allowed to be null.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call succeeded, so this is a new handle that nothing else owns.
        let event = unsafe { OwnedHandle::from_raw_handle(event) };
        Ok(Timed {
            pipe,
            event,
            deadline,
        })
    }

    /// Waits until the client has closed its end: closing this one throws away what it hasn't read.
    pub(crate) fn finish(mut self) -> io::Result<()> {
        io::copy(&mut self, &mut io::sink()).map(drop)
    }

    /// Runs the operation that `start` starts, and cancels it at the deadline. `start` gets the pipe
    /// and an `OVERLAPPED`, and gives what `ReadFile` or `WriteFile` returns. The buffer it passes to
    /// them must outlive this call; the operation is over when this returns.
    fn transfer(
        &mut self,
        start: impl FnOnce(RawHandle, *mut Overlapped) -> i32,
    ) -> io::Result<usize> {
        if Instant::now() >= self.deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "timed out"));
        }
        let pipe = self.pipe.as_raw_handle();
        let mut overlapped = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            // The low bit keeps the result away from a completion port. A copy of a handle that tokio
            // made still has tokio's port, which would take this `OVERLAPPED` for one of its own.
            // `GetQueuedCompletionStatus` documents the bit; the event works as without it.
            event: self.event.as_raw_handle().map_addr(|event| event | 1),
        };
        // The system writes to it while the operation runs, so it's only used through this pointer.
        let overlapped = &raw mut overlapped;
        if start(pipe, overlapped) == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING) {
                return Err(error);
            }
        }
        let mut done = 0;
        let error = loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            // Rounded up, so that it doesn't end early and is never zero, which wouldn't wait. Never
            // `INFINITE` either: one wait holds 49 days at most.
            let wait = u32::try_from(left.as_millis() + 1)
                .unwrap_or(INFINITE)
                .min(INFINITE - 1);
            // SAFETY: the operation was started on this pipe with this `OVERLAPPED`, which is alive.
            if unsafe { GetOverlappedResultEx(pipe, overlapped, &raw mut done, wait, 0) } != 0 {
                return Ok(done as usize);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(WAIT_TIMEOUT) {
                break error;
            }
            // A wait can run out before the deadline: it was cut to 49 days, or its clock isn't ours.
            if Instant::now() >= self.deadline {
                break io::Error::new(io::ErrorKind::TimedOut, "timed out");
            }
        };
        // It failed or the time is up. The system may use the buffer and `overlapped` until it is
        // over, so whatever the error is, end it and wait for that: at once if it was over already.
        // SAFETY: as above. An operation that is over isn't found, which is fine.
        unsafe { CancelIoEx(pipe, overlapped) };
        // SAFETY: as above.
        if unsafe { GetOverlappedResultEx(pipe, overlapped, &raw mut done, INFINITE, 0) } != 0 {
            return Ok(done as usize); // it ended just before it was cancelled
        }
        Err(error)
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let buffer = buf.as_mut_ptr();
        let result = self.transfer(|pipe, overlapped| {
            // SAFETY: the buffer has `len` bytes, and it and `overlapped` outlive the operation, which
            // `transfer` ends before it returns.
            unsafe { ReadFile(pipe, buffer, len, std::ptr::null_mut(), overlapped) }
        });
        match result {
            Err(e)
                if matches!(
                    e.raw_os_error(),
                    Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)
                ) =>
            {
                Ok(0)
            }
            result => result,
        }
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let buf = &buf[..buf.len().min(MAX_WRITE)];
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        self.transfer(|pipe, overlapped| {
            // SAFETY: as in `read`; the system only reads this buffer.
            unsafe { WriteFile(pipe, buf.as_ptr(), len, std::ptr::null_mut(), overlapped) }
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
