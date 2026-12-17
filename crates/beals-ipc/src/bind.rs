//! Binding an endpoint, reachable only by its user (and SYSTEM on Windows, root on Unix).

use crate::Endpoint;
use beals_instance::InstanceLock;
use interprocess::local_socket::traits::{Listener as _, StreamCommon};
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Stream, ToFsName};
use std::io;

/// A bound endpoint. On Unix its socket file goes away on drop.
#[derive(Debug)]
pub struct Listener {
    inner: interprocess::local_socket::Listener,
    endpoint: Endpoint,
}

/// Binds `endpoint`, reachable only by its user and SYSTEM (Windows) or root (Unix).
///
/// Windows: remote clients are rejected, and the first pipe instance is created exclusively
/// (interprocess always sets `FILE_FLAG_FIRST_PIPE_INSTANCE`), so binding fails if the name is
/// already taken, by a second listener or a squatter.
///
/// Unix: the socket file has mode 0600. A socket file left at the address by a listener that died
/// is removed only while `lock` is held (no live instance can own it then); anything else there
/// is an `AddrInUse` error and is never touched.
///
/// Keep the `InstanceLock` until the [`Listener`] is dropped: dropping a listener removes
/// whatever file is at its address, and a successor daemon may already own it once the lock is
/// released.
///
/// Nothing ties `lock` to `endpoint`: it is the caller's word that it holds the lock of the
/// instance the endpoint belongs to, and a lock of another instance is not detected.
///
/// # Errors
///
/// Fails when the endpoint is for another user (acting as root), when the address is taken or
/// cannot be bound, or when the security descriptor or user SID cannot be built (Windows).
pub fn bind(endpoint: &Endpoint, lock: Option<&InstanceLock>) -> io::Result<Listener> {
    let inner = options(endpoint, lock)?.create_sync()?;
    #[cfg(all(unix, not(target_os = "linux")))]
    after_bind(endpoint)?;
    Ok(Listener {
        inner,
        endpoint: endpoint.clone(),
    })
}

impl Listener {
    /// The next connection from an allowed peer; connections from other users are dropped.
    ///
    /// # Errors
    ///
    /// Fails when accepting a connection fails.
    pub fn accept(&self) -> io::Result<Stream> {
        loop {
            let stream = self.inner.accept()?;
            if admitted(&stream, &self.endpoint) {
                return Ok(stream);
            }
        }
    }
}

/// [`Listener`] for tokio.
#[cfg(feature = "tokio")]
#[derive(Debug)]
pub struct AsyncListener {
    inner: interprocess::local_socket::tokio::Listener,
    endpoint: Endpoint,
}

/// [`bind`] for tokio; call it inside a runtime. Keep the lock until the listener is dropped, as
/// there; as there, nothing checks that `lock` belongs to `endpoint`'s instance.
///
/// # Errors
///
/// As [`bind`].
#[cfg(feature = "tokio")]
pub fn bind_async(endpoint: &Endpoint, lock: Option<&InstanceLock>) -> io::Result<AsyncListener> {
    let inner = options(endpoint, lock)?.create_tokio()?;
    #[cfg(all(unix, not(target_os = "linux")))]
    after_bind(endpoint)?;
    Ok(AsyncListener {
        inner,
        endpoint: endpoint.clone(),
    })
}

#[cfg(feature = "tokio")]
impl AsyncListener {
    /// The next connection from an allowed peer; connections from other users are dropped.
    ///
    /// # Errors
    ///
    /// Fails when accepting a connection fails.
    pub async fn accept(&self) -> io::Result<interprocess::local_socket::tokio::Stream> {
        use interprocess::local_socket::traits::tokio::Listener as _;
        loop {
            let stream = self.inner.accept().await?;
            if admitted(&stream, &self.endpoint) {
                return Ok(stream);
            }
        }
    }
}

fn options<'a>(
    endpoint: &'a Endpoint,
    lock: Option<&InstanceLock>,
) -> io::Result<ListenerOptions<'a>> {
    if endpoint.acting {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC does not support acting for a user yet",
        ));
    }
    let options =
        ListenerOptions::new().name(endpoint.address.as_path().to_fs_name::<GenericFilePath>()?);
    #[cfg(windows)]
    let options = {
        use crate::platform::windows::{pipe_sddl, security_descriptor};
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        let _ = lock;
        options.security_descriptor(security_descriptor(&pipe_sddl(
            &beals_instance::user_sid()?
        ))?)
    };
    #[cfg(unix)]
    clear_leftover(&endpoint.address, lock)?;
    // Set before bind, so the socket is never reachable with a wider mode.
    #[cfg(target_os = "linux")]
    let options = {
        use interprocess::os::unix::local_socket::ListenerOptionsExt;
        options.mode(0o600)
    };
    Ok(options)
}

/// Other Unix: interprocess cannot set the mode before bind there, so it is set right after.
///
/// This follows a symlink put at the address in the meantime. `rustix::fs::chmodat` with
/// `AtFlags::SYMLINK_NOFOLLOW` would not, but rustix returns `EOPNOTSUPP` for that flag on every
/// `linux_kernel` target (Android is one of these `cfg`s) and passes it on to libc elsewhere, so
/// macOS and BSD support could not be checked from rustix's source: left as it is.
#[cfg(all(unix, not(target_os = "linux")))]
fn after_bind(endpoint: &Endpoint) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&endpoint.address, std::fs::Permissions::from_mode(0o600))
}

/// Removes a socket file a dead listener left at `address`, only with the instance lock held.
/// Without the lock, or for anything that is not a socket (a regular file, a symlink even to a
/// socket), the address is in use and nothing is removed.
#[cfg(unix)]
fn clear_leftover(address: &std::path::Path, lock: Option<&InstanceLock>) -> io::Result<()> {
    use std::os::unix::fs::FileTypeExt;
    match std::fs::symlink_metadata(address) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
        Ok(meta) if lock.is_some() && meta.file_type().is_socket() => std::fs::remove_file(address),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("{} already exists", address.display()),
        )),
    }
}

/// Whether to keep a connection. Windows: always, the pipe's DACL already checked the peer.
/// Unix: only from the endpoint's user or root.
fn admitted(stream: &impl StreamCommon, endpoint: &Endpoint) -> bool {
    #[cfg(unix)]
    match crate::platform::unix::peer_uid(stream) {
        Ok(uid) if crate::endpoint::peer_allowed(uid, endpoint.user) => true,
        Ok(_) => {
            tracing::debug!("refused a connection from another user");
            false
        }
        Err(e) => {
            tracing::debug!("refused a connection whose user is unknown: {e}");
            false
        }
    }
    #[cfg(windows)]
    {
        let _ = (stream, endpoint);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use interprocess::local_socket::traits::Stream as _;
    use interprocess::local_socket::{GenericFilePath, Stream, ToFsName};
    use std::io::ErrorKind;
    #[cfg(unix)]
    use std::{fs, os::unix::fs::FileTypeExt, path::Path};

    /// A fresh place for raw test endpoints: a temporary folder (Unix) or a unique pipe prefix.
    struct Place {
        #[cfg(unix)]
        dir: tempfile::TempDir,
        #[cfg(windows)]
        base: String,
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
                let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Place {
                    base: format!("beals-ipc-test-{}-{n}", std::process::id()),
                }
            }
        }

        /// `<dir>/<name>.sock` (Unix) or `\\.\pipe\<prefix>-<name>`.
        fn endpoint(&self, name: &str) -> Endpoint {
            #[cfg(unix)]
            return Endpoint::raw(self.dir.path().join(format!("{name}.sock"))).unwrap();
            #[cfg(windows)]
            Endpoint::raw(format!(r"\\.\pipe\{}-{name}", self.base)).unwrap()
        }

        #[cfg(unix)]
        fn lock(&self) -> InstanceLock {
            let paths = beals_instance::Paths::for_dir(self.dir.path().to_owned());
            beals_instance::acquire(&paths, "t").unwrap()
        }
    }

    fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
        Stream::connect(endpoint.address().to_fs_name::<GenericFilePath>()?)
    }

    /// A socket file whose listener is gone, as a crashed daemon leaves it.
    #[cfg(unix)]
    fn leftover(path: &Path) {
        drop(std::os::unix::net::UnixListener::bind(path).unwrap());
        assert!(is_socket(path));
    }

    #[cfg(unix)]
    fn is_socket(path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket())
    }

    #[test]
    fn accept_admits_the_same_user() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let listener = bind(&ep, None).unwrap();
        let client = std::thread::spawn({
            let ep = ep.clone();
            move || connect(&ep)
        });
        listener.accept().unwrap();
        client.join().unwrap().unwrap();
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn async_accept_admits_the_same_user() {
        use interprocess::local_socket::traits::tokio::Stream as _;
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let listener = bind_async(&ep, None).unwrap();
        let accept = tokio::spawn(async move { listener.accept().await.map(drop) });
        let name = ep.address().to_fs_name::<GenericFilePath>().unwrap();
        let _client = interprocess::local_socket::tokio::Stream::connect(name)
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), accept)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn pipe_dacl_is_user_and_system_only() {
        use crate::platform::windows::{pipe_sddl, security_descriptor};
        use interprocess::os::windows::security_descriptor::AsSecurityDescriptorExt;
        const DACL_SECURITY_INFORMATION: u32 = 4;
        assert_eq!(
            pipe_sddl("S-1-5-21-1"),
            "D:P(A;;GA;;;S-1-5-21-1)(A;;GA;;;SY)"
        );
        let sid = beals_instance::user_sid().unwrap();
        let sddl = pipe_sddl(&sid);
        let dacl = security_descriptor(&sddl)
            .unwrap()
            .serialize(
                DACL_SECURITY_INFORMATION,
                widestring::U16CStr::to_string_lossy,
            )
            .unwrap();
        // Windows prints the built-in Administrator's SID (RID 500, the CI runner's user) as "LA".
        let user = if sid.ends_with("-500") { "LA" } else { &sid };
        assert_eq!(dacl, pipe_sddl(user));
    }

    /// Control for the test above: interprocess really applies the descriptor, so a pipe whose
    /// DACL admits only SYSTEM refuses us.
    #[cfg(windows)]
    #[test]
    fn security_descriptor_is_applied_to_the_pipe() {
        use interprocess::local_socket::ListenerOptions;
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let sd = crate::platform::windows::security_descriptor("D:P(A;;GA;;;SY)").unwrap();
        let _listener = ListenerOptions::new()
            .name(ep.address().to_fs_name::<GenericFilePath>().unwrap())
            .security_descriptor(sd)
            .create_sync()
            .unwrap();
        let err = connect(&ep).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::PermissionDenied, "{err}");
    }

    #[test]
    fn second_bind_of_the_same_endpoint_fails() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let _first = bind(&ep, None).unwrap();
        assert!(
            bind(&ep, None).is_err(),
            "a second listener on a taken endpoint must be refused"
        );
    }

    #[test]
    fn role_endpoint_is_separate() {
        let place = Place::new();
        let gui = place.endpoint("gui");
        // No tokio runtime here: a window has none.
        let _gui = bind(&gui, None).unwrap();
        assert!(bind(&gui, None).is_err());
        assert!(connect(&gui).is_ok());
        // The main endpoint is still free.
        assert!(bind(&place.endpoint("ipc"), None).is_ok());
    }

    #[test]
    fn acting_for_a_user_is_refused() {
        let place = Place::new();
        let ep = Endpoint {
            acting: true,
            ..place.endpoint("ipc")
        };
        let err = bind(&ep, None).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::PermissionDenied);
        assert!(err.to_string().contains("acting for a user"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn socket_mode_is_0600() {
        use std::os::unix::fs::PermissionsExt;
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let _listener = bind(&ep, None).unwrap();
        let mode = fs::metadata(ep.address()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
    }

    #[cfg(unix)]
    #[test]
    fn leftover_socket_is_removed_with_the_lock() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        leftover(ep.address());
        let lock = place.lock();
        let listener = bind(&ep, Some(&lock)).unwrap();
        let _client = connect(&ep).unwrap();
        listener.accept().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn leftover_socket_without_lock_is_an_error() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        leftover(ep.address());
        let err = bind(&ep, None).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::AddrInUse);
        assert!(
            err.to_string()
                .contains(&ep.address().display().to_string()),
            "{err}"
        );
        assert!(is_socket(ep.address()));
    }

    #[cfg(unix)]
    #[test]
    fn a_regular_file_is_never_removed() {
        let place = Place::new();
        let lock = place.lock();
        let ep = place.endpoint("ipc");
        fs::write(ep.address(), "keep").unwrap();
        assert_eq!(
            bind(&ep, Some(&lock)).unwrap_err().kind(),
            ErrorKind::AddrInUse
        );
        assert_eq!(fs::read_to_string(ep.address()).unwrap(), "keep");

        // Nor a symlink, even to a socket.
        let target = place.dir.path().join("real.sock");
        leftover(&target);
        let link = place.endpoint("link");
        std::os::unix::fs::symlink(&target, link.address()).unwrap();
        assert_eq!(
            bind(&link, Some(&lock)).unwrap_err().kind(),
            ErrorKind::AddrInUse
        );
        assert!(fs::symlink_metadata(link.address()).unwrap().is_symlink());
        assert!(is_socket(&target));
    }

    #[cfg(unix)]
    #[test]
    fn raw_bind_does_not_steal_a_live_socket() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let first = bind(&ep, None).unwrap();
        assert_eq!(bind(&ep, None).unwrap_err().kind(), ErrorKind::AddrInUse);
        assert!(is_socket(ep.address()));
        let _client = connect(&ep).unwrap();
        first.accept().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn listener_file_goes_away_on_drop() {
        let place = Place::new();
        let ep = place.endpoint("ipc");
        let listener = bind(&ep, None).unwrap();
        assert!(is_socket(ep.address()));
        drop(listener);
        assert!(fs::symlink_metadata(ep.address()).is_err());
    }
}
