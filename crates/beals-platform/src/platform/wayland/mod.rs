//! Focus and window lists on Wayland.
//!
//! The process has one connection to the compositor, on a thread of its own: window handles belong to a
//! connection, so this is what makes a `WindowId` mean the same window in every call and watch. It is made
//! at the first call and stays, so a call only reads what is known by then.
//!
//! Another compositor (KDE, GNOME) needs a module like `wlr` that feeds `Model`, and its probe after wlr's
//! in `choose`.

mod mailbox;
mod model;
mod wlr;

use std::ffi::OsString;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use wayland_client::EventQueue;

use self::mailbox::Mailbox;
use self::model::Model;
use crate::backend::{Choice, Failed, WINDOWS};
use crate::watch::guarded;
#[cfg(feature = "focus")]
use crate::{FocusFilter, Focused, backend::FOCUS};
use crate::{Unsupported, Watch, Window, WindowEvent};

/// How long a call waits for a compositor that doesn't answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(1);

/// What a working connection knows, and who listens.
#[derive(Default)]
struct Open {
    model: Model,
    windows: Vec<Arc<Mailbox<WindowEvent>>>,
    #[cfg(feature = "focus")]
    focus: Vec<Arc<Mailbox<Option<Focused>>>>,
    /// The compositor sends no more.
    finished: bool,
}

impl Open {
    /// Hands the changes to the watches, and forgets those that were dropped.
    fn deliver(&mut self) {
        let changes = self.model.settle();
        for event in changes.windows {
            self.windows.retain(|watch| watch.send(event));
        }
        #[cfg(feature = "focus")]
        if changes.focus.is_some() {
            let focused = self.model.focused();
            self.focus.retain(|watch| watch.send(focused.clone()));
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.windows.iter().for_each(|watch| watch.end());
        #[cfg(feature = "focus")]
        self.focus.iter().for_each(|watch| watch.end());
    }
}

enum Phase {
    Starting,
    Ready(Open),
    Failed(Failed),
}

struct Session {
    phase: Mutex<Phase>,
    changed: Condvar,
    started: Instant,
}

impl Session {
    /// Connects to `socket` on a new thread: a compositor that hangs must not hang the app.
    fn start(socket: PathBuf) -> Arc<Session> {
        let session = Arc::new(Session {
            phase: Mutex::new(Phase::Starting),
            changed: Condvar::new(),
            started: Instant::now(),
        });
        let ending = Ending(Arc::clone(&session));
        let spawned = thread::Builder::new()
            .name("beals-wayland".into())
            .spawn(move || {
                let session = &ending.0;
                let why = session.run(&socket);
                session.set(Phase::Failed(why));
            });
        if let Err(e) = spawned {
            session.set(Phase::Failed(Failed::Now(e.to_string())));
        }
        session
    }

    fn lock(&self) -> MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, phase: Phase) {
        *self.lock() = phase;
        self.changed.notify_all();
    }

    /// Reads the compositor's events until the connection ends, and returns why it did.
    fn run(&self, socket: &Path) -> Failed {
        let connected = UnixStream::connect(socket)
            .map_err(|e| Failed::Now(format!("can't connect to the compositor: {e}")))
            .and_then(wlr::connect);
        let mut queue = match connected {
            Ok((queue, open)) => {
                self.set(Phase::Ready(open));
                queue
            }
            Err(failed) => return failed,
        };
        loop {
            // In one go under the lock, so that a call never sees half a focus change.
            if let Phase::Ready(open) = &mut *self.lock() {
                if let Err(e) = queue.dispatch_pending(open) {
                    return Failed::Now(e.to_string());
                }
                open.deliver();
                if open.finished {
                    return Failed::Now("the compositor stopped telling of windows".into());
                }
            }
            if let Err(e) = read(&queue) {
                return Failed::Now(format!("lost the compositor: {e}"));
            }
        }
    }

    /// Whether a new connection may do better.
    fn is_over(&self) -> bool {
        matches!(*self.lock(), Phase::Failed(Failed::Now(_)))
    }

    /// Runs `f` once connected, waiting for that until `ANSWER_LIMIT` after the start.
    fn with<T>(&self, f: impl FnOnce(&mut Open) -> T) -> Result<T, Failed> {
        let left = ANSWER_LIMIT.saturating_sub(self.started.elapsed());
        let (mut phase, _) = self
            .changed
            .wait_timeout_while(self.lock(), left, |phase| matches!(phase, Phase::Starting))
            .unwrap_or_else(PoisonError::into_inner);
        match &mut *phase {
            Phase::Ready(open) => Ok(f(open)),
            Phase::Failed(failed) => Err(failed.clone()),
            Phase::Starting => Err(Failed::Now("the compositor doesn't answer".into())),
        }
    }
}

/// Ends the session with its thread, also if that panics.
struct Ending(Arc<Session>);

impl Drop for Ending {
    fn drop(&mut self) {
        if thread::panicking() {
            let why = Failed::Now("the connection's thread panicked".into());
            self.0.set(Phase::Failed(why));
        }
    }
}

/// Waits for events and reads them into the queue.
fn read(queue: &EventQueue<Open>) -> Result<(), wayland_client::backend::WaylandError> {
    use rustix::event::{PollFd, PollFlags, poll};
    use wayland_client::backend::WaylandError;

    queue.flush()?;
    // `None`: some wait in the queue already.
    let Some(guard) = queue.prepare_read() else {
        return Ok(());
    };
    match poll(
        &mut [PollFd::new(&guard.connection_fd(), PollFlags::IN)],
        None,
    ) {
        Ok(_) => {}
        Err(rustix::io::Errno::INTR) => return Ok(()),
        Err(e) => return Err(WaylandError::Io(e.into())),
    }
    match guard.read() {
        Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
        read => read.map(drop),
    }
}

/// The compositor's socket. `WAYLAND_SOCKET` is left alone: it is one connection, meant for the app's own
/// windows.
fn socket(display: Option<OsString>, runtime_dir: Option<OsString>) -> Result<PathBuf, Failed> {
    let missing = |name| Failed::Now(format!("{name} isn't set"));
    let set = |value: Option<OsString>| value.filter(|v| !v.is_empty()).map(PathBuf::from);
    let display = set(display).ok_or_else(|| missing("WAYLAND_DISPLAY"))?;
    if display.is_absolute() {
        return Ok(display);
    }
    let dir = set(runtime_dir).ok_or_else(|| missing("XDG_RUNTIME_DIR"))?;
    Ok(dir.join(display))
}

/// Runs `f` on the process's connection, making one if there is none or it was lost.
fn with<T>(f: impl FnOnce(&mut Open) -> T) -> Result<T, Failed> {
    static CURRENT: Mutex<Option<Arc<Session>>> = Mutex::new(None);
    let session = {
        let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
        match &*current {
            Some(session) if !session.is_over() => Arc::clone(session),
            _ => {
                let env = std::env::var_os;
                let session =
                    Session::start(socket(env("WAYLAND_DISPLAY"), env("XDG_RUNTIME_DIR"))?);
                Arc::clone(current.insert(session))
            }
        }
    };
    session.with(f)
}

/// Runs `f` on the backend chosen for `kind`, and gives that one's name too.
fn choose<T>(
    kind: &Choice,
    f: impl FnOnce(&mut Open) -> T,
) -> Result<(&'static str, T), Unsupported> {
    let backend = kind.get_or_probe(&[(wlr::NAME, &|| with(|_| ()))])?;
    let done = with(f).map_err(|failed| Unsupported {
        tried: vec![(backend, failed.why())],
    })?;
    Ok((backend, done))
}

/// Calls `on` with what comes into `mailbox`, on a thread of the watch's own.
fn watch<T: Send + 'static>(
    name: &str,
    backend: &'static str,
    mailbox: Arc<Mailbox<T>>,
    mut on: impl FnMut(T) + Send + 'static,
) -> Result<Watch, Unsupported> {
    let inbox = Arc::clone(&mailbox);
    let thread = thread::Builder::new().name(name.into()).spawn(move || {
        while let Some(item) = inbox.next() {
            if guarded(|| on(item)).is_none() {
                break;
            }
        }
        inbox.close();
    });
    let thread = thread.map_err(|e| {
        mailbox.close();
        Unsupported {
            tried: vec![(backend, e.to_string())],
        }
    })?;
    let stop = Box::new(move || mailbox.close());
    Ok(Watch::new(backend, vec![], stop, thread))
}

pub(crate) fn app_windows() -> Result<Vec<Window>, Unsupported> {
    choose(&WINDOWS, |open| open.model.windows()).map(|(_, windows)| windows)
}

pub(crate) fn watch_windows(
    on: impl FnMut(WindowEvent) + Send + 'static,
) -> Result<Watch, Unsupported> {
    let mailbox = Arc::new(Mailbox::default());
    let (backend, ()) = choose(&WINDOWS, |open| open.windows.push(Arc::clone(&mailbox)))?;
    watch("beals-windows", backend, mailbox, on)
}

#[cfg(feature = "focus")]
pub(crate) fn focused() -> Result<Option<Focused>, Unsupported> {
    choose(&FOCUS, |open| open.model.focused()).map(|(_, focused)| focused)
}

#[cfg(feature = "focus")]
pub(crate) fn watch_focus(
    filter: FocusFilter,
    mut on: impl FnMut(Option<Focused>) + Send + 'static,
) -> Result<Watch, Unsupported> {
    let mailbox = Arc::new(Mailbox::default());
    let (backend, ()) = choose(&FOCUS, |open| open.focus.push(Arc::clone(&mailbox)))?;
    watch("beals-focus", backend, mailbox, move |focused| {
        // Panels and launchers aren't in the compositor's list: they show as no window.
        if filter == FocusFilter::All || focused.is_some() {
            on(focused);
        }
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    use super::*;

    /// A socket that `serve` answers on, in a folder that lasts as long as the first value.
    fn compositor(serve: impl FnOnce(UnixStream) + Send + 'static) -> (Folder, Arc<Session>) {
        static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("beals-wayland-{}-{n}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        std::fs::create_dir(&folder.0).unwrap();
        let path = folder.0.join("socket");
        let listener = UnixListener::bind(&path).unwrap();
        thread::spawn(move || serve(listener.accept().unwrap().0));
        (folder, Session::start(path))
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_compositor_that_hangs_costs_the_limit_once() {
        let (_folder, session) = compositor(|stream| {
            thread::sleep(Duration::from_secs(10));
            drop(stream);
        });
        let hangs = Err(Failed::Now("the compositor doesn't answer".into()));
        assert_eq!(session.with(|_| ()), hangs);
        let took = session.started.elapsed();
        assert!(took >= ANSWER_LIMIT && took < ANSWER_LIMIT * 3, "{took:?}");
        let again = Instant::now();
        assert_eq!(session.with(|_| ()), hangs);
        assert!(again.elapsed() < ANSWER_LIMIT / 2);
        // It isn't replaced: each new one would leave a thread behind.
        assert!(!session.is_over());
    }

    #[test]
    fn a_compositor_without_the_protocol_is_not_asked_again() {
        let (_folder, session) = compositor(|mut stream| {
            // It asks for the registry (object 2) and a sync (object 3). The answer: object 3, event 0,
            // 12 bytes long, with a serial. So there are no globals.
            let _ = stream.read(&mut [0; 64]);
            let answer = [3_u32, 12 << 16, 0].map(u32::to_ne_bytes);
            stream.write_all(answer.as_flattened()).unwrap();
            let _ = stream.read(&mut [0; 64]);
        });
        let Err(Failed::ForGood(why)) = session.with(|_| ()) else {
            panic!("not refused for good");
        };
        assert!(why.contains("zwlr_foreign_toplevel_manager_v1"), "{why}");
        assert!(!session.is_over());
    }

    #[test]
    fn a_lost_or_missing_compositor_may_come_back() {
        let (_folder, lost) = compositor(drop);
        assert!(matches!(lost.with(|_| ()), Err(Failed::Now(_))));
        assert!(lost.is_over());
        let missing = Session::start("no such socket".into());
        assert!(matches!(missing.with(|_| ()), Err(Failed::Now(_))));
        assert!(missing.is_over());
    }

    #[test]
    fn the_socket_comes_from_the_environment() {
        let get = |display: &str, dir: &str| socket(Some(display.into()), Some(dir.into()));
        assert_eq!(get("wayland-1", "/run/me"), Ok("/run/me/wayland-1".into()));
        assert_eq!(get("/run/other", ""), Ok("/run/other".into()));
        let missing = |name: &str| Err(Failed::Now(format!("{name} isn't set")));
        assert_eq!(get("", "/run/me"), missing("WAYLAND_DISPLAY"));
        assert_eq!(socket(None, None), missing("WAYLAND_DISPLAY"));
        assert_eq!(get("wayland-1", ""), missing("XDG_RUNTIME_DIR"));
    }

    #[test]
    fn a_callback_that_panics_ends_its_watch() {
        let mailbox = Arc::new(Mailbox::default());
        let watch = watch("test", "test", Arc::clone(&mailbox), |_: u8| panic!("x")).unwrap();
        assert!(watch.is_running());
        mailbox.send(1);
        while watch.is_running() {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!mailbox.send(2));
    }
}
