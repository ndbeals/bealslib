//! Reads and writes on a socket that end at a deadline: nonblocking ones, with a `poll` before each.

use interprocess::local_socket::Stream;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

pub(crate) struct Timed<'a> {
    socket: &'a UnixStream,
    deadline: Instant,
}

impl<'a> Timed<'a> {
    /// The socket stays nonblocking.
    pub(crate) fn client(stream: &'a Stream, deadline: Instant) -> io::Result<Timed<'a>> {
        let Stream::UdSocket(socket) = stream;
        let socket = socket.inner();
        socket.set_nonblocking(true)?;
        Ok(Timed { socket, deadline })
    }

    pub(crate) fn server(stream: &'a Stream, deadline: Instant) -> io::Result<Timed<'a>> {
        Timed::client(stream, deadline)
    }

    /// Nothing to wait for: what was written can still be read after a close.
    pub(crate) fn finish(self) -> io::Result<()> {
        Ok(())
    }

    /// Runs `attempt` each time the socket is ready, until it doesn't have to wait.
    fn when(
        &self,
        ready: PollFlags,
        mut attempt: impl FnMut(&UnixStream) -> io::Result<usize>,
    ) -> io::Result<usize> {
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "timed out"));
            }
            // A day at most, then it looks again: macOS's `poll` refuses more than about 24 days.
            let left = left.min(Duration::from_secs(24 * 60 * 60));
            let left = Timespec::try_from(left).map_err(io::Error::other)?;
            match poll(&mut [PollFd::new(self.socket, ready)], Some(&left)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => continue,
                Ok(_) => {}
                Err(e) => return Err(e.into()),
            }
            match attempt(self.socket) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                result => return result,
            }
        }
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.when(PollFlags::IN, |mut socket| socket.read(buf))
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.when(PollFlags::OUT, |mut socket| socket.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
