//! Locating the daemon executable.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

/// A program to find: its base name and the environment variable that overrides its path.
#[derive(Debug, Clone, Copy)]
pub struct ExeSpec {
    /// Base name, without `.exe`.
    pub name: &'static str,
    pub env_var: &'static str,
}

/// Why the daemon executable wasn't found.
#[derive(Debug)]
pub enum ExeError {
    NotFound {
        tried: Vec<PathBuf>,
    },
    /// The variable is set, and what it names isn't a file. Nothing else was tried.
    NotAtVariable {
        var: &'static str,
        path: PathBuf,
    },
    IgnoredWhileElevated {
        var: &'static str,
    },
}

impl fmt::Display for ExeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { tried } => {
                write!(f, "daemon executable not found; tried")?;
                for p in tried {
                    write!(f, " {}", p.display())?;
                }
                Ok(())
            }
            Self::NotAtVariable { var, path } => {
                write!(f, "{var} names {}, which isn't a file", path.display())
            }
            Self::IgnoredWhileElevated { var } => write!(
                f,
                "{var} ignored because this process is elevated; put the daemon next to the client or pass an explicit path"
            ),
        }
    }
}

impl std::error::Error for ExeError {}

pub(crate) fn file_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

/// The folder to look for `file` in: the one `exe` was started from, or, when `file` isn't there, the
/// one of the file `exe` links to: on macOS and Windows `current_exe` can be the link.
fn sibling_dir(exe: &Path, file: &str) -> Option<PathBuf> {
    let started = exe.parent()?;
    if !started.join(file).is_file()
        && let Ok(real) = exe.canonicalize()
        && let Some(dir) = real.parent()
        && dir.join(file).is_file()
    {
        return Some(dir.to_owned());
    }
    Some(started.to_owned())
}

/// Finds a sibling program: `env_var`'s path when set and not empty, else `name` next to the
/// current executable (or next to the file it links to). `None` when that file doesn't exist. An
/// elevated process ignores `env_var`: it is user-writable, and whatever it names would run as admin.
pub fn find_exe(env_var: &str, name: &str) -> Option<PathBuf> {
    let file = file_name(name);
    let exe = std::env::current_exe().ok();
    find_exe_from(
        std::env::var_os(env_var),
        beals_instance::is_elevated(),
        exe.and_then(|exe| sibling_dir(&exe, &file)).as_deref(),
        &file,
    )
}

fn find_exe_from(
    env_value: Option<OsString>,
    elevated: bool,
    exe_dir: Option<&Path>,
    file: &str,
) -> Option<PathBuf> {
    let path = match env_value.filter(|v| !elevated && !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => exe_dir?.join(file),
    };
    path.is_file().then(|| absolute(path))
}

/// `path` as it is from this process's working directory. A bare `appd` that is a file here would
/// otherwise be looked up on `PATH` when it's run, and could be another program.
fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

/// Resolves the daemon executable: `explicit`, then the environment variable's path, then next to
/// the current executable (or the file it links to), then the bare name on `PATH`. A variable that's
/// set and not empty is the only place looked in, so a mistyped path is an error and never another
/// daemon. When elevated, the variable and `PATH` are skipped: a user can write both, and the daemon
/// would run as admin. The path is absolute, except an `explicit` one, which is returned as it is.
///
/// # Errors
///
/// Fails with `ExeError::NotAtVariable` when the variable names something that isn't a file, with
/// `ExeError::NotFound` (listing the paths tried) when no executable is found, or with
/// `ExeError::IgnoredWhileElevated` when only the ignored variable named one.
pub fn daemon_exe(spec: &ExeSpec, explicit: Option<&Path>) -> Result<PathBuf, ExeError> {
    let exe = std::env::current_exe().ok();
    daemon_exe_from(
        spec,
        explicit,
        std::env::var_os(spec.env_var),
        beals_instance::is_elevated(),
        exe.and_then(|exe| sibling_dir(&exe, &file_name(spec.name)))
            .as_deref(),
        |file| {
            let paths = std::env::var_os("PATH")?;
            std::env::split_paths(&paths)
                .map(|d| d.join(file))
                .find(|p| p.is_file())
        },
    )
}

fn daemon_exe_from(
    spec: &ExeSpec,
    explicit: Option<&Path>,
    env_value: Option<OsString>,
    elevated: bool,
    exe_dir: Option<&Path>,
    path_lookup: impl FnOnce(&str) -> Option<PathBuf>,
) -> Result<PathBuf, ExeError> {
    if let Some(p) = explicit {
        return Ok(p.to_owned());
    }
    let env_value = env_value.filter(|v| !v.is_empty());
    if let (Some(v), false) = (&env_value, elevated) {
        let path = PathBuf::from(v);
        return if path.is_file() {
            Ok(absolute(path))
        } else {
            let var = spec.env_var;
            Err(ExeError::NotAtVariable { var, path })
        };
    }
    let file = file_name(spec.name);
    let mut tried = Vec::new();
    if let Some(dir) = exe_dir {
        let p = dir.join(&file);
        if p.is_file() {
            return Ok(p);
        }
        tried.push(p);
    }
    if !elevated {
        if let Some(p) = path_lookup(&file) {
            return Ok(absolute(p)); // `PATH` can hold relative folders
        }
        tried.push(PathBuf::from(&file));
    }
    match (elevated, env_value) {
        (true, Some(_)) => Err(ExeError::IgnoredWhileElevated { var: spec.env_var }),
        _ => Err(ExeError::NotFound { tried }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: ExeSpec = ExeSpec {
        name: "appd",
        env_var: "APPD_PATH",
    };

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, b"").unwrap();
        p
    }

    #[test]
    fn find_exe_from_prefers_the_variable_then_the_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let sibling = touch(dir.path(), "appd");
        let other = tempfile::tempdir().unwrap();
        let via_env = touch(other.path(), "x");
        let env = Some(via_env.clone().into_os_string());
        assert_eq!(
            find_exe_from(env.clone(), false, Some(dir.path()), "appd"),
            Some(via_env)
        );
        assert_eq!(
            find_exe_from(env, true, Some(dir.path()), "appd"),
            Some(sibling.clone())
        );
        assert_eq!(
            find_exe_from(Some("".into()), false, Some(dir.path()), "appd"),
            Some(sibling)
        );
        assert_eq!(
            find_exe_from(None, false, Some(dir.path()), "missing"),
            None
        );
        assert_eq!(find_exe_from(None, false, None, "appd"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_client_finds_the_daemon_next_to_the_real_file() {
        let real = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        let link = bin.path().join("app");
        std::os::unix::fs::symlink(touch(real.path(), "app"), &link).unwrap();
        // Nowhere: the folder it was started from is the one named in the error.
        assert_eq!(sibling_dir(&link, "appd").unwrap(), bin.path());
        touch(real.path(), "appd");
        let real_dir = real.path().canonicalize().unwrap();
        assert_eq!(sibling_dir(&link, "appd").unwrap(), real_dir);
        // One next to the link wins.
        touch(bin.path(), "appd");
        assert_eq!(sibling_dir(&link, "appd").unwrap(), bin.path());
    }

    /// A bare name would be looked up again, on `PATH`, when it's run. `Cargo.toml` is a file in the
    /// folder the tests run in.
    #[test]
    fn a_file_found_by_a_relative_path_is_returned_absolute() {
        let want = std::env::current_dir().unwrap().join("Cargo.toml");
        let var = || Some("Cargo.toml".into());
        let found = daemon_exe_from(&SPEC, None, var(), false, None, |_| None);
        assert_eq!(found.unwrap(), want);
        let found = daemon_exe_from(&SPEC, None, None, false, None, |_| {
            Some("Cargo.toml".into())
        });
        assert_eq!(found.unwrap(), want);
        assert_eq!(find_exe_from(var(), false, None, "appd"), Some(want));
    }

    #[test]
    fn a_variable_that_names_a_missing_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let sibling = touch(dir.path(), &file_name("appd"));
        let missing = dir.path().join("typo");
        let look_up = |value: &Path| {
            let on_path = Some(sibling.clone());
            let value = Some(value.as_os_str().to_owned());
            daemon_exe_from(&SPEC, None, value, false, Some(dir.path()), |_| on_path)
        };
        let err = look_up(&missing).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("APPD_PATH names {}, which isn't a file", missing.display())
        );
        // A folder isn't one either.
        assert!(look_up(dir.path()).is_err());
        // Empty is not set.
        assert_eq!(look_up(Path::new("")).unwrap(), sibling);
    }

    #[test]
    fn elevated_daemon_lookup_skips_the_variable_and_path() {
        let dir = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        let via_env = touch(bin.path(), "env");
        let on_path = touch(bin.path(), "path");
        let file = file_name("appd");
        // Nothing next to the client: the variable and PATH hit would win if not elevated.
        let err = daemon_exe_from(&SPEC, None, None, true, Some(dir.path()), |_| {
            Some(on_path.clone())
        });
        assert!(matches!(err, Err(ExeError::NotFound { .. })));
        let ok = daemon_exe_from(
            &SPEC,
            None,
            Some(via_env.clone().into_os_string()),
            false,
            Some(dir.path()),
            |_| None,
        );
        assert_eq!(ok.unwrap(), via_env);
        let sibling = touch(dir.path(), &file);
        let ok = daemon_exe_from(
            &SPEC,
            None,
            Some(via_env.into_os_string()),
            true,
            Some(dir.path()),
            |_| None,
        );
        assert_eq!(ok.unwrap(), sibling);
        let ok = daemon_exe_from(&SPEC, None, None, false, None, |_| Some(on_path.clone()));
        assert_eq!(ok.unwrap(), on_path);
    }

    #[test]
    fn elevated_with_the_variable_set_names_it_in_the_error() {
        let dir = tempfile::tempdir().unwrap();
        let err = daemon_exe_from(
            &SPEC,
            None,
            Some("/x/appd".into()),
            true,
            Some(dir.path()),
            |_| None,
        )
        .unwrap_err();
        assert!(matches!(
            err,
            ExeError::IgnoredWhileElevated { var: "APPD_PATH" }
        ));
        assert!(
            err.to_string()
                .contains("APPD_PATH ignored because this process is elevated")
        );
    }

    #[test]
    fn explicit_path_wins_even_when_elevated() {
        let p = Path::new("/explicit/appd");
        let got = daemon_exe_from(&SPEC, Some(p), Some("/x".into()), true, None, |_| None);
        assert_eq!(got.unwrap(), p);
    }
}
