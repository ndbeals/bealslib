//! The account's base folders and per-instance paths.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use beals_platform::acting_for_user::{CheckedDir, User};

use crate::dirs::{Bases, Os, base_folders};
use crate::{ActFor, App, Instance, MacLayout, WindowsLayout};

/// A Unix user and group that should own the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
}

/// The account whose files the process works on.
#[derive(Debug)]
#[cfg_attr(windows, allow(dead_code))]
pub(crate) struct Account {
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
    /// Not the user the process runs as.
    pub other: bool,
}

/// Picks the account for `act_for`. Only root (`euid` 0) acts for anyone else; for any other
/// process `act_for` is ignored, so a user cannot talk their way into another's files. `lookup`
/// gives an account's home folder and primary group.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn account(
    act_for: ActFor,
    euid: u32,
    env: impl Fn(&str) -> Option<OsString>,
    lookup: impl Fn(u32) -> io::Result<(PathBuf, u32)>,
) -> io::Result<Account> {
    let uid = match act_for {
        ActFor::Uid(uid) if euid == 0 => uid,
        ActFor::Invoker if euid == 0 => ["SUDO_UID", "PKEXEC_UID"]
            .iter()
            .find_map(|var| env(var)?.to_str()?.parse().ok())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "acting for the invoking user, but neither SUDO_UID nor PKEXEC_UID names one",
                )
            })?,
        _ => euid,
    };
    let other = uid != euid;
    let found = lookup(uid);
    let (home, gid) = if other {
        found? // never fall back to root's home for someone else
    } else {
        let home = env("HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        match (home, found) {
            (Some(home), Ok((_, gid))) => (home, gid),
            (Some(home), Err(_)) => (home, uid),
            (None, found) => found?,
        }
    };
    Ok(Account {
        uid,
        gid,
        home,
        other,
    })
}

/// The base folders of `account`. When acting for another user, the XDG variables are the
/// invoker's (root's), not theirs, so they are ignored.
#[cfg_attr(windows, allow(dead_code))]
fn bases_for(
    account: &Account,
    os: &Os,
    env: impl Fn(&str) -> Option<OsString>,
    name: &str,
) -> Bases {
    let env = |var: &str| {
        if account.other && var.starts_with("XDG_") {
            None
        } else {
            env(var)
        }
    };
    base_folders(os, &account.home, env, name)
}

/// The Windows layout `app` asks for, on these base folders.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_os(app: &App, roaming: PathBuf, local: PathBuf) -> Os {
    match app.windows_layout {
        WindowsLayout::Split => Os::Windows { roaming, local },
        WindowsLayout::Flat => Os::WindowsFlat { roaming, local },
    }
}

/// An app and the account folders it uses, resolved once.
#[derive(Debug)]
pub struct Home {
    app: App,
    bases: Bases,
    user_id: String,
    owner: Option<Owner>,
}

impl Home {
    /// Finds the user's folders for `app`.
    ///
    /// # Errors
    ///
    /// Fails if `app` protects a folder named `data` on a native Mac layout, if the home
    /// directory or user can't be found, or (acting for another user) if that user can't be
    /// looked up.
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
        #[cfg(windows)]
        let (bases, user_id, owner) = {
            let no_home = || io::Error::new(io::ErrorKind::NotFound, "no home directory found");
            let dirs = directories::BaseDirs::new().ok_or_else(no_home)?;
            let os = windows_os(
                &app,
                dirs.config_dir().to_path_buf(),
                dirs.data_local_dir().to_path_buf(),
            );
            let bases = base_folders(&os, dirs.home_dir(), |v| std::env::var_os(v), app.name);
            (bases, beals_platform::user_id()?, None)
        };
        #[cfg(unix)]
        let (bases, user_id, owner) = {
            use crate::platform::unix::{geteuid, lookup};
            let account = account(app.act_for, geteuid(), |v| std::env::var_os(v), lookup)?;
            #[cfg(target_os = "macos")]
            let os = Os::Mac(app.mac_layout);
            #[cfg(not(target_os = "macos"))]
            let os = Os::Linux;
            let bases = bases_for(&account, &os, |v| std::env::var_os(v), app.name);
            let owner = account.other.then_some(Owner {
                uid: account.uid,
                gid: account.gid,
            });
            (bases, account.uid.to_string(), owner)
        };
        Ok(Home {
            app,
            bases,
            user_id,
            owner,
        })
    }

    /// [`Home::new`] with its folders under `base` (`config` and `data`) and never acting for another
    /// user, so that a test leaves the account's own folders alone.
    ///
    /// # Errors
    ///
    /// Fails as [`Home::new`] does.
    #[doc(hidden)]
    pub fn at(app: App, base: &Path) -> io::Result<Home> {
        let mut home = Home::new(App {
            act_for: ActFor::Me,
            ..app
        })?;
        home.bases = Bases {
            config: base.join("config"),
            data: base.join("data"),
        };
        Ok(home)
    }

    #[must_use]
    pub fn app(&self) -> &App {
        &self.app
    }

    #[must_use]
    pub fn config_base(&self) -> &Path {
        &self.bases.config
    }

    /// The SID on Windows; the acting user's uid, in decimal, on Unix.
    #[must_use]
    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    /// `(uid, gid)` when acting for another user, for `RealFs::with_owner`; else `None`
    /// (always on Windows).
    #[must_use]
    pub fn owner(&self) -> Option<(u32, u32)> {
        self.owner.map(|o| (o.uid, o.gid))
    }

    /// `<endpoint_prefix>-<user_id>-<instance>`.
    #[must_use]
    pub fn endpoint_name(&self, instance: &Instance) -> String {
        format!(
            "{}-{}-{}",
            self.app.endpoint_prefix,
            self.user_id,
            instance.name()
        )
    }

    /// The folder of `instance`, without creating it as [`Home::paths`] does: to look for something in it, such as
    /// another instance's lock.
    #[must_use]
    pub fn instance_dir(&self, instance: &Instance) -> PathBuf {
        if instance.is_default() {
            self.bases.data.clone()
        } else {
            self.bases.data.join("instances").join(instance.name())
        }
    }

    /// The paths of `instance`, creating its folder (and any missing parents, which go to the
    /// owner too). On Unix a new instance folder is `0700`: it holds the logs and the IPC socket.
    /// Missing parents are too, except above the data folder when acting for another user. A folder
    /// that exists keeps its mode.
    ///
    /// # Errors
    ///
    /// Returns the I/O error if the folder can't be created or handed over to the owner.
    pub fn paths(&self, instance: &Instance) -> io::Result<Paths> {
        let mut paths = Paths::for_dir(self.instance_dir(instance));
        paths.owner = self.owner;
        #[cfg(unix)]
        if paths.owner.is_some() {
            if !instance.is_default() {
                // The default instance's own folder, above this one, must be made private too.
                let mut above = paths.clone();
                above.instance_dir.clone_from(&self.bases.data);
                above.open_dir(true)?;
            }
            paths.open_dir(true)?;
            return Ok(paths);
        }
        let missing: Vec<PathBuf> = paths
            .instance_dir
            .ancestors()
            .take_while(|p| !p.exists())
            .map(Path::to_path_buf)
            .collect();
        let mut folders = std::fs::DirBuilder::new();
        folders.recursive(true);
        // Windows and macOS keep other users out of the folders above this one; Linux may not.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folders, 0o700);
        folders.create(&paths.instance_dir)?;
        // Outermost first, so a failure leaves the parents handed over.
        for created in missing.iter().rev() {
            paths.hand_over(created)?;
        }
        Ok(paths)
    }
}

/// Per-instance filesystem locations.
#[derive(Debug, Clone)]
pub struct Paths {
    pub instance_dir: PathBuf,
    pub log_dir: PathBuf,
    pub(crate) owner: Option<Owner>,
    /// Besides root, the uid whose symlinks are followed when acting for another user (tests set
    /// their own; see `beals_platform::acting_for_user`).
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) trust: u32,
}

impl Paths {
    /// `(uid, gid)` when acting for another user; else `None` (always on Windows).
    #[must_use]
    pub fn owner(&self) -> Option<(u32, u32)> {
        self.owner.map(|o| (o.uid, o.gid))
    }

    /// Paths rooted at an explicit directory (tests).
    #[must_use]
    pub fn for_dir(instance_dir: PathBuf) -> Paths {
        Paths {
            log_dir: instance_dir.join("logs"),
            instance_dir,
            owner: None,
            trust: 0,
        }
    }

    /// Gives the folder `path` to the owner when acting for another user; otherwise does nothing.
    /// It is reached without following a symlink the user could have planted (Unix). Never a file:
    /// by path, a file root made can't be told from one of root's that the user linked or moved
    /// there.
    ///
    /// Pass only a folder the app has just made itself: a user can move a folder of root's that
    /// already lies in their own folder to that name, and would then be given it.
    ///
    /// # Errors
    ///
    /// Returns the I/O error if `path` is a symlink, is not a folder, or can't be given to the
    /// owner (Unix only; elsewhere this never fails).
    pub fn hand_over(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        if let Some(user) = self.user() {
            return user.hand_over(path);
        }
        let _ = path;
        Ok(())
    }
}

#[cfg(unix)]
impl Paths {
    /// The other user root acts for, if it does.
    fn user(&self) -> Option<User> {
        self.owner.map(|Owner { uid, gid }| User {
            uid,
            gid,
            trust: self.trust,
        })
    }

    /// The instance folder, held open, when acting for another user: reached without following a
    /// symlink the user could have planted (see `beals_platform::acting_for_user`). `create` makes
    /// the missing folders and hands each over. `None` when not acting for another user.
    pub(crate) fn open_dir(&self, create: bool) -> io::Result<Option<CheckedDir>> {
        self.user()
            .map(|user| {
                if create {
                    let private = rustix::fs::Mode::from_raw_mode(0o700);
                    user.make_dir(&self.instance_dir, private, true)
                } else {
                    user.open_dir(&self.instance_dir)
                }
            })
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::ffi::OsString;

    use crate::ActFor;

    fn no_env(_: &str) -> Option<OsString> {
        None
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "must match the lookup signature `account` takes"
    )]
    fn lookup(uid: u32) -> io::Result<(PathBuf, u32)> {
        Ok((PathBuf::from(format!("/home/u{uid}")), uid + 5000)) // path-ok
    }

    #[test]
    fn me_is_the_current_user() {
        let a = account(ActFor::Me, 1000, no_env, lookup).unwrap();
        assert_eq!((a.uid, a.gid, a.other), (1000, 6000, false));
        assert_eq!(a.home, PathBuf::from("/home/u1000")); // path-ok
        let a = account(ActFor::Me, 0, |_| Some("1000".into()), lookup).unwrap();
        assert_eq!((a.uid, a.other), (0, false));
    }

    #[test]
    fn invoker_uses_sudo_uid_then_pkexec_uid() {
        let sudo = |v: &str| (v == "SUDO_UID").then(|| OsString::from("1000"));
        let a = account(ActFor::Invoker, 0, sudo, lookup).unwrap();
        assert_eq!((a.uid, a.gid, a.other), (1000, 6000, true));
        assert_eq!(a.home, PathBuf::from("/home/u1000")); // path-ok
        let pkexec = |v: &str| (v == "PKEXEC_UID").then(|| OsString::from("1001"));
        let a = account(ActFor::Invoker, 0, pkexec, lookup).unwrap();
        assert_eq!((a.uid, a.other), (1001, true));
    }

    #[test]
    fn explicit_uid_wins() {
        let sudo = |v: &str| (v == "SUDO_UID").then(|| OsString::from("1000"));
        let a = account(ActFor::Uid(42), 0, sudo, lookup).unwrap();
        assert_eq!((a.uid, a.other), (42, true));
    }

    #[test]
    fn invoker_without_a_user_is_refused() {
        let e = account(ActFor::Invoker, 0, no_env, lookup).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        let junk = |_: &str| Some(OsString::from("not-a-number"));
        let e = account(ActFor::Invoker, 0, junk, lookup).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_missing_account_is_an_error_when_acting_for_another_user() {
        let gone = |_| Err(io::Error::from(io::ErrorKind::NotFound));
        let e = account(ActFor::Uid(42), 0, no_env, gone).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn not_root_ignores_act_for() {
        let sudo = |v: &str| (v == "SUDO_UID").then(|| OsString::from("0"));
        let a = account(ActFor::Invoker, 1000, sudo, lookup).unwrap();
        assert_eq!((a.uid, a.other), (1000, false));
        let a = account(ActFor::Uid(0), 1000, no_env, lookup).unwrap();
        assert_eq!((a.uid, a.other), (1000, false));
    }

    #[test]
    fn acting_for_a_user_ignores_roots_xdg_variables() {
        let env = |v: &str| match v {
            "XDG_CONFIG_HOME" => Some(OsString::from("/root/.config")),
            "XDG_DATA_HOME" => Some(OsString::from("/root/.local/share")),
            "SUDO_UID" => Some(OsString::from("1000")),
            _ => None,
        };
        let a = account(ActFor::Invoker, 0, env, |_| {
            Ok((PathBuf::from("/home/u"), 1000)) // path-ok
        })
        .unwrap();
        let b = bases_for(&a, &Os::Linux, env, "app");
        assert_eq!(b.config, PathBuf::from("/home/u/.config/app")); // path-ok
        assert_eq!(b.data, PathBuf::from("/home/u/.local/share/app")); // path-ok
        // Not acting for another user: the variables count.
        let me = account(ActFor::Me, 0, env, |_| Ok((PathBuf::from("/root"), 0))).unwrap();
        assert_eq!(
            bases_for(&me, &Os::Linux, env, "app").config,
            PathBuf::from("/root/.config/app")
        );
    }

    fn test_home(tmp: &Path) -> Home {
        Home {
            app: App::new("t", "lghub", "T"),
            bases: Bases {
                config: tmp.join("c"),
                data: tmp.join("d"),
            },
            user_id: "S-1".to_owned(),
            owner: None,
        }
    }

    #[test]
    fn endpoint_name_shape() {
        let home = test_home(Path::new("x"));
        assert_eq!(
            home.endpoint_name(&Instance::default_instance()),
            "lghub-S-1-default"
        );
        assert_eq!(home.user_id(), "S-1");
        assert_eq!(home.owner(), None);
    }

    #[test]
    fn endpoint_names_are_golden() {
        for (prefix, literal) in [
            ("lghub", "lghub-S-1-default"),
            ("pcpanel", "pcpanel-S-1-default"),
        ] {
            let mut home = test_home(Path::new("x"));
            home.app = App::new("t", prefix, "T");
            assert_eq!(home.endpoint_name(&Instance::default_instance()), literal);
        }
        assert_eq!(
            test_home(Path::new("x")).endpoint_name(&Instance::new("work").unwrap()),
            "lghub-S-1-work"
        );
    }

    #[cfg(windows)]
    #[test]
    fn endpoint_matches_lghub() {
        let home = Home::new(App::new("lghub-rs", "lghub", "LGHUB")).unwrap();
        assert_eq!(
            home.endpoint_name(&Instance::default_instance()),
            format!("lghub-{}-default", beals_platform::user_id().unwrap())
        );
    }

    #[cfg(unix)]
    #[test]
    fn hand_over_is_a_noop_for_me() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::for_dir(tmp.path().to_path_buf());
        assert!(paths.hand_over(tmp.path()).is_ok());
        assert!(paths.hand_over(&tmp.path().join("missing")).is_ok());
    }

    #[test]
    fn at_keeps_everything_under_its_base() {
        let tmp = tempfile::tempdir().unwrap();
        let home = Home::at(App::new("t", "lghub", "T"), tmp.path()).unwrap();
        assert!(home.config_base().starts_with(tmp.path()));
        for instance in [Instance::default_instance(), Instance::new("x").unwrap()] {
            let p = home.paths(&instance).unwrap();
            assert!(p.instance_dir.starts_with(tmp.path()), "{p:?}");
        }
        assert_eq!(home.owner(), None);
        let real = Home::new(App::new("t", "lghub", "T")).unwrap();
        assert_eq!(home.user_id(), real.user_id());
    }

    /// A home in the flat Windows layout, with both bases under `tmp`.
    fn flat_home(tmp: &Path, protected: &'static [&'static str]) -> Home {
        let app = App {
            windows_layout: WindowsLayout::Flat,
            protected,
            ..App::new("app", "app", "T")
        };
        let os = windows_os(&app, tmp.join("roaming"), tmp.join("local"));
        Home {
            app,
            bases: base_folders(&os, tmp, no_env, app.name),
            user_id: "S-1".to_owned(),
            owner: None,
        }
    }

    #[test]
    fn the_windows_layout_is_split_unless_asked() {
        assert_eq!(App::new("t", "t", "T").windows_layout, WindowsLayout::Split);
        let os = windows_os(&App::new("app", "app", "T"), "R".into(), "L".into());
        let b = base_folders(&os, Path::new("H"), no_env, "app");
        assert_eq!(b.config, Path::new("R").join("app").join("config"));
        assert_eq!(b.data, Path::new("L").join("app").join("data"));
    }

    #[test]
    fn flat_named_instances_stay_in_the_data_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let home = flat_home(tmp.path(), &[]);
        let data = tmp.path().join("local").join("app");
        let default = Instance::default_instance();
        let paths = home.paths(&default).unwrap();
        assert_eq!(paths.instance_dir, data);
        assert_eq!(paths.log_dir, data.join("logs"));
        let config = home
            .config_dir_with(&default, &paths, None, false, no_env)
            .unwrap();
        assert_eq!(config.path, tmp.path().join("roaming").join("app"));

        let work = Instance::new("work").unwrap();
        let paths = home.paths(&work).unwrap();
        assert_eq!(paths.instance_dir, data.join("instances").join("work"));
        let config = home
            .config_dir_with(&work, &paths, None, false, no_env)
            .unwrap();
        assert_eq!(config.path, paths.instance_dir.join("config"));
    }

    #[test]
    fn flat_still_refuses_the_real_config_folders() {
        let tmp = tempfile::tempdir().unwrap();
        // One protected name is the app's own: `<roaming>` then holds the real config folder under it.
        let home = flat_home(tmp.path(), &["profiles", "app"]);
        let work = Instance::new("work").unwrap();
        let paths = home.paths(&work).unwrap();
        let roaming = tmp.path().join("roaming");
        let real = roaming.join("app");
        let choose = |flag: &Path| home.config_dir_with(&work, &paths, Some(flag), false, no_env);
        for flag in [
            real.clone(),
            real.join("profiles"),
            real.join("x").join(".."),
            roaming.clone(),
        ] {
            let got = choose(&flag);
            assert!(
                matches!(got, Err(crate::ConfigDirError::ProtectedDir { .. })),
                "{flag:?}: {got:?}"
            );
        }
        // The split layout's folder is only a folder inside the real one, as any other.
        assert!(choose(&real.join("config")).is_ok());
        assert!(choose(&tmp.path().join("elsewhere")).is_ok());
    }

    #[test]
    fn at_keeps_config_and_data_apart_in_the_flat_layout() {
        let tmp = tempfile::tempdir().unwrap();
        let app = App {
            windows_layout: WindowsLayout::Flat,
            ..App::new("t", "t", "T")
        };
        let home = Home::at(app, tmp.path()).unwrap();
        let data = home.instance_dir(&Instance::default_instance());
        assert!(home.config_base().starts_with(tmp.path()) && data.starts_with(tmp.path()));
        assert!(!home.config_base().starts_with(&data) && !data.starts_with(home.config_base()));
    }

    #[test]
    fn acting_for_a_user_ignores_the_config_dir_variable() {
        let tmp = tempfile::tempdir().unwrap();
        let mut home = test_home(tmp.path());
        let paths = Paths::for_dir(tmp.path().join("i"));
        let custom = tmp.path().join("custom");
        let env = |var: &str| (var == "T_CONFIG_DIR").then(|| custom.clone().into_os_string());
        let me = Instance::default_instance();

        let got = home.config_dir_with(&me, &paths, None, false, env).unwrap();
        assert_eq!((got.path, got.custom), (custom.clone(), true));
        home.owner = Some(Owner { uid: 1, gid: 1 });
        let got = home.config_dir_with(&me, &paths, None, false, env).unwrap();
        assert_eq!(
            (got.path, got.custom),
            (home.config_base().to_owned(), false)
        );
    }

    /// The user's other programs can set the variable, and the app would write there as admin.
    #[test]
    fn an_elevated_process_ignores_the_config_dir_variable() {
        let tmp = tempfile::tempdir().unwrap();
        let home = test_home(tmp.path());
        let paths = Paths::for_dir(tmp.path().join("i"));
        let custom = tmp.path().join("custom");
        let env = |var: &str| (var == "T_CONFIG_DIR").then(|| custom.clone().into_os_string());
        let me = Instance::default_instance();

        let got = home.config_dir_with(&me, &paths, None, true, env).unwrap();
        assert_eq!(
            (got.path, got.custom),
            (home.config_base().to_owned(), false)
        );
        let flag = tmp.path().join("flag");
        let got = home
            .config_dir_with(&me, &paths, Some(&flag), true, env)
            .unwrap();
        assert_eq!((got.path, got.custom), (flag, true));

        // It still names a real folder: that of the user's own, not elevated, default instance.
        let other = Instance::new("test-1").unwrap();
        let got = home.config_dir_with(&other, &paths, Some(&custom), true, env);
        assert!(
            matches!(got, Err(crate::ConfigDirError::ProtectedDir { .. })),
            "{got:?}"
        );
    }

    #[test]
    fn paths_for_a_named_instance() {
        let tmp = tempfile::tempdir().unwrap();
        let home = test_home(tmp.path());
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

    /// Others must not read the logs or reach the socket in it, whatever the umask.
    #[cfg(unix)]
    #[test]
    fn a_new_instance_folder_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let mut home = test_home(tmp.path());
        // A named instance first: its folder is inside the default one's.
        let private = |home: &Home| {
            for instance in [Instance::new("x").unwrap(), Instance::default_instance()] {
                let dir = home.paths(&instance).unwrap().instance_dir;
                let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{}", dir.display());
            }
        };
        private(&home);
        if !crate::is_elevated() {
            home.bases.data = tmp.path().join("for-user");
            home.owner = Some(Owner {
                uid: rustix::process::geteuid().as_raw(),
                gid: rustix::process::getegid().as_raw(),
            });
            private(&home);
        }
    }

    /// Acting for a user (who is really us, so no root is needed): none of their symlinks is
    /// followed, not as a folder on the way and not as the instance folder, and nothing is made
    /// behind one.
    #[cfg(unix)]
    #[test]
    fn acting_for_a_user_never_follows_their_symlinks() {
        use std::os::unix::fs::symlink;

        if crate::is_elevated() {
            return; // root's own symlinks are always followed
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut home = test_home(tmp.path());
        home.owner = Some(Owner {
            uid: rustix::process::geteuid().as_raw(),
            gid: rustix::process::getegid().as_raw(),
        });
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("canary"), "keep").unwrap();
        let named = Instance::new("x").unwrap();
        let refused = |home: &Home, instance: &Instance| {
            let e = home.paths(instance).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
            assert!(e.to_string().contains("symlink"), "{e}");
        };
        let untouched = || {
            let names: Vec<_> = std::fs::read_dir(&elsewhere).unwrap().collect();
            assert_eq!(names.len(), 1, "{names:?}");
            assert_eq!(
                std::fs::read_to_string(elsewhere.join("canary")).unwrap(),
                "keep"
            );
        };

        // The data folder, a folder on the way to a named instance.
        let data = tmp.path().join("d");
        symlink(&elsewhere, &data).unwrap();
        refused(&home, &named);
        refused(&home, &Instance::default_instance());
        untouched();

        // The instance folder itself.
        std::fs::remove_file(&data).unwrap();
        std::fs::create_dir_all(data.join("instances")).unwrap();
        symlink(&elsewhere, data.join("instances").join("x")).unwrap();
        refused(&home, &named);
        untouched();

        // Without the link, it works, and the folders are made.
        std::fs::remove_file(data.join("instances").join("x")).unwrap();
        let p = home.paths(&named).unwrap();
        assert!(p.instance_dir.is_dir());
        let deeper = home.paths(&Instance::new("y").unwrap()).unwrap();
        assert!(deeper.instance_dir.is_dir());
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
