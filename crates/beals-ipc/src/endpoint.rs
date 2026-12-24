//! Where an instance's IPC endpoint lives.

use beals_instance::{Home, Instance};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Longest Unix socket path, in bytes, plus one (`sun_path` holds the path and a NUL): 104 on the
/// BSDs and Apple systems, 108 elsewhere.
#[cfg(unix)]
pub(crate) const MAX_SOCKET_PATH: usize = if cfg!(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)) {
    104
} else {
    108
};

#[cfg(windows)]
const PIPE_PREFIX: &str = r"\\.\pipe\";

/// The address of one instance's endpoint: a named pipe on Windows, a socket file on Unix.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub(crate) address: PathBuf,
    /// The user that owns the endpoint; its peers are checked against it.
    #[cfg(unix)]
    pub(crate) user: u32,
    /// The SID of the user that owns the endpoint; its server is checked against it.
    #[cfg(windows)]
    pub(crate) user: String,
    /// Running as root on behalf of another user.
    pub(crate) acting: bool,
}

impl Endpoint {
    /// The endpoint of `instance`, optionally for one `role` of the app.
    ///
    /// Windows: `\\.\pipe\<prefix>-<SID>-<instance>[-<role>]`. Unix: `ipc.sock` (or
    /// `<role>.sock`) in the instance folder, which this creates.
    ///
    /// # Errors
    ///
    /// Unix: fails when the instance folder cannot be created, the user id is not a number, or
    /// the socket path is not usable. Windows: does not fail.
    pub fn for_instance(
        home: &Home,
        instance: &Instance,
        role: Option<&str>,
    ) -> io::Result<Endpoint> {
        let acting = home.owner().is_some();
        #[cfg(windows)]
        {
            let mut name = format!("{PIPE_PREFIX}{}", home.endpoint_name(instance));
            if let Some(role) = role {
                name.push('-');
                name.push_str(role);
            }
            Ok(Endpoint {
                address: name.into(),
                user: home.user_id().to_owned(),
                acting,
            })
        }
        #[cfg(unix)]
        {
            let file = format!("{}.sock", role.unwrap_or("ipc"));
            let address = home.instance_dir(instance).join(file);
            let user = home.user_id().parse().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "the user id is not a number")
            })?;
            // Before the folder is made, so a path that can't be used leaves nothing behind.
            check_socket_path(&address)?;
            home.paths(instance)?;
            Ok(Endpoint {
                address,
                user,
                acting,
            })
        }
    }

    /// An endpoint at an exact address, for tests and tools, owned by the current (Unix: effective)
    /// user. Windows: a full `\\.\pipe\...` path (the prefix in any case; the address uses `pipe` in
    /// lower case). Unix: a socket path.
    ///
    /// # Errors
    ///
    /// Fails with `InvalidInput` when `address` is not a usable pipe path (Windows) or socket
    /// path (Unix). Windows: fails too when the user's SID cannot be read.
    pub fn raw(address: impl Into<PathBuf>) -> io::Result<Endpoint> {
        let address = address.into();
        #[cfg(windows)]
        {
            // Windows ignores the case of the prefix, interprocess does not: use its spelling.
            let name = address.to_str().and_then(|s| {
                let (prefix, name) = (s.get(..PIPE_PREFIX.len())?, s.get(PIPE_PREFIX.len()..)?);
                (prefix.eq_ignore_ascii_case(PIPE_PREFIX) && !name.is_empty()).then_some(name)
            });
            let Some(name) = name else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!(
                        "{} is not a pipe path ({PIPE_PREFIX}name)",
                        address.display()
                    ),
                ));
            };
            Ok(Endpoint {
                address: format!("{PIPE_PREFIX}{name}").into(),
                user: beals_platform::user_id()?,
                acting: false,
            })
        }
        #[cfg(unix)]
        {
            check_socket_path(&address)?;
            Ok(Endpoint {
                address,
                user: rustix::process::geteuid().as_raw(),
                acting: false,
            })
        }
    }

    #[must_use]
    pub fn address(&self) -> &Path {
        &self.address
    }
}

/// A socket path must fit `sun_path`: an error beats a silent truncation.
#[cfg(unix)]
fn check_socket_path(path: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let len = path.as_os_str().as_bytes().len();
    if len >= MAX_SOCKET_PATH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "socket path {} is {len} bytes, but the limit is {} (MAX_SOCKET_PATH {MAX_SOCKET_PATH})",
                path.display(),
                MAX_SOCKET_PATH - 1,
            ),
        ));
    }
    Ok(())
}

/// Whether a process at the other end of a connection may talk to an endpoint owned by `user`:
/// that user, or root. A server checks who connects, and a client who serves it.
#[cfg(unix)]
pub(crate) fn peer_allowed(peer: u32, user: u32) -> bool {
    peer == user || peer == 0
}

/// Whether a pipe owned by `owner` was made by `user` or by SYSTEM, or by an administrator: an
/// elevated daemon's pipe belongs to the Administrators group, not to its user, and a normal
/// client may not open that daemon's token to see more. As with root on Unix, nothing is lost: an
/// administrator can reach every user's processes and files anyway.
#[cfg(windows)]
pub(crate) fn server_allowed(owner: &str, user: &str) -> bool {
    const SYSTEM: &str = "S-1-5-18";
    const ADMINISTRATORS: &str = "S-1-5-32-544";
    owner == user || owner == SYSTEM || owner == ADMINISTRATORS
}

/// Why connecting to an endpoint failed.
#[derive(Debug)]
pub enum ConnectError {
    /// Nothing is listening.
    NotRunning,
    /// Something is listening, but this user may not use it.
    AccessDenied,
    /// The listener has no free slot right now; try again.
    Busy,
    Io(io::Error),
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::NotRunning => f.write_str("nothing is listening on the endpoint"),
            ConnectError::AccessDenied => f.write_str("access to the endpoint was denied"),
            ConnectError::Busy => f.write_str("the endpoint is busy"),
            ConnectError::Io(e) => write!(f, "connecting failed: {e}"),
        }
    }
}

impl std::error::Error for ConnectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConnectError::Io(e) => Some(e),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beals_instance::App;

    #[cfg(windows)]
    fn home(app: App) -> Home {
        Home::new(app).unwrap()
    }

    #[test]
    #[cfg(windows)]
    fn windows_names_match_the_apps() {
        let sid = beals_platform::user_id().unwrap();
        let pcpanel = home(App::new("pcpanel-rs", "pcpanel", "PCPANEL"));
        let ep = Endpoint::for_instance(&pcpanel, &Instance::default_instance(), None).unwrap();
        assert_eq!(
            ep.address(),
            Path::new(&format!(r"\\.\pipe\pcpanel-{sid}-default"))
        );
        let lghub = home(App::new("lghub-rs", "lghub", "LGHUB"));
        let ep =
            Endpoint::for_instance(&lghub, &Instance::default_instance(), Some("gui")).unwrap();
        assert_eq!(
            ep.address(),
            Path::new(&format!(r"\\.\pipe\lghub-{sid}-default-gui"))
        );
    }

    #[test]
    #[cfg(unix)]
    fn unix_socket_is_in_the_instance_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let app = App::new("beals-ipc-test", "bealsipctest", "BEALSIPCTEST");
        let home = Home::at(app, tmp.path()).unwrap();
        let instance = Instance::new("ep").unwrap();
        let dir = home.paths(&instance).unwrap().instance_dir;
        let ep = Endpoint::for_instance(&home, &instance, None).unwrap();
        assert_eq!(ep.address(), dir.join("ipc.sock"));
        let ep = Endpoint::for_instance(&home, &instance, Some("gui")).unwrap();
        assert_eq!(ep.address(), dir.join("gui.sock"));
    }

    #[test]
    #[cfg(unix)]
    fn a_too_long_socket_path_creates_no_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("x".repeat(150));
        let app = App::new("beals-ipc-test", "bealsipctest", "BEALSIPCTEST");
        let home = Home::at(app, &base).unwrap();
        let err = Endpoint::for_instance(&home, &Instance::new("ep").unwrap(), None).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(!base.exists());
    }

    #[test]
    #[cfg(unix)]
    fn a_long_socket_path_is_an_error() {
        let path = "/tmp/".to_owned() + &"x".repeat(200);
        let err = Endpoint::raw(&path).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let msg = err.to_string();
        assert!(msg.contains(&path), "{msg}");
        assert!(msg.contains("MAX_SOCKET_PATH"), "{msg}");
        assert!(msg.contains(&MAX_SOCKET_PATH.to_string()), "{msg}");
        let fits = "/tmp/".to_owned() + &"x".repeat(MAX_SOCKET_PATH - 1 - 5);
        assert_eq!(fits.len(), MAX_SOCKET_PATH - 1);
        assert!(Endpoint::raw(fits).is_ok());
        let exact = "/tmp/".to_owned() + &"x".repeat(MAX_SOCKET_PATH - 5);
        assert!(Endpoint::raw(exact).is_err());
    }

    #[test]
    #[cfg(windows)]
    fn raw_needs_a_pipe_path() {
        let err = Endpoint::raw("x").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(Endpoint::raw(r"\\.\pipe\x").is_ok());
        assert!(Endpoint::raw(r"\\.\pipe\").is_err());
        // Any case of the prefix is a pipe path, and the address gets the usual spelling.
        let ep = Endpoint::raw(r"\\.\PIPE\X").unwrap();
        assert_eq!(ep.address(), Path::new(r"\\.\pipe\X"));
    }

    #[test]
    #[cfg(windows)]
    fn server_check() {
        let me = "S-1-5-21-1-2-3-1001";
        assert!(server_allowed(me, me));
        assert!(server_allowed("S-1-5-18", me));
        assert!(server_allowed("S-1-5-32-544", me)); // an elevated daemon
        assert!(!server_allowed("S-1-5-21-1-2-3-1002", me));
        assert!(!server_allowed("S-1-5-32-545", me));
    }

    #[test]
    #[cfg(unix)]
    fn peer_check() {
        assert!(peer_allowed(1000, 1000));
        assert!(peer_allowed(0, 1000));
        assert!(!peer_allowed(1001, 1000));
    }
}
