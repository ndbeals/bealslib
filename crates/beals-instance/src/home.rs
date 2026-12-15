//! The account's base folders and per-instance paths.

use std::io;
use std::path::{Path, PathBuf};

use crate::dirs::{Bases, Os, base_folders};
use crate::{App, Instance, MacLayout};

/// A Unix user and group that should own the files (Task 4 makes this real; unused elsewhere).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
}

/// An app and the account folders it uses, resolved once.
#[derive(Debug)]
pub struct Home {
    app: App,
    bases: Bases,
}

impl Home {
    pub fn new(app: App) -> io::Result<Home> {
        // On a native Mac layout the data folder is a sub-folder of the config folder.
        if app.mac_layout == MacLayout::Native
            && app
                .protected
                .iter()
                .any(|name| name.eq_ignore_ascii_case("data"))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a protected folder named `data` clashes with the native Mac data folder",
            ));
        }
        let no_home = || io::Error::new(io::ErrorKind::NotFound, "no home directory found");
        let dirs = directories::BaseDirs::new().ok_or_else(no_home)?;
        // On Unix, Task 4 replaces this home with the one `ActFor` picks.
        #[cfg(windows)]
        let os = Os::Windows {
            roaming: dirs.config_dir().to_path_buf(),
            local: dirs.data_local_dir().to_path_buf(),
        };
        #[cfg(target_os = "macos")]
        let os = Os::Mac(app.mac_layout);
        #[cfg(not(any(windows, target_os = "macos")))]
        let os = Os::Linux;
        let bases = base_folders(&os, dirs.home_dir(), |v| std::env::var_os(v), app.name);
        Ok(Home { app, bases })
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn config_base(&self) -> &Path {
        &self.bases.config
    }

    /// The paths of `instance`, creating its folder.
    pub fn paths(&self, instance: &Instance) -> io::Result<Paths> {
        let dir = if instance.is_default() {
            self.bases.data.clone()
        } else {
            self.bases.data.join("instances").join(instance.name())
        };
        std::fs::create_dir_all(&dir)?;
        Ok(Paths::for_dir(dir))
    }
}

/// Per-instance filesystem locations.
#[derive(Debug, Clone)]
pub struct Paths {
    pub instance_dir: PathBuf,
    pub log_dir: PathBuf,
    // Read by `hand_over` once Task 4 sets it.
    #[allow(dead_code)]
    owner: Option<Owner>,
}

impl Paths {
    /// Paths rooted at an explicit directory (tests).
    pub fn for_dir(instance_dir: PathBuf) -> Paths {
        Paths {
            log_dir: instance_dir.join("logs"),
            instance_dir,
            owner: None,
        }
    }

    /// Gives `path` to the owner. A no-op until Task 4.
    pub fn hand_over(&self, _path: &Path) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_for_a_named_instance() {
        let tmp = tempfile::tempdir().unwrap();
        let home = Home {
            app: App::new("t", "t", "T"),
            bases: Bases {
                config: tmp.path().join("c"),
                data: tmp.path().join("d"),
            },
        };
        let p = home.paths(&Instance::new("test-1").unwrap()).unwrap();
        assert_eq!(
            p.instance_dir,
            tmp.path().join("d").join("instances").join("test-1")
        );
        assert_eq!(p.log_dir, p.instance_dir.join("logs"));
        assert!(p.instance_dir.is_dir());
        let d = home.paths(&Instance::default_instance()).unwrap();
        assert_eq!(d.instance_dir, tmp.path().join("d"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_folders_match_directories() {
        for name in ["pcpanel-rs", "lghub-rs"] {
            let dirs = directories::ProjectDirs::from("", "", name).unwrap();
            let home = Home::new(App::new(name, "x", "X")).unwrap();
            assert_eq!(home.config_base(), dirs.config_dir());
            assert_eq!(home.bases.data, dirs.data_local_dir());
        }
    }
}
