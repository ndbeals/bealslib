//! Apps that ask for the user's attention.

use crate::{App, Unsupported, Watch, platform};

/// Calls `on` with each app that asks for the user's attention (on Windows, by a flash of its taskbar
/// button), on the watch's own thread, until the `Watch` is dropped. On Windows it uses Explorer's
/// shell hook, so it needs Explorer running. On Linux only KDE Plasma tells of them; `on` gets an app when one of its
/// windows begins to ask.
///
/// # Errors
/// `Unsupported` off Windows and KDE Plasma, or when the hidden window, the shell hook or the thread can't be
/// created, such as when Explorer isn't running.
pub fn watch_attention(on: impl FnMut(App) + Send + 'static) -> Result<Watch, Unsupported> {
    platform::watch_attention(on)
}

#[cfg(all(test, not(any(windows, target_os = "linux"))))]
mod tests {
    #[test]
    fn attention_is_unsupported_here() {
        assert!(super::watch_attention(|_| {}).is_err());
    }
}
