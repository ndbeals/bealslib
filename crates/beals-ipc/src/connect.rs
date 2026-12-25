//! Connecting to an endpoint.

use crate::{ConnectError, Endpoint};
use interprocess::ConnectWaitMode;
#[cfg(unix)]
use interprocess::local_socket::traits::StreamCommon as Common;
use std::io;
#[cfg(windows)]
use std::os::windows::io::AsHandle as Common;
use std::time::{Duration, Instant};

/// A timeout for [`connect`]: how long it waits for a listener that has no room.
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
/// Waits at most `timeout` while the listener has no room (Windows: no free pipe instance, Linux: a full
/// queue), then gives [`ConnectError::Busy`]. macOS and the BSDs refuse the connection instead, which looks
/// the same as a dead listener: [`ConnectError::NotRunning`].
///
/// The connection is closed again, with an `Io` error, when another user serves the endpoint: anyone
/// may take a free pipe name (Windows), and whoever can write to the socket's folder can put a socket
/// of their own there (Unix). Allowed are the endpoint's user, and root (Unix) or SYSTEM and
/// administrators (Windows, where a pipe made by an elevated process belongs to the Administrators
/// group). Other users' daemons are never taken for "not running" or "access denied".
///
/// # Errors
///
/// Fails with [`ConnectError::NotRunning`] when nothing listens at `endpoint`,
/// [`ConnectError::AccessDenied`] when the listener refuses this user, [`ConnectError::Busy`]
/// on a timeout, and [`ConnectError::Io`] for any other I/O error. That includes a server
/// of another user (`PermissionDenied`), and a server whose user cannot be read.
pub fn connect(endpoint: &Endpoint, timeout: Duration) -> Result<Stream, ConnectError> {
    connect_by(endpoint, after(timeout))
}

/// [`connect`] until `deadline`.
pub(crate) fn connect_by(endpoint: &Endpoint, deadline: Instant) -> Result<Stream, ConnectError> {
    loop {
        if let Some(stream) = admit(open(endpoint, deadline), endpoint, deadline)? {
            return Ok(stream);
        }
        std::thread::sleep(AGAIN);
    }
}

/// [`connect`] for tokio. It needs a runtime with time enabled (`enable_time` or `enable_all`).
///
/// # Errors
///
/// As [`connect`].
#[cfg(feature = "tokio")]
pub async fn connect_async(
    endpoint: &Endpoint,
    timeout: Duration,
) -> Result<AsyncStream, ConnectError> {
    let deadline = after(timeout);
    loop {
        let opened = open_async(endpoint, deadline).await;
        if let Some(stream) = admit(opened, endpoint, deadline)? {
            return Ok(stream);
        }
        tokio::time::sleep(AGAIN).await;
    }
}

/// The pause between two tries on Linux: nothing tells when the queue has room.
const AGAIN: Duration = Duration::from_millis(5);

/// When `timeout` is over. At most a year, which a clock can always add.
pub(crate) fn after(timeout: Duration) -> Instant {
    Instant::now() + timeout.min(Duration::from_secs(365 * 24 * 60 * 60))
}

/// What to do with what `open` or `open_async` gave, the same for both: names the error, and checks who serves
/// the endpoint. `None`: there was no room, and there is time to try again.
fn admit<S: Common>(
    opened: io::Result<Option<S>>,
    endpoint: &Endpoint,
    deadline: Instant,
) -> Result<Option<S>, ConnectError> {
    let Some(stream) = opened.map_err(map_error)? else {
        return match Instant::now() < deadline {
            true => Ok(None),
            false => Err(ConnectError::Busy),
        };
    };
    #[cfg(unix)]
    check_server(crate::platform::unix::peer_uid(&stream), endpoint.user)?;
    #[cfg(windows)]
    check_server(
        beals_platform::windows::owner_id(stream.as_handle()),
        &endpoint.user,
    )?;
    Ok(Some(stream))
}

/// Refuses a server that is neither the endpoint's user nor root. Not `AccessDenied`, which
/// says this user may not use the endpoint, and never `NotRunning`, which would start a second
/// daemon.
#[cfg(unix)]
fn check_server(server: io::Result<u32>, user: u32) -> Result<(), ConnectError> {
    let error = match server {
        Ok(uid) if crate::endpoint::peer_allowed(uid, user) => return Ok(()),
        Ok(_) => other_user(),
        Err(e) => e,
    };
    Err(ConnectError::Io(error))
}

/// Refuses a server of another user, by the owner of its pipe; errors as on Unix. Not by its process:
/// that ID can be another process's by now, and a normal client can't open an elevated one's token.
#[cfg(windows)]
fn check_server(owner: io::Result<String>, user: &str) -> Result<(), ConnectError> {
    let error = match owner {
        Ok(owner) if crate::endpoint::server_allowed(&owner, user) => return Ok(()),
        Ok(_) => other_user(),
        Err(e) => e,
    };
    Err(ConnectError::Io(error))
}

fn other_user() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the process serving the endpoint belongs to another user",
    )
}

#[cfg(windows)]
fn open(endpoint: &Endpoint, deadline: Instant) -> io::Result<Option<Stream>> {
    let left = deadline.saturating_duration_since(Instant::now());
    Stream::connect_by_path_with_wait_mode(
        endpoint.address.as_path(),
        ConnectWaitMode::Timeout(left),
    )
    .map(Some)
}

#[cfg(all(windows, feature = "tokio"))]
async fn open_async(endpoint: &Endpoint, deadline: Instant) -> io::Result<Option<AsyncStream>> {
    let left = deadline.saturating_duration_since(Instant::now());
    AsyncStream::connect_by_path_with_wait_mode(
        endpoint.address.as_path(),
        ConnectWaitMode::Timeout(left),
    )
    .await
    .map(Some)
}

/// `None`: the listener's queue is full. It doesn't wait for that, so `_deadline` is the caller's.
#[cfg(unix)]
fn open(endpoint: &Endpoint, _deadline: Instant) -> io::Result<Option<Stream>> {
    use interprocess::local_socket::{ConnectOptions, GenericFilePath, ToFsName};
    let stream = ConnectOptions::new()
        .name(endpoint.address.as_path().to_fs_name::<GenericFilePath>()?)
        .wait_mode(ConnectWaitMode::Timeout(Duration::ZERO))
        .connect_sync()?;
    let Stream::UdSocket(socket) = &stream;
    let connected = is_connected(socket.inner().peer_addr());
    Ok(connected.then_some(stream))
}

#[cfg(all(unix, feature = "tokio"))]
async fn open_async(endpoint: &Endpoint, _deadline: Instant) -> io::Result<Option<AsyncStream>> {
    use interprocess::local_socket::traits::tokio::Stream as _;
    use interprocess::local_socket::{GenericFilePath, ToFsName};
    let name = endpoint.address.as_path().to_fs_name::<GenericFilePath>()?;
    let stream = AsyncStream::connect(name).await?;
    let AsyncStream::UdSocket(socket) = &stream;
    let connected = is_connected(socket.inner().peer_addr());
    Ok(connected.then_some(stream))
}

/// On Linux, a full queue refuses a connect that may not wait. interprocess takes that for one that is on its
/// way and gives a socket that never connects.
#[cfg(unix)]
fn is_connected<A>(peer: io::Result<A>) -> bool {
    !(cfg!(target_os = "linux")
        && matches!(peer, Err(e) if e.kind() == io::ErrorKind::NotConnected))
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
pub(crate) mod tests {
    use super::*;
    use crate::bind;
    use std::io::{Read, Write};

    /// A fresh raw endpoint: a socket in a temporary folder (Unix) or a unique pipe (Windows).
    pub(crate) struct Place {
        #[cfg(unix)]
        dir: tempfile::TempDir,
        #[cfg(windows)]
        id: u32,
    }

    impl Place {
        pub(crate) fn new() -> Place {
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

        pub(crate) fn endpoint(&self, name: &str) -> Endpoint {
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

    /// Full, until the first connection is accepted.
    #[cfg(target_os = "linux")]
    fn full(endpoint: &Endpoint) -> std::os::unix::net::UnixListener {
        let listener = std::os::unix::net::UnixListener::bind(endpoint.address()).unwrap();
        rustix::net::listen(&listener, 0).unwrap();
        std::mem::forget(std::os::unix::net::UnixStream::connect(endpoint.address()).unwrap());
        listener
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_queue_is_busy_until_there_is_room() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let listener = full(&ep);
        let second = connect(&ep, Duration::from_millis(50));
        assert!(matches!(second, Err(ConnectError::Busy)), "{second:?}");
        std::thread::scope(|scope| {
            let third = scope.spawn(|| connect(&ep, WITHIN));
            std::thread::sleep(Duration::from_millis(50));
            listener.accept().unwrap();
            third.join().unwrap().unwrap();
        });
    }

    #[cfg(all(target_os = "linux", feature = "tokio"))]
    #[tokio::test]
    async fn a_full_queue_is_busy_until_there_is_room_async() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let listener = full(&ep);
        let second = connect_async(&ep, Duration::from_millis(50)).await;
        assert!(matches!(second, Err(ConnectError::Busy)), "{second:?}");
        let third = tokio::spawn(async move { connect_async(&ep, WITHIN).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        listener.accept().unwrap();
        third.await.unwrap().unwrap();
    }

    /// The server is this process, so to a client of another user it is a stranger. `None` when
    /// elevated: every client allows root, and the administrators who own an elevated process's pipe.
    fn stranger(ep: &Endpoint) -> Option<Endpoint> {
        (!beals_instance::is_elevated()).then(|| Endpoint {
            #[cfg(unix)]
            user: ep.user.wrapping_add(1),
            #[cfg(windows)]
            user: format!("{}1", ep.user),
            ..ep.clone()
        })
    }

    #[test]
    fn a_server_of_another_user_is_refused() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let _listener = bind(&ep, None).unwrap();
        let Some(other) = stranger(&ep) else { return };
        match connect(&other, WITHIN) {
            Err(ConnectError::Io(e)) => assert_eq!(e.kind(), io::ErrorKind::PermissionDenied),
            Err(e) => panic!("{e:?}"),
            Ok(_) => panic!("connected to a server of another user"),
        }
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn a_server_of_another_user_is_refused_async() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let _listener = crate::bind_async(&ep, None).unwrap();
        let Some(other) = stranger(&ep) else { return };
        match connect_async(&other, WITHIN).await {
            Err(ConnectError::Io(e)) => assert_eq!(e.kind(), io::ErrorKind::PermissionDenied),
            Err(e) => panic!("{e:?}"),
            Ok(_) => panic!("connected to a server of another user"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn check_server_allows_the_user_and_root() {
        assert!(check_server(Ok(1000), 1000).is_ok());
        assert!(check_server(Ok(0), 1000).is_ok());
        assert!(matches!(
            check_server(Ok(1001), 1000),
            Err(ConnectError::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied
        ));
        let unknown = io::Error::other("the peer's user id is unknown");
        assert!(matches!(
            check_server(Err(unknown), 1000),
            Err(ConnectError::Io(_))
        ));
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
