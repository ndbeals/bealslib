//! What an app tells the library about itself.

/// An app's fixed parameters.
#[derive(Debug, Clone, Copy)]
pub struct App {
    /// Folder name under the config and data bases, e.g. `lghub-rs`.
    pub name: &'static str,
    pub endpoint_prefix: &'static str,
    /// Prefix of the app's environment variables, e.g. `LGHUB` for `LGHUB_INSTANCE`.
    pub env_prefix: &'static str,
    pub protected: &'static [&'static str],
    pub mac_layout: MacLayout,
    pub act_for: ActFor,
}

impl App {
    #[must_use]
    pub fn new(name: &'static str, endpoint_prefix: &'static str, env_prefix: &'static str) -> App {
        App {
            name,
            endpoint_prefix,
            env_prefix,
            protected: &[],
            mac_layout: MacLayout::Xdg,
            act_for: ActFor::Me,
        }
    }
}

/// Where a Mac app keeps its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacLayout {
    /// `~/.config` and `~/.local/share`, as on Linux.
    Xdg,
    /// `~/Library/Application Support`.
    Native,
}

/// Whose files a Unix process works on.
///
/// When root acts for a user, `XDG_*` variables (and `<PREFIX>_CONFIG_DIR`) are ignored, so a
/// user with custom XDG folders won't find the root daemon's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActFor {
    /// The user the process runs as.
    Me,
    /// The user who started it through `sudo` (`SUDO_UID`) or `pkexec` (`PKEXEC_UID`).
    Invoker,
    Uid(u32),
}
