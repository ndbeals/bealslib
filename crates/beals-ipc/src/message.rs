//! One request and one answer over an [`Endpoint`], each a length (`u32`, little-endian) and that
//! many bytes, with a time limit and no tokio.

use crate::connect::connect_by;
use crate::platform::timed::Timed;
use crate::{ConnectError, Endpoint, Stream};
use interprocess::local_socket::Stream as ServerStream;
use std::fmt;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

/// Why [`ask`] has no answer.
#[derive(Debug)]
pub enum AskError {
    /// There was no connection, so the server didn't get the request. [`ConnectError::Busy`] if the
    /// time ran out here.
    Connect(ConnectError),
    /// The connection failed, and the server may have acted on the request. `TimedOut`: no whole
    /// answer in time. `InvalidData`: the answer is longer than allowed. `UnexpectedEof`, or another
    /// kind if part of the request wasn't read: the server closed the connection without answering.
    Io(io::Error),
}

impl fmt::Display for AskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AskError::Connect(e) => e.fmt(f),
            AskError::Io(e) => write!(f, "no answer: {e}"),
        }
    }
}

impl std::error::Error for AskError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AskError::Connect(e) => e.source(),
            AskError::Io(e) => Some(e),
        }
    }
}

/// Connects to `endpoint`, sends `request` and returns the answer, all within `timeout`: a server
/// that sends its answer in small pieces doesn't get more time.
///
/// It makes no thread, and the connection is closed when this returns, whatever the result. After a
/// timeout the server sees that as the end of the stream or a failed write. It isn't told to stop, so
/// what the request asked for may still happen.
///
/// # Errors
///
/// [`AskError::Connect`] as [`connect`](crate::connect) fails, and [`AskError::Io`] after that. An
/// answer longer than `max_answer` bytes is refused before any memory is taken for it.
pub fn ask(
    endpoint: &Endpoint,
    request: &[u8],
    max_answer: u32,
    timeout: Duration,
) -> Result<Vec<u8>, AskError> {
    ask_by(endpoint, request, max_answer, after(timeout), |_| {})
}

/// [`ask`] until `deadline`. `connected` runs before the request is sent.
pub(crate) fn ask_by(
    endpoint: &Endpoint,
    request: &[u8],
    max_answer: u32,
    deadline: Instant,
    connected: impl FnOnce(&Stream),
) -> Result<Vec<u8>, AskError> {
    let stream = connect_by(endpoint, deadline).map_err(AskError::Connect)?;
    connected(&stream);
    let exchange = || {
        let mut timed = Timed::client(&stream, deadline)?;
        send(&mut timed, request)?;
        receive(&mut timed, max_answer)
    };
    exchange().map_err(AskError::Io)
}

/// The server's side of [`ask`]: reads a request from a connection that
/// [`Listener::accept`](crate::Listener::accept) gave, and sends what `reply` makes of it.
///
/// Reading the request and sending the answer may take `timeout` each. The time that `reply` takes
/// isn't limited. It makes no thread: call this on one of its own per connection, so that a client that
/// stops talking doesn't hold up the others. The connection is closed when this returns. On Windows it
/// first waits, within the same time, until the client has closed its end, because closing a pipe
/// throws away what the client hasn't read.
///
/// # Errors
///
/// `InvalidData` for a request longer than `max_request` bytes, refused before any memory is taken for
/// it; `TimedOut`; the error of `reply`, which the client sees as a connection closed without an
/// answer; or any other I/O error of the connection.
pub fn answer(
    stream: ServerStream,
    max_request: u32,
    timeout: Duration,
    reply: impl FnOnce(Vec<u8>) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let request = receive(&mut Timed::server(&stream, after(timeout))?, max_request)?;
    let answer = reply(request)?;
    let mut timed = Timed::server(&stream, after(timeout))?;
    send(&mut timed, &answer)?;
    timed.finish()
}

/// When `timeout` is over. At most a year, which a clock can always add.
pub(crate) fn after(timeout: Duration) -> Instant {
    Instant::now() + timeout.min(Duration::from_secs(365 * 24 * 60 * 60))
}

fn send(stream: &mut impl Write, message: &[u8]) -> io::Result<()> {
    let len = u32::try_from(message.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a message of 4 GiB or more"))?;
    stream.write_all(&len.to_le_bytes())?;
    stream.write_all(message)
}

fn receive(stream: &mut impl Read, max: u32) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    stream.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len);
    if len > max {
        let message = format!("a message of {len} bytes, and {max} is the most allowed");
        return Err(io::Error::new(io::ErrorKind::InvalidData, message));
    }
    let mut message = vec![0; len as usize];
    stream.read_exact(&mut message)?;
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect::tests::Place;
    use crate::{bind, connect};
    use std::sync::mpsc;
    use std::thread;

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(100);
    const MAX: u32 = 4 << 20;

    /// Runs `serve` with the first connection to a new endpoint while `client` runs.
    fn with_server<T>(
        serve: impl FnOnce(ServerStream) + Send + 'static,
        client: impl FnOnce(&Endpoint) -> T,
    ) -> T {
        let place = Place::new();
        let endpoint = place.endpoint("ipc");
        let listener = bind(&endpoint, None).unwrap();
        let server = thread::spawn(move || serve(listener.accept().unwrap()));
        let result = client(&endpoint);
        server.join().unwrap();
        result
    }

    fn kind(result: Result<Vec<u8>, AskError>) -> io::ErrorKind {
        match result {
            Err(AskError::Io(e)) => e.kind(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_message_each_way() {
        let big = vec![7; 1 << 20];
        for (request, reply) in [(&b"ping"[..], &b"pong"[..]), (b"", b""), (&big, &big)] {
            let (expected, reply) = (request.to_vec(), reply.to_vec());
            let sent = reply.clone();
            let serve = move |stream| {
                let reply = |request| {
                    assert!(request == expected);
                    Ok(reply)
                };
                answer(stream, MAX, LONG, reply).unwrap();
            };
            // The longest time there is isn't too long.
            let got = with_server(serve, |ep| ask(ep, request, MAX, Duration::MAX)).unwrap();
            assert!(got == sent);
        }
    }

    #[test]
    fn a_length_in_little_endian_then_the_bytes() {
        let serve = |mut stream: ServerStream| {
            let mut request = [0; 7];
            stream.read_exact(&mut request).unwrap();
            assert_eq!(&request, b"\x03\0\0\0abc");
            stream.write_all(b"\x02\0\0\0ok").unwrap();
            // Until the client has gone: closing a pipe drops what wasn't read.
            let _ = stream.read(&mut request);
        };
        assert_eq!(
            with_server(serve, |ep| ask(ep, b"abc", 2, LONG)).unwrap(),
            b"ok"
        );
    }

    #[test]
    fn nothing_listening() {
        let place = Place::new();
        assert!(matches!(
            ask(&place.endpoint("none"), b"", MAX, LONG),
            Err(AskError::Connect(ConnectError::NotRunning))
        ));
    }

    /// The server takes the request and says nothing. The connection is closed when `ask` gives up:
    /// the server reads its end, or this test never ends.
    #[test]
    fn a_silent_server_is_given_up_on_and_let_go() {
        let serve = |mut stream: ServerStream| {
            let mut all = Vec::new();
            stream.read_to_end(&mut all).unwrap();
            assert_eq!(all, b"\x01\0\0\0x");
        };
        let result = with_server(serve, |ep| ask(ep, b"x", MAX, SHORT));
        assert_eq!(kind(result), io::ErrorKind::TimedOut);
    }

    /// Each byte comes well within the limit, and all of them don't.
    #[test]
    fn the_limit_is_for_the_whole_answer() {
        let serve = |mut stream: ServerStream| {
            let mut request = [0; 4];
            stream.read_exact(&mut request).unwrap();
            stream.write_all(&1_000_000_u32.to_le_bytes()).unwrap();
            let (_open, pause) = mpsc::channel::<()>();
            while stream.write_all(b"x").is_ok() {
                let _ = pause.recv_timeout(SHORT / 10);
            }
        };
        let result = with_server(serve, |ep| ask(ep, b"", MAX, SHORT));
        assert_eq!(kind(result), io::ErrorKind::TimedOut);
    }

    /// A request that no buffer holds, to a server that reads none of it.
    #[test]
    fn the_limit_is_for_writing_too() {
        let (done, asked) = mpsc::channel::<()>();
        let serve = move |_stream: ServerStream| {
            let _ = asked.recv();
        };
        let result = with_server(serve, |ep| {
            let result = ask(ep, &vec![0; 16 << 20], MAX, SHORT);
            drop(done);
            result
        });
        assert_eq!(kind(result), io::ErrorKind::TimedOut);
    }

    #[test]
    fn an_answer_that_is_too_long_is_refused_by_its_length() {
        let serve = |mut stream: ServerStream| {
            let mut request = [0; 4];
            stream.read_exact(&mut request).unwrap();
            stream.write_all(&u32::MAX.to_le_bytes()).unwrap();
            let _ = stream.read(&mut request);
        };
        let result = with_server(serve, |ep| ask(ep, b"", MAX, LONG));
        assert_eq!(kind(result), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_request_that_is_too_long_never_reaches_the_app() {
        let serve = |stream| {
            let error = answer(stream, 3, LONG, |_| panic!("too long")).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        };
        // The connection is closed, not left to time out.
        let result = with_server(serve, |ep| ask(ep, b"four", MAX, LONG));
        assert_ne!(kind(result), io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_client_that_stops_talking_is_given_up_on() {
        let (done, served) = mpsc::channel::<()>();
        let serve = move |stream| {
            let error = answer(stream, MAX, SHORT, |_| panic!("half a request")).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            drop(done);
        };
        with_server(serve, |ep| {
            let mut client = connect(ep, LONG).unwrap();
            client.write_all(b"\x05\0\0\0ha").unwrap();
            let _ = served.recv();
        });
    }

    #[test]
    fn a_client_that_reads_no_answer_is_given_up_on() {
        let (done, served) = mpsc::channel::<()>();
        let serve = move |stream| {
            let error = answer(stream, MAX, SHORT, |_| Ok(vec![0; 16 << 20])).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            drop(done);
        };
        with_server(serve, |ep| {
            let mut client = connect(ep, LONG).unwrap();
            client.write_all(&0_u32.to_le_bytes()).unwrap();
            let _ = served.recv();
        });
    }

    #[test]
    fn an_app_that_has_no_answer_closes_the_connection() {
        let serve = |stream| {
            let error = answer(stream, MAX, LONG, |_| Err(io::Error::other("quitting")));
            assert_eq!(error.unwrap_err().to_string(), "quitting");
        };
        let result = with_server(serve, |ep| ask(ep, b"x", MAX, LONG));
        assert_eq!(kind(result), io::ErrorKind::UnexpectedEof);
    }

    /// A copy of a handle that tokio made stays with tokio's completion port, and tokio takes
    /// whatever turns up there for a result of its own. So `answer` must send nothing there.
    #[cfg(all(windows, feature = "tokio"))]
    #[tokio::test]
    async fn a_pipe_from_tokio_is_answered_behind_its_back() {
        use interprocess::local_socket::tokio::Stream as AsyncServerStream;
        use interprocess::os::windows::named_pipe::{DuplexPipeStream, pipe_mode::Bytes};
        use std::os::windows::io::AsHandle;
        let place = Place::new();
        let endpoint = place.endpoint("ipc");
        let listener = crate::bind_async(&endpoint, None).unwrap();
        // It says nothing yet: tokio reads ahead for as long as it has the pipe.
        let mut client = connect(&endpoint, LONG).unwrap();
        let AsyncServerStream::NamedPipe(accepted) = listener.accept().await.unwrap();
        let copy = accepted.as_handle().try_clone_to_owned().unwrap();
        drop(accepted);
        let pipe = DuplexPipeStream::<Bytes>::try_from(copy).unwrap();
        let stream = ServerStream::NamedPipe(pipe.into());
        let server = tokio::task::spawn_blocking(move || answer(stream, MAX, LONG, Ok));
        let client = tokio::task::spawn_blocking(move || {
            send(&mut client, b"ping")?;
            receive(&mut client, MAX)
        });
        // Meanwhile this thread waits on tokio's port, where a result of `answer` would arrive.
        assert_eq!(client.await.unwrap().unwrap(), b"ping");
        server.await.unwrap().unwrap();
    }

    /// Linux makes a connect wait while the listener's queue is full.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_limit_is_for_connecting_too() {
        let place = Place::new();
        let endpoint = place.endpoint("ipc");
        let listener = std::os::unix::net::UnixListener::bind(endpoint.address()).unwrap();
        rustix::net::listen(&listener, 0).unwrap();
        // The first one takes the only place, and nobody accepts it.
        let first = ask(&endpoint, b"", MAX, SHORT);
        assert_eq!(kind(first), io::ErrorKind::TimedOut);
        let second = ask(&endpoint, b"", MAX, SHORT);
        assert!(
            matches!(second, Err(AskError::Connect(ConnectError::Busy))),
            "{second:?}"
        );
    }
}
