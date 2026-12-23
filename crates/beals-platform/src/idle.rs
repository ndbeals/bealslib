//! How long the user has not touched the keyboard or mouse.

use std::time::Duration;

use crate::{Unsupported, platform};

/// The time since the last keyboard or mouse input of this session.
///
/// On Wayland it is zero until there has been no input for 1 s, and counts from the process's first call here
/// at the earliest: the compositor doesn't tell of the time before. So call it once when the app starts. With
/// a compositor that has only version 1 of `ext_idle_notifier_v1` (Sway 1.10, KDE 6.3), it also stays zero while
/// a program keeps the screen on, such as a video player.
///
/// # Errors
/// `Unsupported` off Windows and Wayland, or when Windows or the compositor can't tell.
pub fn idle_time() -> Result<Duration, Unsupported> {
    platform::idle_time()
}

#[cfg(all(test, not(any(windows, target_os = "linux"))))]
mod tests {
    #[test]
    fn idle_is_unsupported_here() {
        assert!(super::idle_time().is_err());
    }
}
