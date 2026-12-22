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
    pub windows_layout: WindowsLayout,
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
            windows_layout: WindowsLayout::Split,
            act_for: ActFor::Me,
        }
    }
}

/// Where a Mac app keeps its files. Does nothing on other OSes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacLayout {
    /// `~/.config` and `~/.local/share`, as on Linux.
    Xdg,
    /// `~/Library/Application Support`.
    Native,
}

/// Where a Windows app keeps its files. Does nothing on other OSes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsLayout {
    /// `%APPDATA%\<name>\config` and `%LOCALAPPDATA%\<name>\data`.
    Split,
    /// `%APPDATA%\<name>` and `%LOCALAPPDATA%\<name>`, for an app that already keeps its files there.
    Flat,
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
