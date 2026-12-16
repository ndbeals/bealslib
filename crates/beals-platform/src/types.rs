//! Types every backend shares.

use std::fmt;
use std::path::PathBuf;

/// An app, as far as the OS lets us see it. Wayland protocols give no pid; Windows can't read a
/// protected process's path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub pid: Option<u32>,
    pub exe: Option<PathBuf>,
    /// The file name ("cs2.exe"); the app id where there is no file.
    pub name: String,
    /// Windows AUMID, macOS bundle id, Wayland app_id.
    pub id: Option<String>,
}

/// A window, by the OS's own number. Compared, hashed, sent between threads; no meaning to the
/// app. Only the platform module can make one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(#[cfg_attr(not(windows), allow(dead_code))] pub(crate) u64);

/// No backend could do the call: each one tried, and why it failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsupported {
    pub tried: Vec<(&'static str, String)>,
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.tried.is_empty() {
            return f.write_str("not supported on this OS");
        }
        f.write_str("no backend: ")?;
        for (i, (name, why)) in self.tried.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{name}: {why}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Unsupported {}

/// What a watch can deliver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Focus,
    Lock,
    Sleep,
    Display,
    Ending,
    Flash,
    WindowChanges,
}

/// What a watch could not deliver, and what it did instead.
#[derive(Debug, Default)]
pub struct Report {
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_names_each_backend() {
        let one = Unsupported {
            tried: vec![("wlr", "no global".into())],
        }
        .to_string();
        assert!(one.contains("wlr") && one.contains("no global"), "{one}");
        let two = Unsupported {
            tried: vec![("wlr", "no global".into()), ("x11", "no display".into())],
        }
        .to_string();
        assert_eq!(two, "no backend: wlr: no global; x11: no display");
        assert_eq!(
            Unsupported { tried: vec![] }.to_string(),
            "not supported on this OS"
        );
    }
}
