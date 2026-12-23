//! Session events: lock, sleep, wake, the display, and the end of the session.

use crate::{Hold, Unsupported, Watch, platform};

/// What happened to the user's session. A hold keeps the OS waiting until the app drops it, or
/// until its limit (`SLEEP_HOLD_LIMIT`, `ENDING_HOLD_LIMIT`).
#[derive(Debug)]
#[non_exhaustive]
pub enum SessionEvent {
    /// The session was locked (true) or unlocked. Also sent after each wake, which may have
    /// locked it.
    Locked(bool),
    /// The PC is about to sleep.
    Sleeping(Hold),
    /// The PC woke up. Sent once for each wake.
    Woke,
    /// The display turned on (dimmed counts as on) or off.
    DisplayOn(bool),
    /// The user logs off or the PC shuts down.
    Ending(Hold),
}

/// Calls `on` with each session event, on the watch's own thread, until the `Watch` is dropped.
/// The end of the session is never blocked. `missing()` names `Display` when Windows refuses
/// display events.
///
/// # Errors
/// `Unsupported` off Windows, or when the watch's window or thread can't be created.
pub fn watch_session(on: impl FnMut(SessionEvent) + Send + 'static) -> Result<Watch, Unsupported> {
    platform::watch_session(on)
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn session_is_unsupported_here() {
        assert!(watch_session(|_| {}).is_err());
    }
}
