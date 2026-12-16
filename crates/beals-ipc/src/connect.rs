//! Connecting to an endpoint.

use crate::{ConnectError, Endpoint};
use std::io;
use std::time::Duration;

/// A timeout for [`connect`]: how long it waits for a listener with no free slot (Windows).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// The client end of an endpoint. Windows: the named-pipe type, because interprocess's
/// local-socket `connect` ignores the wait mode there and waits forever for a busy pipe.
#[cfg(windows)]
pub type Stream = interprocess::os::windows::named_pipe::DuplexPipeStream<
    interprocess::os::windows::named_pipe::pipe_mode::Bytes,
>;
#[cfg(unix)]
pub type Stream = interprocess::local_socket::Stream;

/// [`Stream`] for tokio.
#[cfg(all(windows, feature = "tokio"))]
pub type AsyncStream = interprocess::os::windows::named_pipe::tokio::DuplexPipeStream<
    interprocess::os::windows::named_pipe::pipe_mode::Bytes,
>;
#[cfg(all(unix, feature = "tokio"))]
pub type AsyncStream = interprocess::local_socket::tokio::Stream;

/// Connects to `endpoint`.
///
/// Windows: waits at most `timeout` for a free pipe instance, then gives [`ConnectError::Busy`].
/// Unix: `timeout` is ignored. The connect to a live listener returns at once, except that this
/// blocking one can wait on Linux while the listener's backlog is full; [`connect_async`] gives
/// [`ConnectError::Busy`] then.
///
/// # Errors
///
/// Fails with [`ConnectError::NotRunning`] when nothing listens at `endpoint`,
/// [`ConnectError::AccessDenied`] when the listener refuses this user, [`ConnectError::Busy`]
/// on a timeout, and [`ConnectError::Io`] for any other I/O error.
pub fn connect(endpoint: &Endpoint, timeout: Duration) -> Result<Stream, ConnectError> {
    open(endpoint, timeout).map_err(map_error)
}

/// [`connect`] for tokio.
///
/// # Errors
///
/// As [`connect`].
#[cfg(feature = "tokio")]
pub async fn connect_async(
    endpoint: &Endpoint,
    timeout: Duration,
) -> Result<AsyncStream, ConnectError> {
    open_async(endpoint, timeout).await.map_err(map_error)
}

#[cfg(windows)]
fn open(endpoint: &Endpoint, timeout: Duration) -> io::Result<Stream> {
    use interprocess::ConnectWaitMode;
    Stream::connect_by_path_with_wait_mode(
        endpoint.address.as_path(),
        ConnectWaitMode::Timeout(timeout),
    )
}

#[cfg(unix)]
fn open(endpoint: &Endpoint, _timeout: Duration) -> io::Result<Stream> {
    use interprocess::local_socket::traits::Stream as _;
    use interprocess::local_socket::{GenericFilePath, ToFsName};
    Stream::connect(endpoint.address.as_path().to_fs_name::<GenericFilePath>()?)
}

#[cfg(all(windows, feature = "tokio"))]
async fn open_async(endpoint: &Endpoint, timeout: Duration) -> io::Result<AsyncStream> {
    use interprocess::ConnectWaitMode;
    AsyncStream::connect_by_path_with_wait_mode(
        endpoint.address.as_path(),
        ConnectWaitMode::Timeout(timeout),
    )
    .await
}

#[cfg(all(unix, feature = "tokio"))]
async fn open_async(endpoint: &Endpoint, _timeout: Duration) -> io::Result<AsyncStream> {
    use interprocess::local_socket::traits::tokio::Stream as _;
    use interprocess::local_socket::{GenericFilePath, ToFsName};
    AsyncStream::connect(endpoint.address.as_path().to_fs_name::<GenericFilePath>()?).await
}

/// `ConnectionRefused` is a socket file whose listener died, as a crashed daemon leaves it.
fn map_error(error: io::Error) -> ConnectError {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => ConnectError::NotRunning,
        io::ErrorKind::PermissionDenied => ConnectError::AccessDenied,
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ConnectError::Busy,
        _ => ConnectError::Io(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bind;
    use std::io::{Read, Write};

    /// A fresh raw endpoint: a socket in a temporary folder (Unix) or a unique pipe (Windows).
    struct Place {
        #[cfg(unix)]
        dir: tempfile::TempDir,
        #[cfg(windows)]
        id: u32,
    }

    impl Place {
        fn new() -> Place {
            #[cfg(unix)]
            return Place {
                dir: tempfile::tempdir().unwrap(),
            };
            #[cfg(windows)]
            {
                static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                Place {
                    id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                }
            }
        }

        fn endpoint(&self, name: &str) -> Endpoint {
            #[cfg(unix)]
            return Endpoint::raw(self.dir.path().join(format!("{name}.sock"))).unwrap();
            #[cfg(windows)]
            {
                Endpoint::raw(format!(
                    r"\\.\pipe\beals-ipc-connect-{}-{}-{name}",
                    std::process::id(),
                    self.id
                ))
                .unwrap()
            }
        }
    }

    const WITHIN: Duration = Duration::from_secs(2);

    #[test]
    fn round_trip_sync() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let listener = bind(&ep, None).unwrap();
        let server = std::thread::spawn(move || {
            let mut stream = listener.accept().unwrap();
            let mut buf = [0u8; 4];
            stream.read_exact(&mut buf).unwrap();
            stream.write_all(&buf).unwrap();
            stream.flush().unwrap();
        });
        let mut client = connect(&ep, WITHIN).unwrap();
        client.write_all(b"ping").unwrap();
        let mut buf = [0u8; 4];
        client.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ping");
        server.join().unwrap();
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn round_trip_async() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let listener = crate::bind_async(&ep, None).unwrap();
        let server = tokio::spawn(async move {
            let mut stream = listener.accept().await.unwrap();
            let mut buf = [0u8; 4];
            stream.read_exact(&mut buf).await.unwrap();
            stream.write_all(&buf).await.unwrap();
            stream.flush().await.unwrap();
        });
        let mut client = connect_async(&ep, WITHIN).await.unwrap();
        client.write_all(b"ping").await.unwrap();
        let mut buf = [0u8; 4];
        client.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping");
        server.await.unwrap();
    }

    #[test]
    fn no_endpoint_is_not_running() {
        let place = Place::new();
        assert!(matches!(
            connect(&place.endpoint("none"), WITHIN),
            Err(ConnectError::NotRunning)
        ));
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn no_endpoint_is_not_running_async() {
        let place = Place::new();
        assert!(matches!(
            connect_async(&place.endpoint("none"), WITHIN).await,
            Err(ConnectError::NotRunning)
        ));
    }

    /// A daemon that crashed leaves its socket file: that is "not running", not an error.
    #[cfg(unix)]
    #[test]
    fn leftover_socket_is_not_running() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        drop(std::os::unix::net::UnixListener::bind(ep.address()).unwrap());
        assert!(ep.address().exists());
        assert!(matches!(
            connect(&ep, WITHIN),
            Err(ConnectError::NotRunning)
        ));
    }

    /// The pipe's only instance is taken by a first client that is never accepted.
    #[cfg(windows)]
    #[test]
    fn busy_pipe_times_out() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let _listener = bind(&ep, None).unwrap();
        let _first = connect(&ep, WITHIN).unwrap();
        let start = std::time::Instant::now();
        let second = connect(&ep, Duration::from_millis(200));
        assert!(matches!(second, Err(ConnectError::Busy)), "{second:?}");
        assert!(start.elapsed() < WITHIN, "{:?}", start.elapsed());
    }

    #[test]
    fn errors_are_mapped() {
        use io::ErrorKind::*;
        let kind = |k| map_error(io::Error::from(k));
        assert!(matches!(kind(NotFound), ConnectError::NotRunning));
        assert!(matches!(kind(ConnectionRefused), ConnectError::NotRunning));
        assert!(matches!(kind(PermissionDenied), ConnectError::AccessDenied));
        assert!(matches!(kind(TimedOut), ConnectError::Busy));
        assert!(matches!(kind(WouldBlock), ConnectError::Busy));
        assert!(matches!(kind(InvalidData), ConnectError::Io(_)));
    }
}
