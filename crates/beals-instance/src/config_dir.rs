//! The config folder choice, and the guard that keeps a non-default instance off the real one.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::{Home, Instance, Paths};

/// The chosen config folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigDir {
    pub path: PathBuf,
    /// Chosen by the user (--config-dir or the env var). A custom folder that's missing at
    /// startup isn't created; the instance's own and the default folder are.
    pub custom: bool,
}

/// Why no config folder could be chosen.
#[derive(Debug)]
pub enum ConfigDirError {
    /// `var` is the variable that sets the folder (`<PREFIX>_CONFIG_DIR`).
    NoHome {
        var: String,
    },
    /// The folder is, or would use, a real config folder or one of its protected sub-folders
    /// (`protected`: the app's names for them).
    ProtectedDir {
        path: PathBuf,
        protected: Vec<String>,
    },
    Io(io::Error),
}

impl fmt::Display for ConfigDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigDirError::NoHome { var } => {
                write!(f, "no home directory found; use --config-dir or {var}")
            }
            ConfigDirError::ProtectedDir { path, protected } => {
                write!(
                    f,
                    "{} is, or would use, the real config folder{}, which a non-default \
                     instance must not touch",
                    path.display(),
                    its_folders(protected)
                )
            }
            ConfigDirError::Io(e) => write!(f, "could not check the config folder: {e}"),
        }
    }
}

/// " or its a folder", " or its a and b folders", " or its a, b and c folders"; nothing for none.
fn its_folders(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!(" or its {one} folder"),
        [init @ .., last] => format!(" or its {} and {last} folders", init.join(", ")),
    }
}

impl std::error::Error for ConfigDirError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConfigDirError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for ConfigDirError {
    fn from(e: io::Error) -> Self {
        ConfigDirError::Io(e)
    }
}

impl Home {
    /// Picks the config folder, without creating it.
    ///
    /// The default instance uses `flag`, else `<PREFIX>_CONFIG_DIR` (when not empty), else the
    /// app's default config folder. When acting for another user the variable is ignored: it
    /// belongs to the invoker's (root's) environment. So it is in an elevated process (an
    /// administrator, or root on Unix), as the one that names the daemon is: the user's other programs
    /// can set it, and the app would write there with rights they don't have. Any other instance uses
    /// `config` inside its own instance folder and ignores the variable, so a test daemon can't reach the real config through an
    /// inherited variable. It accepts an explicit `flag`, unless that's a real folder (see
    /// `choose_config_dir`). An explicit `flag` is made absolute.
    ///
    /// # Errors
    ///
    /// Fails with [`ConfigDirError::NoHome`] if the default instance has no folder to use,
    /// [`ConfigDirError::ProtectedDir`] if a non-default instance is pointed at a real config
    /// folder, and [`ConfigDirError::Io`] if `flag` is empty or a folder can't be resolved.
    pub fn config_dir(
        &self,
        instance: &Instance,
        paths: &Paths,
        flag: Option<&Path>,
    ) -> Result<ConfigDir, ConfigDirError> {
        let elevated = crate::is_elevated();
        self.config_dir_with(instance, paths, flag, elevated, |var| std::env::var_os(var))
    }

    /// [`Home::config_dir`] with the elevation and the environment passed in.
    pub(crate) fn config_dir_with(
        &self,
        instance: &Instance,
        paths: &Paths,
        flag: Option<&Path>,
        elevated: bool,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Result<ConfigDir, ConfigDirError> {
        let app = self.app();
        let var = format!("{}_CONFIG_DIR", app.env_prefix);
        // For another instance the variable only names a folder to stay out of, so it still counts.
        let ignored = self.owner().is_some() || (elevated && instance.is_default());
        let env = if ignored { None } else { env(&var) };
        choose_config_dir(
            instance,
            &paths.instance_dir,
            Some(self.config_base()),
            env.as_deref(),
            &var,
            flag,
            app.protected,
        )
    }
}

/// [`Home::config_dir`] with its inputs passed in: the instance folder, the default config
/// folder (`None` if there's no home), the variable's value and name (for the error) and the app's
/// protected sub-folders.
///
/// A non-default instance refuses an explicit folder if it, or one of its `protected` sub-folders,
/// is the default folder or the variable's, or either one's protected sub-folder: the instance
/// would read and write the real files. A parent or child of the real folders is fine. Folders
/// are compared after resolving symlinks and `..`, ignoring case, and also when the last parts
/// don't exist yet.
fn choose_config_dir(
    instance: &Instance,
    instance_dir: &Path,
    default_dir: Option<&Path>,
    env: Option<&OsStr>,
    env_var: &str,
    flag: Option<&Path>,
    protected: &[&str],
) -> Result<ConfigDir, ConfigDirError> {
    if let Some(flag) = flag
        && flag.as_os_str().is_empty()
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "--config-dir is empty").into());
    }
    // A variable that's set but empty counts as not set.
    let env = env.filter(|value| !value.is_empty()).map(Path::new);
    if instance.is_default() {
        return match (flag, env, default_dir) {
            (Some(path), ..) => Ok(custom(&std::path::absolute(path)?)),
            (None, Some(path), _) => Ok(custom(path)),
            (None, None, Some(path)) => Ok(ConfigDir {
                path: path.to_path_buf(),
                custom: false,
            }),
            (None, None, None) => Err(ConfigDirError::NoHome {
                var: env_var.to_owned(),
            }),
        };
    }
    let Some(flag) = flag else {
        return Ok(ConfigDir {
            path: instance_dir.join("config"),
            custom: false,
        });
    };
    // The folder itself, then each protected sub-folder of it.
    let with_subs = |dir: &Path| -> io::Result<Vec<PathBuf>> {
        std::iter::once(dir.to_path_buf())
            .chain(protected.iter().map(|name| dir.join(name)))
            .map(|path| resolve(&path))
            .collect()
    };
    let wanted = with_subs(flag)?;
    for real_dir in default_dir.into_iter().chain(env) {
        let real = with_subs(real_dir)?;
        let clash = wanted
            .iter()
            .any(|wanted| real.iter().any(|real| same_folder(wanted, real)));
        if clash {
            return Err(ConfigDirError::ProtectedDir {
                path: flag.to_path_buf(),
                protected: protected.iter().map(|&name| name.to_owned()).collect(),
            });
        }
    }
    Ok(custom(&std::path::absolute(flag)?))
}

fn custom(path: &Path) -> ConfigDir {
    ConfigDir {
        path: path.to_path_buf(),
        custom: true,
    }
}

/// How many links [`resolve`] follows by hand before giving up (the OS follows existing ones).
const MAX_LINKS: u32 = 40;

/// Where `path` really is, whether or not its last parts exist. The existing part is fully
/// resolved (symlinks, short names, letter case); the rest keeps its names. `..` is handled the
/// way the OS does when it opens the path.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    resolve_from(&std::path::absolute(path)?, 0)
}

fn resolve_from(path: &Path, links: u32) -> io::Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Prefix(_) | Component::RootDir => out.push(part),
            Component::Normal(name) => {
                out.push(name);
                match std::fs::symlink_metadata(&out) {
                    Ok(_) => match std::fs::canonicalize(&out) {
                        Ok(real) => out = real,
                        // A link to something that doesn't exist: follow it by hand.
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {
                            if links >= MAX_LINKS {
                                return Err(io::Error::other("too many levels of symbolic links"));
                            }
                            let target = std::fs::read_link(&out)?;
                            let base = out.parent().unwrap_or(Path::new("")).join(target);
                            out = resolve_from(&base, links + 1)?;
                        }
                        Err(e) => return Err(e),
                    },
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                        ) => {}
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(out)
}

/// Whether two resolved folders are the same one, ignoring case and the `\\?\` prefix that
/// resolving adds.
fn same_folder(a: &Path, b: &Path) -> bool {
    fn key(path: &Path) -> String {
        let text = path.to_string_lossy();
        let text = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
        };
        text.to_lowercase()
    }
    key(a) == key(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, MacLayout};

    fn choose(
        instance: &Instance,
        root: &Path,
        default_dir: Option<&Path>,
        env: Option<&Path>,
        flag: Option<&Path>,
        protected: &[&str],
    ) -> Result<ConfigDir, ConfigDirError> {
        choose_config_dir(
            instance,
            &root.join("instance"),
            default_dir,
            env.map(Path::as_os_str),
            "APPD_CONFIG_DIR",
            flag,
            protected,
        )
    }

    fn is_protected(result: &Result<ConfigDir, ConfigDirError>) -> bool {
        matches!(result, Err(ConfigDirError::ProtectedDir { .. }))
    }

    #[test]
    fn the_default_instance_takes_flag_then_variable_then_default() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let (default, env, flag) = (root.join("default"), root.join("env"), root.join("flag"));
        let me = Instance::default_instance();
        let p: &[&str] = &["profiles"];

        let got = choose(&me, root, Some(&default), Some(&env), Some(&flag), p).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: flag.clone(),
                custom: true
            }
        );
        let got = choose(&me, root, Some(&default), Some(&env), None, p).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: env,
                custom: true
            }
        );
        // Set but empty counts as not set.
        let got = choose(&me, root, Some(&default), Some(Path::new("")), None, p).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: default.clone(),
                custom: false
            }
        );
        let got = choose(&me, root, Some(&default), None, None, p).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: default,
                custom: false
            }
        );

        // The default instance may name the real folder itself: only others are refused.
        assert!(choose(&me, root, Some(&flag), None, Some(&flag), p).is_ok());
        assert!(matches!(
            choose(&me, root, None, Some(Path::new("")), None, p),
            Err(ConfigDirError::NoHome { .. })
        ));
        assert!(choose(&me, root, None, None, Some(&flag), p).is_ok());
        let empty = choose(&me, root, Some(&flag), None, Some(Path::new("")), p);
        assert!(matches!(empty, Err(ConfigDirError::Io(_))), "{empty:?}");
    }

    #[test]
    fn other_instances_use_their_own_folder_and_ignore_the_variable() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let (default, env, flag) = (root.join("default"), root.join("env"), root.join("flag"));
        let other = Instance::new("test-1").unwrap();
        let p: &[&str] = &["profiles"];

        let got = choose(&other, root, Some(&default), Some(&env), None, p).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: root.join("instance").join("config"),
                custom: false
            }
        );
        // No home isn't a problem: the default folder isn't needed.
        assert!(choose(&other, root, None, None, None, p).is_ok());
        let got = choose(&other, root, Some(&default), Some(&env), Some(&flag), p).unwrap();
        assert_eq!(
            got,
            ConfigDir {
                path: flag,
                custom: true
            }
        );
    }

    #[test]
    fn other_instances_refuse_the_real_folders() {
        for sub in ["profiles", "devices"] {
            refuses_the_real_folders(sub);
        }
        // With no protected sub-folders only the folders themselves count.
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let default = root.join("config");
        let other = Instance::new("test-1").unwrap();
        let flag = default.join("profiles");
        assert!(choose(&other, root, Some(&default), None, Some(&flag), &[]).is_ok());
        assert!(is_protected(&choose(
            &other,
            root,
            Some(&default),
            None,
            Some(&default),
            &[]
        )));
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one table of cases; splitting it would be arbitrary"
    )]
    fn refuses_the_real_folders(sub: &str) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let default = root.join("appdata").join("config");
        let env = root.join("env-config");
        std::fs::create_dir(&env).unwrap();
        let other = Instance::new("test-1").unwrap();
        let protected = [sub];
        let try_flag = |flag: &Path| {
            choose(
                &other,
                root,
                Some(&default),
                Some(&env),
                Some(flag),
                &protected,
            )
        };

        // The default folder doesn't exist yet, and neither does the part before it.
        assert!(is_protected(&try_flag(&default)));
        // Letter case, `.` and `..` (through a folder that exists and one that doesn't).
        assert!(is_protected(&try_flag(
            &root.join("APPDATA").join("Config")
        )));
        assert!(is_protected(&try_flag(&default.join("."))));
        assert!(is_protected(&try_flag(
            &root
                .join("nowhere")
                .join("..")
                .join("appdata")
                .join("config")
        )));
        assert!(is_protected(&try_flag(
            &env.join("..").join("appdata").join("config")
        )));
        // Under a folder that doesn't exist, going back out of it.
        assert!(is_protected(&try_flag(&default.join("missing").join(".."))));
        // The variable's folder, which exists.
        assert!(is_protected(&try_flag(&env)));
        assert!(is_protected(&try_flag(
            &root.join("sub").join("..").join("ENV-CONFIG")
        )));

        // Once the default folder exists, it's still refused.
        std::fs::create_dir_all(&default).unwrap();
        assert!(is_protected(&try_flag(&default)));
        assert!(is_protected(&try_flag(
            &root.join("APPDATA").join("CONFIG")
        )));
        assert!(is_protected(&try_flag(
            &env.join("..").join("appdata").join("..").join("env-config")
        )));

        // The real protected folders, which the instance would write files into.
        assert!(is_protected(&try_flag(&default.join(sub))));
        assert!(is_protected(&try_flag(&env.join(sub.to_uppercase()))));
        assert!(is_protected(&try_flag(
            &default.join("sub").join("..").join(sub)
        )));
        // A folder whose own protected sub-folder is the real config folder.
        let odd = root.join("odd").join(sub);
        let odd_flag = root.join("odd");
        let result = choose(
            &other,
            root,
            Some(&odd),
            Some(&env),
            Some(&odd_flag),
            &protected,
        );
        assert!(is_protected(&result), "{result:?}");
        let result = choose(
            &other,
            root,
            Some(&default),
            Some(&odd),
            Some(&odd_flag),
            &protected,
        );
        assert!(is_protected(&result), "{result:?}");
        // Without that, `odd` is only a parent.
        let result = choose(
            &other,
            root,
            Some(&default),
            Some(&env),
            Some(&odd_flag),
            &protected,
        );
        assert!(result.is_ok(), "{result:?}");

        // Near misses are fine: a sibling, the parent and folders inside, protected-named ones too.
        for fine in [
            root.join("appdata").join("config-2"),
            root.join("appdata"),
            default.join("sub"),
            default.join("sub").join(sub),
            default.join(sub).join("sub"),
            root.join("env-config-2"),
        ] {
            let got = try_flag(&fine).unwrap();
            assert_eq!(
                got,
                ConfigDir {
                    path: fine,
                    custom: true
                }
            );
        }
        // An explicit folder is made absolute.
        let got = try_flag(Path::new("relative-config")).unwrap();
        assert!(got.custom && got.path.is_absolute(), "{got:?}");
        assert_eq!(got.path, std::path::absolute("relative-config").unwrap());
        // The variable only protects when it's set.
        let got = choose(
            &other,
            root,
            Some(&default),
            Some(Path::new("")),
            Some(&env),
            &protected,
        )
        .unwrap();
        assert!(got.custom);
    }

    #[cfg(unix)]
    #[test]
    fn other_instances_refuse_symlinks_to_the_real_folders() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let default = root.join("real").join("config");
        let other = Instance::new("test-1").unwrap();
        let try_flag = |flag: &Path| {
            choose(
                &other,
                root,
                Some(&default),
                None,
                Some(flag),
                &["profiles"],
            )
        };

        // A link to the dangling real folder (it doesn't exist yet): followed by hand.
        let dangling = root.join("dangling");
        symlink(&default, &dangling).unwrap();
        assert!(is_protected(&try_flag(&dangling)));
        // A link to a link to it, and a link to its protected sub-folder.
        let chained = root.join("chained");
        symlink(&dangling, &chained).unwrap();
        assert!(is_protected(&try_flag(&chained)));
        let to_sub = root.join("to-sub");
        symlink(default.join("profiles"), &to_sub).unwrap();
        assert!(is_protected(&try_flag(&to_sub)));

        // Once it exists, a link to it is refused too.
        std::fs::create_dir_all(&default).unwrap();
        assert!(is_protected(&try_flag(&dangling)));
        assert!(is_protected(&try_flag(&chained)));
        let to_real = root.join("to-real");
        symlink(&default, &to_real).unwrap();
        assert!(is_protected(&try_flag(&to_real)));
        assert!(is_protected(&try_flag(&to_real.join("profiles"))));
        // A link to somewhere else is fine.
        let elsewhere = root.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let fine = root.join("fine");
        symlink(&elsewhere, &fine).unwrap();
        assert!(try_flag(&fine).is_ok());

        // A loop can't be resolved: an error, not a pass.
        let (a, b) = (root.join("loop-a"), root.join("loop-b"));
        symlink(&b, &a).unwrap();
        symlink(&a, &b).unwrap();
        let result = try_flag(&a);
        assert!(matches!(result, Err(ConfigDirError::Io(_))), "{result:?}");
    }

    /// A real chain can't reach the guard: the OS gives up on its own at 40 links or fewer. Call the
    /// walk with the count already given.
    #[cfg(unix)]
    #[test]
    fn a_dangling_link_past_the_limit_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        // Canonical, so that no link of the temp folder's own path is followed too.
        let root = tmp.path().canonicalize().unwrap();
        let link = root.join("dangling");
        std::os::unix::fs::symlink(root.join("nowhere"), &link).unwrap();
        assert!(resolve_from(&link, MAX_LINKS - 1).is_ok());
        let e = resolve_from(&link, MAX_LINKS).unwrap_err();
        assert!(e.to_string().contains("too many levels"), "{e}");
    }

    #[test]
    fn no_home_names_the_variable() {
        let me = Instance::default_instance();
        let err = choose_config_dir(
            &me,
            Path::new("i"),
            None,
            None,
            "MYAPP_CONFIG_DIR",
            None,
            &[],
        )
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "no home directory found; use --config-dir or MYAPP_CONFIG_DIR"
        );
    }

    #[test]
    fn protected_message_lists_the_names() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let default = root.join("config");
        let other = Instance::new("test-1").unwrap();
        let shown = default.display();
        for (names, folders) in [
            (&[][..], ""),
            (&["devices"][..], " or its devices folder"),
            (&["a", "b"][..], " or its a and b folders"),
            (&["a", "b", "c"][..], " or its a, b and c folders"),
        ] {
            let err =
                choose(&other, root, Some(&default), None, Some(&default), names).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!(
                    "{shown} is, or would use, the real config folder{folders}, which a \
                     non-default instance must not touch"
                )
            );
        }
    }

    #[test]
    fn native_mac_layout_refuses_a_protected_folder_named_data() {
        let mut app = App::new("t", "t", "T");
        app.protected = &["Profiles", "DATA"];
        app.mac_layout = MacLayout::Native;
        let err = Home::new(app).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        // Other layouts keep the name free: it is only a sub-folder there.
        app.mac_layout = MacLayout::Xdg;
        assert!(Home::new(app).is_ok());
        app.mac_layout = MacLayout::Native;
        app.protected = &["profiles"];
        assert!(Home::new(app).is_ok());
    }
}
