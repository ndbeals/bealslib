//! One window per instance: the first process keeps it, and a later one has it brought to the front.

use crate::connect::{after, connect_by};
use crate::message::ask_by;
use crate::{AskError, ConnectError, Endpoint, Listener, answer, bind};
use beals_instance::{InstanceLock, LockError, Paths, acquire_as};
use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long [`claim_window`] waits for the open window to come to the front.
pub const SHOW_TIMEOUT: Duration = Duration::from_secs(2);

const SHOW: &[u8; 4] = b"show";
const RAISED: &[u8; 2] = b"ok";

/// What [`claim_window`] found.
#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "made once per process; only Windows is over the limit"
)]
pub enum Claim {
    /// This process has the window. Keep the value for as long as the window is open.
    First(OnlyWindow),
    /// Another process has it, and has brought it to the front: exit.
    Shown,
}

/// Why [`claim_window`] neither got the window nor brought the open one to the front.
#[derive(Debug)]
pub enum ClaimError {
    /// The lock or the endpoint can't be used, so nobody knows whether a window is open. As with any
    /// error of [`beals_instance::acquire`], don't open one.
    Claim(io::Error),
    /// Another process has the window and didn't bring it to the front in time. `TimedOut` in
    /// `error` means that it is hung, or still starting; `NotRunning`, that it doesn't listen.
    NoAnswer {
        /// The other process, if it is known.
        pid: Option<u32>,
        error: AskError,
    },
}

impl fmt::Display for ClaimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClaimError::Claim(e) => write!(f, "could not claim the window: {e}"),
            ClaimError::NoAnswer { pid, error } => {
                f.write_str("the open window ")?;
                if let Some(pid) = pid {
                    write!(f, "(pid {pid}) ")?;
                }
                write!(f, "did not come to the front: {error}")
            }
        }
    }
}

impl std::error::Error for ClaimError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ClaimError::Claim(e) => Some(e),
            ClaimError::NoAnswer { error, .. } => Some(error),
        }
    }
}

/// A later process asks for the window to come to the front. Raise it, then call
/// [`raised`](Self::raised). Dropping this instead says that the window is closing: the other
/// process waits for its turn to have the window.
#[derive(Debug)]
pub struct Show(mpsc::Sender<()>);

impl Show {
    /// Tells the other process that the window has come to the front, so that it exits.
    pub fn raised(self) {
        // Fails only if the other process gave up.
        let _ = self.0.send(());
    }
}

/// This process's hold on the window. Dropping it lets the next process have a window.
#[derive(Debug)]
pub struct OnlyWindow {
    endpoint: Endpoint,
    closing: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Dropped last: `drop` below ends the listener first.
    _lock: InstanceLock,
}

impl Drop for OnlyWindow {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        // Wakes the thread, which waits for a connection. If that fails, it stays until the process ends.
        // Held until the thread has ended: Windows drops a connection that is closed before it is accepted.
        let woken = connect_by(&self.endpoint, Instant::now() + SHOW_TIMEOUT);
        if woken.is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

/// Takes the window of an instance, or has the open one brought to the front.
///
/// The process that holds the lock `stem` in `paths` has the window, and listens on `endpoint` (one of
/// its own: [`Endpoint::for_instance`] with a role such as `gui`). `on_show` is called for each later
/// process, on a thread of its own: send the [`Show`] to the thread of the window.
///
/// The later process waits for the answer, [`SHOW_TIMEOUT`] at most, so call this before anything of the
/// GUI is started. If the first one ends in that time, it gets the window itself. On Windows it passes on
/// its right to take the foreground, so that the first one's `SetForegroundWindow` works.
///
/// Nothing ties the lock to `endpoint`, as with [`bind`].
///
/// # Errors
///
/// [`ClaimError::NoAnswer`] if another process has the window and it doesn't come to the front, and
/// [`ClaimError::Claim`] for anything else.
pub fn claim_window(
    paths: &Paths,
    stem: &str,
    endpoint: &Endpoint,
    on_show: impl Fn(Show) + Send + Sync + 'static,
) -> Result<Claim, ClaimError> {
    claim_within(paths, stem, endpoint, SHOW_TIMEOUT, on_show)
}

fn claim_within(
    paths: &Paths,
    stem: &str,
    endpoint: &Endpoint,
    limit: Duration,
    on_show: impl Fn(Show) + Send + Sync + 'static,
) -> Result<Claim, ClaimError> {
    let deadline = Instant::now() + limit;
    loop {
        let pid = match acquire_as(paths, stem, "window") {
            Ok(lock) => {
                return listen(endpoint, lock, on_show)
                    .map(Claim::First)
                    .map_err(ClaimError::Claim);
            }
            Err(LockError::AlreadyRunning { pid, .. }) => pid,
            Err(LockError::Io(e)) => return Err(ClaimError::Claim(e)),
        };
        let max = u32::try_from(RAISED.len()).unwrap_or(u32::MAX);
        let error = match ask_by(endpoint, SHOW, max, deadline, pass_foreground) {
            Ok(_) => return Ok(Claim::Shown),
            Err(error) => error,
        };
        // It doesn't listen yet, or its window or the whole process is just going.
        let passing = match &error {
            AskError::Connect(e) => matches!(e, ConnectError::NotRunning),
            AskError::Io(e) => e.kind() != io::ErrorKind::TimedOut,
        };
        if !passing || Instant::now() >= deadline {
            return Err(ClaimError::NoAnswer { pid, error });
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// [`ask`](crate::ask), for a request that brings the other process's window to the front.
///
/// On Windows it passes on this process's right to take the foreground, as [`claim_window`] does, so
/// that the other one's `SetForegroundWindow` works. Elsewhere it is the same as `ask`.
///
/// # Errors
///
/// Those of [`ask`](crate::ask).
pub fn ask_to_front(
    endpoint: &Endpoint,
    request: &[u8],
    max_answer: u32,
    timeout: Duration,
) -> Result<Vec<u8>, AskError> {
    ask_by(
        endpoint,
        request,
        max_answer,
        after(timeout),
        pass_foreground,
    )
}

fn listen(
    endpoint: &Endpoint,
    lock: InstanceLock,
    on_show: impl Fn(Show) + Send + Sync + 'static,
) -> io::Result<OnlyWindow> {
    let listener = bind(endpoint, Some(&lock))?;
    let closing = Arc::new(AtomicBool::new(false));
    let thread = thread::Builder::new()
        .name("window-shows".to_owned())
        .spawn({
            let closing = closing.clone();
            move || accept(&listener, &closing, Arc::new(on_show))
        })?;
    Ok(OnlyWindow {
        endpoint: endpoint.clone(),
        closing,
        thread: Some(thread),
        _lock: lock,
    })
}

fn accept(
    listener: &Listener,
    closing: &AtomicBool,
    on_show: Arc<impl Fn(Show) + Send + Sync + 'static>,
) {
    loop {
        let accepted = listener.accept();
        if closing.load(Ordering::Acquire) {
            return;
        }
        let Ok(stream) = accepted else {
            // Don't spin on an error that stays.
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        let on_show = on_show.clone();
        // A thread each: one that says nothing, or waits for a hung window, holds up no other.
        let max = u32::try_from(SHOW.len()).unwrap_or(u32::MAX);
        thread::spawn(move || {
            let _ = answer(stream, max, SHOW_TIMEOUT, |request| {
                if request != SHOW {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let (raised, answered) = mpsc::channel();
                on_show(Show(raised));
                // The other process waits no longer either.
                match answered.recv_timeout(SHOW_TIMEOUT) {
                    Ok(()) => Ok(RAISED.to_vec()),
                    Err(e) => Err(io::Error::other(e)),
                }
            });
        });
    }
}

/// Lets the process that serves `stream` take the foreground. Windows gives that right only to the process
/// that the user started or clicked last, which is this one. By the pipe and not the PID file: that can be
/// behind.
#[cfg(windows)]
fn pass_foreground(stream: &crate::Stream) {
    if let Ok(pid) = stream.server_process_id() {
        crate::platform::windows::allow_foreground(pid);
    }
}

/// Nothing to pass: here no process has such a right (X11), or it needs a token that only the
/// compositor gives (Wayland).
#[cfg(unix)]
fn pass_foreground(_: &crate::Stream) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect;
    use crate::connect::tests::Place;
    use std::sync::Mutex;

    const STEM: &str = "app-gui";
    const SHORT: Duration = Duration::from_millis(300);

    struct Test {
        _dir: tempfile::TempDir,
        paths: Paths,
        endpoint: Endpoint,
        _place: Place,
    }

    fn test() -> Test {
        let (dir, place) = (tempfile::tempdir().unwrap(), Place::new());
        Test {
            paths: Paths::for_dir(dir.path().to_owned()),
            endpoint: place.endpoint("gui"),
            _dir: dir,
            _place: place,
        }
    }

    impl Test {
        fn claim(
            &self,
            limit: Duration,
            on_show: impl Fn(Show) + Send + Sync + 'static,
        ) -> Result<Claim, ClaimError> {
            claim_within(&self.paths, STEM, &self.endpoint, limit, on_show)
        }

        fn first(&self, on_show: impl Fn(Show) + Send + Sync + 'static) -> OnlyWindow {
            match self.claim(SHOW_TIMEOUT, on_show) {
                Ok(Claim::First(window)) => window,
                other => panic!("{other:?}"),
            }
        }
    }

    fn nobody(_: Show) {
        panic!("asked to show");
    }

    #[test]
    fn a_later_process_has_the_window_shown() {
        let test = test();
        let (shows, shown) = mpsc::channel();
        let _first = test.first(move |show| shows.send(show).unwrap());
        thread::scope(|scope| {
            let second = scope.spawn(|| test.claim(SHOW_TIMEOUT, nobody));
            // It waits until the window has come to the front.
            let show = shown.recv().unwrap();
            assert!(!second.is_finished());
            show.raised();
            assert!(matches!(second.join().unwrap(), Ok(Claim::Shown)));
        });
    }

    #[test]
    fn a_hung_window_is_reported() {
        let test = test();
        let kept = Mutex::new(Vec::new());
        let _first = test.first(move |show| kept.lock().unwrap().push(show));
        let error = test.claim(SHORT, nobody).unwrap_err();
        let ClaimError::NoAnswer { pid, error: ask } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(*pid, Some(std::process::id()));
        assert!(
            matches!(ask, AskError::Io(e) if e.kind() == io::ErrorKind::TimedOut),
            "{ask:?}"
        );
        assert!(
            error.to_string().contains("did not come to the front"),
            "{error}"
        );
    }

    /// Between the first process's lock and its listener.
    #[test]
    fn a_window_that_does_not_listen_yet_is_waited_for() {
        let test = test();
        let lock = acquire_as(&test.paths, STEM, "window").unwrap();
        thread::scope(|scope| {
            let second = scope.spawn(|| test.claim(SHOW_TIMEOUT, nobody));
            thread::sleep(Duration::from_millis(100));
            let _first = listen(&test.endpoint, lock, Show::raised).unwrap();
            assert!(matches!(second.join().unwrap(), Ok(Claim::Shown)));
        });
    }

    #[test]
    fn a_lock_nobody_listens_for_is_reported() {
        let test = test();
        let _lock = acquire_as(&test.paths, STEM, "window").unwrap();
        assert!(matches!(
            test.claim(SHORT, nobody),
            Err(ClaimError::NoAnswer {
                error: AskError::Connect(ConnectError::NotRunning),
                ..
            })
        ));
    }

    /// The first process takes the request and ends: the later one gets the window.
    #[test]
    fn a_window_that_closes_meanwhile_is_taken_over() {
        let test = test();
        let (shows, shown) = mpsc::channel();
        let first = test.first(move |show| shows.send(show).unwrap());
        thread::scope(|scope| {
            let second = scope.spawn(|| test.claim(SHOW_TIMEOUT, nobody));
            let show = shown.recv().unwrap();
            drop(shown);
            drop(first);
            drop(show);
            assert!(matches!(second.join().unwrap(), Ok(Claim::First(_))));
        });
    }

    /// Dropping it ends the listener too, or the next bind would fail on Windows.
    #[test]
    fn a_dropped_window_can_be_claimed_again() {
        let test = test();
        drop(test.first(nobody));
        let _again = test.first(nobody);
    }

    #[test]
    fn a_silent_client_does_not_hold_up_the_next() {
        let test = test();
        let _first = test.first(Show::raised);
        let _silent = connect(&test.endpoint, SHOW_TIMEOUT).unwrap();
        assert!(matches!(
            test.claim(Duration::from_secs(1), nobody),
            Ok(Claim::Shown)
        ));
    }

    /// It is `ask` with one step before the request, which must not get in the way. Whether a window may
    /// come to the front only a desktop tells.
    #[test]
    fn a_request_to_come_to_the_front_is_answered() {
        let place = Place::new();
        let endpoint = place.endpoint("doc");
        let listener = bind(&endpoint, None).unwrap();
        thread::scope(|scope| {
            scope.spawn(|| {
                let stream = listener.accept().unwrap();
                answer(stream, 16, SHOW_TIMEOUT, |request| {
                    Ok([&request[..], b"!"].concat())
                })
            });
            let answered = ask_to_front(&endpoint, b"line 3", 16, SHOW_TIMEOUT).unwrap();
            assert_eq!(answered, b"line 3!");
        });
    }

    /// Nothing else is taken for a request to show.
    #[test]
    fn another_message_is_refused() {
        let test = test();
        let _first = test.first(nobody);
        let asked = crate::ask(&test.endpoint, b"hide", 16, SHOW_TIMEOUT);
        assert!(matches!(asked, Err(AskError::Io(_))), "{asked:?}");
    }
}
