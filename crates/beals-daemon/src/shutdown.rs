//! Why the daemon is stopping: the first reason requested wins and the token is cancelled.

use std::sync::{Arc, OnceLock};

use tokio_util::sync::CancellationToken;

/// A shutdown token and the reason it was cancelled.
pub struct Shutdown<R> {
    token: CancellationToken,
    reason: Arc<OnceLock<R>>,
}

// Not derived: that would require `R: Default`/`R: Clone`.
impl<R> Clone for Shutdown<R> {
    fn clone(&self) -> Self {
        Self {
            token: self.token.clone(),
            reason: self.reason.clone(),
        }
    }
}

impl<R> Default for Shutdown<R> {
    fn default() -> Self {
        Self {
            token: CancellationToken::new(),
            reason: Arc::new(OnceLock::new()),
        }
    }
}

impl<R> Shutdown<R> {
    /// Records `reason` unless one is recorded already (the first wins), then cancels the token.
    pub fn request(&self, reason: R) {
        let _ = self.reason.set(reason);
        self.token.cancel();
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

/// Requests shutdown with `reason` on the first OS stop signal: Ctrl+C and SIGTERM on Unix;
/// Ctrl+C, console close, logoff and system shutdown on Windows. The handlers are installed
/// before this returns (it needs a Tokio runtime), so a signal sent right after is not lost.
/// A signal that cannot be listened for is ignored.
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
        tokio::spawn(async move {
            tokio::select! {
                () = recv_unix(&mut int) => {}
                () = recv_unix(&mut term) => {}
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

    #[cfg(unix)]
    #[tokio::test]
    async fn sigterm_requests_shutdown() {
        let s = Shutdown::<&'static str>::default();
        let _task = on_os_signals(&s, "signal");
        rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::TERM)
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), s.token().cancelled())
            .await
            .unwrap();
        assert_eq!(s.reason(), Some("signal"));
    }
}
