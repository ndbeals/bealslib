//! Focus, window lists and the idle time on Wayland.
//!
//! The process has one connection to the compositor, on a thread of its own: window handles belong to a
//! connection, so this is what makes a `WindowId` mean the same window in every call and watch. It is made
//! at the first call and stays, so a call only reads what is known by then.
//!
//! Another compositor (GNOME, say) needs a module like `wlr` that feeds `Model`, and a line in `BACKENDS`.

#[cfg(feature = "session")]
mod idle;
mod mailbox;
mod model;
mod plasma;
mod wlr;

use std::ffi::OsString;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};

use self::mailbox::Mailbox;
use self::model::Model;
#[cfg(feature = "session")]
use crate::App;
use crate::backend::{Choice, Failed, Probe, WINDOWS};
use crate::watch::guarded;
#[cfg(feature = "focus")]
use crate::{FocusFilter, Focused, backend::FOCUS};
use crate::{Unsupported, Watch, Window, WindowEvent, WindowId};

/// Asks for the windows on a new connection, or says why it can't.
type Bind = fn(&GlobalList, &QueueHandle<Open>) -> Result<(), String>;

/// Those for windows. The first that the compositor has is used.
const BACKENDS: [(&str, Bind); 2] = [(wlr::NAME, wlr::bind), (plasma::NAME, plasma::bind)];

/// How long a call waits for a compositor that doesn't answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(1);

/// The protocols that aren't used, each with the reason.
type Refused = Vec<(&'static str, String)>;

/// What a working connection knows, and who listens.
#[derive(Default)]
struct Open {
    /// What the compositor lacks or this doesn't use, and why.
    refused: Refused,
    #[cfg(feature = "session")]
    idle: idle::Idle,
    model: Model,
    plasma: plasma::Plasma,
    windows: Vec<Arc<Mailbox<WindowEvent>>>,
    #[cfg(feature = "focus")]
    focus: Vec<(FocusFilter, Arc<Mailbox<Option<Focused>>>)>,
    #[cfg(feature = "session")]
    attention: Vec<Arc<Mailbox<App>>>,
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
        #[cfg(feature = "session")]
        for app in changes.attention {
            self.attention.retain(|watch| watch.send(app.clone()));
        }
        #[cfg(feature = "focus")]
        if changes.focus.is_some() {
            let (focused, listed) = (self.model.focused(), self.model.focused_is_listed());
            self.focus.retain(|(filter, watch)| {
                let skip = *filter == FocusFilter::AppWindows && !listed;
                skip || watch.send(focused.clone())
            });
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.windows.iter().for_each(|watch| watch.end());
        #[cfg(feature = "session")]
        self.attention.iter().for_each(|watch| watch.end());
        #[cfg(feature = "focus")]
        self.focus.iter().for_each(|(_, watch)| watch.end());
    }
}

enum Phase {
    Starting,
    Ready(Box<Open>),
    /// It may work the next time.
    Failed(String),
    /// The compositor has nothing of use.
    Refused(Refused),
}

/// Connects and reads the windows there are.
fn connect(socket: &Path) -> Result<(EventQueue<Open>, Open), Phase> {
    let failed = |e: &dyn std::fmt::Display| Phase::Failed(e.to_string());
    let stream = UnixStream::connect(socket)
        .map_err(|e| failed(&format!("can't connect to the compositor: {e}")))?;
    let connection = Connection::from_socket(stream).map_err(|e| failed(&e))?;
    let (globals, mut queue) = registry_queue_init(&connection).map_err(|e| failed(&e))?;
    let (mut refused, mut used) = (vec![], None);
    for (name, bind) in BACKENDS {
        let bound = match used {
            Some(other) => Err(format!("{other} is used")),
            None => bind(&globals, &queue.handle()),
        };
        match bound {
            Ok(()) => used = Some(name),
            Err(why) => refused.push((name, why)),
        }
    }
    #[cfg(feature = "session")]
    match idle::bind(&globals, &queue.handle()) {
        Ok(()) => used = Some(idle::NAME),
        Err(why) => refused.push((idle::NAME, why)),
    }
    if used.is_none() {
        return Err(Phase::Refused(refused));
    }
    let mut open = Open::default();
    open.refused = refused;
    // The second is for what a backend asks about each window that the first one brings.
    for _ in 0..2 {
        queue.roundtrip(&mut open).map_err(|e| failed(&e))?;
    }
    open.deliver();
    Ok((queue, open))
}

/// Never the compositor's own number, which it uses again.
fn new_id() -> WindowId {
    static LAST: AtomicU64 = AtomicU64::new(0);
    WindowId(LAST.fetch_add(1, Ordering::Relaxed) + 1)
}

impl Dispatch<WlRegistry, GlobalListContents> for Open {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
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
                let end = session.run(&socket);
                session.set(end);
            });
        if let Err(e) = spawned {
            session.set(Phase::Failed(e.to_string()));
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

    /// Reads the compositor's events until the connection ends, and returns how it did.
    fn run(&self, socket: &Path) -> Phase {
        let mut queue = match connect(socket) {
            Ok((queue, open)) => {
                self.set(Phase::Ready(Box::new(open)));
                queue
            }
            Err(end) => return end,
        };
        loop {
            // In one go under the lock, so that a call never sees half a focus change.
            if let Phase::Ready(open) = &mut *self.lock() {
                if let Err(e) = queue.dispatch_pending(open) {
                    return Phase::Failed(e.to_string());
                }
                open.deliver();
                if open.finished {
                    return Phase::Failed("the compositor stopped telling of windows".into());
                }
            }
            if let Err(e) = read(&queue) {
                return Phase::Failed(format!("lost the compositor: {e}"));
            }
        }
    }

    /// Whether a new connection may do better.
    fn is_over(&self) -> bool {
        matches!(*self.lock(), Phase::Failed(_))
    }

    /// Runs `f` if `backend` is used. Waits for the connection until `ANSWER_LIMIT` after the
    /// start.
    fn with<T>(&self, backend: &str, f: impl FnOnce(&mut Open) -> T) -> Result<T, Failed> {
        let left = ANSWER_LIMIT.saturating_sub(self.started.elapsed());
        let (mut phase, _) = self
            .changed
            .wait_timeout_while(self.lock(), left, |phase| matches!(phase, Phase::Starting))
            .unwrap_or_else(PoisonError::into_inner);
        let refused = match &*phase {
            Phase::Ready(open) => &open.refused,
            Phase::Refused(refused) => refused,
            Phase::Failed(why) => return Err(Failed::Now(why.clone())),
            Phase::Starting => return Err(Failed::Now("the compositor doesn't answer".into())),
        };
        let why = refused.iter().find(|(name, _)| *name == backend);
        let why = why.map(|(_, why)| why.clone());
        match (why, &mut *phase) {
            (None, Phase::Ready(open)) => Ok(f(open)),
            (why, _) => Err(Failed::ForGood(why.unwrap_or_default())),
        }
    }
}

/// Ends the session with its thread, also if that panics.
struct Ending(Arc<Session>);

impl Drop for Ending {
    fn drop(&mut self) {
        if thread::panicking() {
            let why = "the connection's thread panicked".into();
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
fn with<T>(backend: &str, f: impl FnOnce(&mut Open) -> T) -> Result<T, Failed> {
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
    session.with(backend, f)
}

/// Runs `f` on the backend chosen for `kind`, and gives that one's name too.
fn choose<T>(
    kind: &Choice,
    f: impl FnOnce(&mut Open) -> T,
) -> Result<(&'static str, T), Unsupported> {
    let probes = BACKENDS.map(|(name, _)| (name, move || with(name, |_| ())));
    let probes: Vec<Probe<'_>> = probes
        .iter()
        .map(|(name, probe)| (*name, probe as _))
        .collect();
    let backend = kind.get_or_probe(&probes)?;
    let done = with(backend, f).map_err(|failed| Unsupported {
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

/// Only KDE tells of it.
#[cfg(feature = "session")]
pub(crate) fn watch_attention(on: impl FnMut(App) + Send + 'static) -> Result<Watch, Unsupported> {
    let mailbox = Arc::new(Mailbox::default());
    let join = with(plasma::NAME, |open| {
        open.attention.push(Arc::clone(&mailbox))
    });
    join.map_err(|failed| Unsupported {
        tried: vec![(plasma::NAME, failed.why())],
    })?;
    watch("beals-attention", plasma::NAME, mailbox, on)
}

#[cfg(feature = "session")]
pub(crate) fn idle_time() -> Result<Duration, Unsupported> {
    with(idle::NAME, |open| open.idle.time()).map_err(|failed| Unsupported {
        tried: vec![(idle::NAME, failed.why())],
    })
}

#[cfg(feature = "focus")]
pub(crate) fn focused() -> Result<Option<Focused>, Unsupported> {
    choose(&FOCUS, |open| open.model.focused()).map(|(_, focused)| focused)
}

#[cfg(feature = "focus")]
pub(crate) fn watch_focus(
    filter: FocusFilter,
    on: impl FnMut(Option<Focused>) + Send + 'static,
) -> Result<Watch, Unsupported> {
    let mailbox = Arc::new(Mailbox::default());
    let (backend, ()) = choose(&FOCUS, |open| {
        open.focus.push((filter, Arc::clone(&mailbox)));
    })?;
    watch("beals-focus", backend, mailbox, on)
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
        assert_eq!(session.with(wlr::NAME, |_| ()), hangs);
        let took = session.started.elapsed();
        assert!(took >= ANSWER_LIMIT && took < ANSWER_LIMIT * 3, "{took:?}");
        let again = Instant::now();
        assert_eq!(session.with(wlr::NAME, |_| ()), hangs);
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
        let Err(Failed::ForGood(why)) = session.with(wlr::NAME, |_| ()) else {
            panic!("not refused for good");
        };
        assert!(why.contains("zwlr_foreign_toplevel_manager_v1"), "{why}");
        let Err(Failed::ForGood(why)) = session.with(plasma::NAME, |_| ()) else {
            panic!("not refused for good");
        };
        assert!(why.contains("org_kde_plasma_window_management"), "{why}");
        #[cfg(feature = "session")]
        {
            let Err(Failed::ForGood(why)) = session.with(idle::NAME, |_| ()) else {
                panic!("not refused for good");
            };
            assert!(why.contains("ext_idle_notifier_v1"), "{why}");
        }
        assert!(!session.is_over());
    }

    #[test]
    fn a_lost_or_missing_compositor_may_come_back() {
        let (_folder, lost) = compositor(drop);
        assert!(matches!(lost.with(wlr::NAME, |_| ()), Err(Failed::Now(_))));
        assert!(lost.is_over());
        let missing = Session::start("no such socket".into());
        assert!(matches!(
            missing.with(wlr::NAME, |_| ()),
            Err(Failed::Now(_))
        ));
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
