//! Why the daemon is stopping: the first reason requested wins and the token is cancelled.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tokio_util::sync::CancellationToken;

/// What is kept until the stop has finished; `None` once it has.
type Holds = Arc<Mutex<Option<Vec<Box<dyn Send>>>>>;

/// A shutdown token and the reason it was cancelled.
pub struct Shutdown<R> {
    token: CancellationToken,
    reason: Arc<OnceLock<R>>,
    holds: Holds,
}

// Not derived: that would require `R: Default`/`R: Clone`.
impl<R> Clone for Shutdown<R> {
    fn clone(&self) -> Self {
        Self {
            token: self.token.clone(),
            reason: self.reason.clone(),
            holds: self.holds.clone(),
        }
    }
}

impl<R> Default for Shutdown<R> {
    fn default() -> Self {
        Self {
            token: CancellationToken::new(),
            reason: Arc::new(OnceLock::new()),
            holds: Arc::new(Mutex::new(Some(Vec::new()))),
        }
    }
}

impl<R> Shutdown<R> {
    /// Records `reason` unless one is recorded already (the first wins), then cancels the token.
    pub fn request(&self, reason: R) {
        let _ = self.reason.set(reason);
        self.token.cancel();
    }

    /// Like [`Shutdown::request`], and keeps `hold` until [`Shutdown::finished`] (dropping it at
    /// once if that was called already). For `beals_platform`'s `SessionEvent::Ending`, whose hold
    /// makes Windows wait with the log-off or shutdown.
    pub fn request_holding(&self, reason: R, hold: impl Send + 'static) {
        if let Some(holds) = &mut *self.holds.lock().unwrap_or_else(PoisonError::into_inner) {
            holds.push(Box::new(hold));
        }
        self.request(reason);
    }

    /// The daemon has stopped: drops what [`Shutdown::request_holding`] kept. Call it once the
    /// stop plan has run, and before dropping a `beals_platform` session `Watch`, which otherwise
    /// waits for the hold's limit.
    pub fn finished(&self) {
        let holds = self
            .holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(holds);
    }

    #[must_use]
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }

    /// The recorded reason, if any.
    #[must_use]
    pub fn reason(&self) -> Option<R>
    where
        R: Clone,
    {
        self.reason.get().cloned()
    }
}

#[cfg(windows)]
macro_rules! recv_win {
    ($sig:expr) => {
        async {
            match &mut $sig {
                Some(sig) => {
                    sig.recv().await;
                }
                None => std::future::pending::<()>().await,
            }
        }
    };
}

/// Requests shutdown with `reason` on the first OS stop signal: Ctrl+C, SIGTERM and a closed terminal
/// (SIGHUP, unless it is ignored, as under `nohup`) on Unix; Ctrl+C and console close on Windows. The handlers are installed before this returns (it needs a
/// Tokio runtime), so a signal sent right after is not lost. A signal that cannot be listened for is
/// ignored.
///
/// **Log-off and shutdown on Windows need `beals_platform`'s `SessionEvent::Ending`** (see
/// [`Shutdown::request_holding`]). This listens for their console events too, but per Microsoft's
/// `SetConsoleCtrlHandler` page (which covers Windows 7 to 10) Windows doesn't send those to a
/// process that loads `user32.dll` (or `gdi32.dll`), as any with a window does. By the
/// `HandlerRoutine` page it also ends other interactive programs before it sends them. Neither
/// is tested here: both claims come from those pages.
pub fn on_os_signals<R: Clone + Send + Sync + 'static>(
    s: &Shutdown<R>,
    reason: R,
) -> tokio::task::JoinHandle<()> {
    let s = s.clone();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut int = signal(SignalKind::interrupt()).ok();
        let mut term = signal(SignalKind::terminate()).ok();
        let mut hangup = (!crate::platform::unix::hangup_ignored())
            .then(|| signal(SignalKind::hangup()).ok())
            .flatten();
        tokio::spawn(async move {
            tokio::select! {
                () = recv_unix(&mut int) => {}
                () = recv_unix(&mut term) => {}
                () = recv_unix(&mut hangup) => {}
            }
            s.request(reason);
        })
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows as w;
        let mut c = w::ctrl_c().ok();
        let mut close = w::ctrl_close().ok();
        let mut logoff = w::ctrl_logoff().ok();
        let mut down = w::ctrl_shutdown().ok();
        tokio::spawn(async move {
            tokio::select! {
                () = recv_win!(c) => {}
                () = recv_win!(close) => {}
                () = recv_win!(logoff) => {}
                () = recv_win!(down) => {}
            }
            s.request(reason);
        })
    }
}

#[cfg(unix)]
async fn recv_unix(sig: &mut Option<tokio::signal::unix::Signal>) {
    match sig {
        Some(sig) => {
            sig.recv().await;
        }
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_reason_wins_and_cancels() {
        let s = Shutdown::<&'static str>::default();
        assert_eq!(s.reason(), None);
        s.request("requested");
        s.request("failed");
        assert!(s.token().is_cancelled());
        assert_eq!(s.reason(), Some("requested"));
    }

    #[test]
    fn clone_needs_no_clone_reason() {
        struct NotClone;
        let a = Shutdown::<NotClone>::default();
        let b = a.clone();
        b.request(NotClone);
        assert!(a.token().is_cancelled());
    }

    /// A hold, and a way to see whether it was dropped.
    fn hold() -> (Arc<()>, std::sync::Weak<()>) {
        let hold = Arc::new(());
        let seen = Arc::downgrade(&hold);
        (hold, seen)
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_is_kept_until_the_stop_plan_has_finished() {
        use crate::plan::{ms, secs};
        let s = Shutdown::<&'static str>::default();
        let (ending, held) = hold();
        s.clone().request_holding("session ending", ending);
        assert!(s.token().is_cancelled());
        assert_eq!(s.reason(), Some("session ending"));
        crate::stop_plan! {
            limit: secs(4);
            devices (ms(500)) => tokio::time::sleep(ms(200)),
        }
        .run()
        .await;
        assert!(held.upgrade().is_some(), "held while the plan ran");
        s.finished();
        assert!(held.upgrade().is_none(), "released once it finished");
    }

    #[test]
    fn a_hold_that_comes_while_stopping_is_kept_too() {
        let s = Shutdown::<&'static str>::default();
        s.request("requested");
        let (ending, held) = hold();
        s.request_holding("session ending", ending);
        assert_eq!(s.reason(), Some("requested"));
        assert!(held.upgrade().is_some());
        s.finished();
        assert!(held.upgrade().is_none());
    }

    #[test]
    fn a_hold_that_comes_after_the_end_is_dropped_at_once() {
        let s = Shutdown::<&'static str>::default();
        s.request("requested");
        s.finished();
        let (ending, held) = hold();
        s.request_holding("session ending", ending);
        assert!(held.upgrade().is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn sigterm_and_sighup_request_shutdown() {
        use rustix::process::{Signal, getpid, kill_process};
        // Under `nohup` SIGHUP does nothing, here too.
        let hangup = (!crate::platform::unix::hangup_ignored()).then_some(Signal::HUP);
        for signal in [Some(Signal::TERM), hangup].into_iter().flatten() {
            let s = Shutdown::<&'static str>::default();
            let _task = on_os_signals(&s, "signal");
            kill_process(getpid(), signal).unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(2), s.token().cancelled())
                .await
                .unwrap();
            assert_eq!(s.reason(), Some("signal"));
        }
    }
}
