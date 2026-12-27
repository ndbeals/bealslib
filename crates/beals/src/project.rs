//! The project's name, and the folder `apply` puts a project in.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};
use toml::Value;

use crate::lock::LOCK_PATH;
use crate::vars::{Var, parse_vars};

/// What templates read the project's name as. No template can declare it.
pub const NAME_VAR: &str = "project_name";

/// What templates read the version of the running beals as. No template can declare it.
pub const BEALS_VAR: &str = "beals_version";

/// Letters and digits only at the start, so it is also a Cargo package name. Not a Windows device.
const SCHEMA: &str = r#"
type = "string"
pattern = "^[A-Za-z][A-Za-z0-9_-]*$"
not.pattern = "^([Cc][Oo][Nn]|[Pp][Rr][Nn]|[Aa][Uu][Xx]|[Nn][Uu][Ll]|[Cc][Oo][Mm][0-9]|[Ll][Pp][Tt][0-9])$"
"#;

/// The name as a variable, for a form and for `--set`. `default` is dropped if it is no valid name.
///
/// # Panics
///
/// Panics if the schema above is invalid, which the tests rule out.
#[must_use]
pub fn name_var(description: &str, default: Option<&str>) -> Var {
    let build = |default: Option<&str>| {
        let mut entry: toml::Table = SCHEMA.parse().expect("valid TOML");
        entry.insert("description".to_owned(), description.into());
        entry.extend(default.map(|name| ("default".to_owned(), name.into())));
        let vars = toml::Table::from_iter([(NAME_VAR.to_owned(), Value::Table(entry))]);
        parse_vars("project", vars).map(|mut vars| vars.remove(0))
    };
    let mut var = build(default)
        .or_else(|_| build(None))
        .expect("a valid schema");
    // Instead of the patterns, which are no help to read.
    let rule = "letters, digits, - and _, starting with a letter";
    var.constraints = vec![rule.to_owned()];
    var.advice = Some(format!(
        "must be {rule}, and no name Windows keeps for itself, such as con or nul"
    ));
    var
}

/// The last `project_name=` in the `--set` pairs, not checked.
#[must_use]
pub fn given_name(set: &[String]) -> Option<&str> {
    set.iter()
        .filter_map(|pair| pair.split_once('='))
        .rfind(|(key, _)| *key == NAME_VAR)
        .map(|(_, name)| name)
}

/// `name`, if a project can have it.
///
/// # Errors
///
/// Fails, naming the variable, if it cannot.
pub fn checked_name(name: &str) -> Result<String> {
    name_var("", None)
        .parse(name)
        .map_err(|message| anyhow!("variable {NAME_VAR}: {message}"))?;
    Ok(name.to_owned())
}

/// The name of the folder `dir` itself, also for `.` and for one that does not exist yet.
#[must_use]
pub fn folder_name(dir: &Path) -> Option<String> {
    let mut full = std::path::absolute(dir).ok()?;
    // Only for one that ends in `..`: this would replace a link's name with its target's.
    if full.file_name().is_none() {
        full = std::fs::canonicalize(dir).ok()?;
    }
    Some(full.file_name()?.to_str()?.to_owned())
}

/// `dir` as an absolute path, to show.
#[must_use]
pub fn full_path(dir: &Path) -> String {
    let path = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    path.display().to_string()
}

/// Where a project goes.
#[derive(Debug, PartialEq, Eq)]
pub enum Place {
    /// In this folder.
    Here(PathBuf),
    /// In a new folder, named after the project, in this one.
    NewIn(PathBuf),
}

/// Where `apply` works: the folder `given`, or else `current` if it is a project or empty.
///
/// # Errors
///
/// Fails if `current` cannot be read.
pub fn place(given: Option<PathBuf>, current: &Path) -> Result<Place> {
    if let Some(dir) = given {
        return Ok(Place::Here(dir));
    }
    let has = |name: &str| std::fs::symlink_metadata(current.join(name)).is_ok();
    let used = [".git", "Cargo.toml", LOCK_PATH].into_iter().any(has) || is_empty(current)?;
    let current = current.to_owned();
    Ok(if used {
        Place::Here(current)
    } else {
        Place::NewIn(current)
    })
}

/// The folder for a new project `name` in `parent`. It is not made here.
///
/// # Errors
///
/// Fails if something other than an empty folder is there.
pub fn new_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    let dir = parent.join(checked_name(name)?);
    // Not `exists`: that calls a dangling link free.
    if std::fs::symlink_metadata(&dir).is_ok() {
        ensure!(dir.is_dir(), "{} is not a directory", dir.display());
        if !is_empty(&dir)? {
            bail!(
                "{} exists and is not empty; pass it as the folder to use it",
                dir.display()
            );
        }
    }
    Ok(dir)
}

pub(crate) fn is_empty(dir: &Path) -> Result<bool> {
    let mut entries =
        std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
    Ok(entries.next().is_none())
}
