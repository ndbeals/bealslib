//! The config and data base folders per OS, as pure functions so every layout is tested everywhere.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::MacLayout;

#[derive(Debug)]
pub(crate) struct Bases {
    pub config: PathBuf,
    pub data: PathBuf,
}

// Only one variant is built per OS; the layouts are all tested everywhere.
#[allow(dead_code)]
pub(crate) enum Os {
    Windows { roaming: PathBuf, local: PathBuf },
    WindowsFlat { roaming: PathBuf, local: PathBuf },
    Linux,
    Mac(MacLayout),
}

pub(crate) fn base_folders(
    os: &Os,
    home: &Path,
    env: impl Fn(&str) -> Option<OsString>,
    name: &str,
) -> Bases {
    // XDG says a relative path is invalid and ignored. `has_root` equals `is_absolute` on Unix
    // and lets the Unix layouts be tested on Windows too.
    let xdg = |var: &str, fallback: &[&str]| {
        env(var)
            .map(PathBuf::from)
            .filter(|p| p.has_root())
            .unwrap_or_else(|| fallback.iter().fold(home.to_path_buf(), |p, s| p.join(s)))
            .join(name)
    };
    match os {
        Os::Windows { roaming, local } => Bases {
            config: roaming.join(name).join("config"),
            data: local.join(name).join("data"),
        },
        Os::WindowsFlat { roaming, local } => Bases {
            config: roaming.join(name),
            data: local.join(name),
        },
        Os::Linux | Os::Mac(MacLayout::Xdg) => Bases {
            config: xdg("XDG_CONFIG_HOME", &[".config"]),
            data: xdg("XDG_DATA_HOME", &[".local", "share"]),
        },
        Os::Mac(MacLayout::Native) => {
            let config = home.join("Library").join("Application Support").join(name);
            Bases {
                data: config.join("data"),
                config,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<OsString> {
        None
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn windows_layout() {
        let os = Os::Windows {
            roaming: p("R"),
            local: p("L"),
        };
        let b = base_folders(&os, Path::new("H"), none, "lghub-rs");
        assert_eq!(b.config, p("R").join("lghub-rs").join("config"));
        assert_eq!(b.data, p("L").join("lghub-rs").join("data"));
    }

    #[test]
    fn windows_flat_layout() {
        let os = Os::WindowsFlat {
            roaming: p("R"),
            local: p("L"),
        };
        let b = base_folders(&os, Path::new("H"), none, "app");
        assert_eq!(b.config, p("R").join("app"));
        assert_eq!(b.data, p("L").join("app"));
    }

    #[test]
    fn linux_defaults_and_xdg() {
        let b = base_folders(&Os::Linux, Path::new("H"), none, "lghub-rs");
        assert_eq!(b.config, p("H").join(".config").join("lghub-rs"));
        assert_eq!(b.data, p("H").join(".local").join("share").join("lghub-rs"));

        let set =
            |v: &'static str| move |k: &str| (k == "XDG_CONFIG_HOME").then(|| OsString::from(v));
        let b = base_folders(&Os::Linux, Path::new("H"), set("/x"), "lghub-rs");
        assert_eq!(b.config, p("/x").join("lghub-rs"));
        let b = base_folders(&Os::Linux, Path::new("H"), set("x"), "lghub-rs");
        assert_eq!(b.config, p("H").join(".config").join("lghub-rs"));
    }

    #[test]
    fn mac_layouts() {
        let xdg = base_folders(&Os::Mac(MacLayout::Xdg), Path::new("H"), none, "lghub-rs");
        let linux = base_folders(&Os::Linux, Path::new("H"), none, "lghub-rs");
        assert_eq!((xdg.config, xdg.data), (linux.config, linux.data));

        let b = base_folders(
            &Os::Mac(MacLayout::Native),
            Path::new("H"),
            none,
            "lghub-rs",
        );
        let base = p("H")
            .join("Library")
            .join("Application Support")
            .join("lghub-rs");
        assert_eq!(b.data, base.join("data"));
        assert_eq!(b.config, base);
    }
}
