//! Locating the daemon executable.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

/// A program to find: its base name and the environment variable that overrides its path.
pub struct ExeSpec {
    /// Base name, without `.exe`.
    pub name: &'static str,
    pub env_var: &'static str,
}

/// Why the daemon executable wasn't found.
#[derive(Debug)]
pub enum ExeError {
    NotFound { tried: Vec<PathBuf> },
    IgnoredWhileElevated { var: &'static str },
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

/// Finds a sibling program: `env_var`'s path when set and not empty, else `name` next to the
/// current executable. `None` when that file doesn't exist. An elevated process ignores
/// `env_var`: it is user-writable, and whatever it names would run as admin.
pub fn find_exe(env_var: &str, name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    find_exe_from(
        std::env::var_os(env_var),
        beals_instance::is_elevated(),
        exe.as_deref().and_then(Path::parent),
        &file_name(name),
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
    path.is_file().then_some(path)
}

/// Resolves the daemon executable: `explicit`, then the environment variable, then next to the
/// current executable, then the bare name on `PATH`. When elevated, the variable and `PATH`
/// are skipped: a user can write both, and the daemon would run as admin.
///
/// # Errors
///
/// Fails with `ExeError::NotFound` (listing the paths tried) when no executable is found, or
/// with `ExeError::IgnoredWhileElevated` when only the ignored variable named one.
pub fn daemon_exe(spec: &ExeSpec, explicit: Option<&Path>) -> Result<PathBuf, ExeError> {
    let exe = std::env::current_exe().ok();
    daemon_exe_from(
        spec,
        explicit,
        std::env::var_os(spec.env_var),
        beals_instance::is_elevated(),
        exe.as_deref().and_then(Path::parent),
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
    let file = file_name(spec.name);
    let mut tried = Vec::new();
    if let (Some(v), false) = (&env_value, elevated) {
        let p = PathBuf::from(v);
        if p.is_file() {
            return Ok(p);
        }
        tried.push(p);
    }
    if let Some(dir) = exe_dir {
        let p = dir.join(&file);
        if p.is_file() {
            return Ok(p);
        }
        tried.push(p);
    }
    if !elevated {
        if let Some(p) = path_lookup(&file) {
            return Ok(p);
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
