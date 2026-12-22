//! `.config/beals.lock`: what beals last wrote into a project.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub const LOCK_PATH: &str = ".config/beals.lock";
const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
pub struct Lock {
    pub version: u32,
    /// Absent in a lock from before projects had names, or if no name was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Project>,
    #[serde(rename = "template", default)]
    pub templates: BTreeMap<String, Applied>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Can differ from the folder's name.
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Applied {
    pub beals: String,
    pub skipped: Vec<String>,
    pub vars: toml::Table,
    pub files: BTreeMap<String, String>,
}

impl Default for Lock {
    fn default() -> Lock {
        Lock {
            version: VERSION,
            project: None,
            templates: BTreeMap::new(),
        }
    }
}

impl Lock {
    /// Reads the lock file of the project in `dir`, if it has one.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be read or parsed, or its format version is not the one this beals
    /// writes.
    pub fn load(dir: &Path) -> Result<Option<Lock>> {
        let path = dir.join(LOCK_PATH);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        // A git checkout may add CRLF; a CR that belongs to a value is written escaped.
        let table: toml::Table = text
            .replace("\r\n", "\n")
            .parse()
            .with_context(|| format!("parsing {}", path.display()))?;
        // Checked first: another format need not fit `Lock`.
        let version = table.get("version").and_then(toml::Value::as_integer);
        if version != Some(VERSION.into()) {
            bail!("{}: format version is not {VERSION}", path.display());
        }
        let lock = table
            .try_into()
            .with_context(|| format!("parsing {}", path.display()))?;
        Ok(Some(lock))
    }

    /// The lock as the TOML text written to disk.
    ///
    /// # Errors
    ///
    /// Fails if the lock cannot be serialised to TOML.
    pub fn to_toml(&self) -> Result<String> {
        let body = toml::to_string(self)?;
        Ok(format!("# Written by beals. Do not edit by hand.\n{body}"))
    }
}
