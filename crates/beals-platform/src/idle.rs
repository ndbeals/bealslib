//! How long the user has not touched the keyboard or mouse.

use std::time::Duration;

use crate::{Unsupported, platform};

/// The time since the last keyboard or mouse input of this session.
///
/// # Errors
/// `Unsupported` off Windows, or when Windows can't tell.
pub fn idle_time() -> Result<Duration, Unsupported> {
    platform::idle_time()
}

#[cfg(all(test, not(windows)))]
mod tests {
    #[test]
    fn idle_is_unsupported_here() {
        assert!(super::idle_time().is_err());
    }
}
