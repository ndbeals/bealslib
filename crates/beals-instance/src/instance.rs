//! Instance names.

use std::ffi::OsStr;
use std::fmt;

use crate::App;

/// A named instance (1-32 chars of `[a-z0-9-]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance(String);

/// The instance name is empty, too long or has disallowed characters.
#[derive(Debug)]
pub struct InvalidInstance(pub String);

impl fmt::Display for InvalidInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid instance name {:?}: expected 1-32 characters of [a-z0-9-]",
            self.0
        )
    }
}

impl std::error::Error for InvalidInstance {}

impl Instance {
    /// Validates and wraps an instance name.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidInstance`] unless `name` is 1-32 characters of `[a-z0-9-]`.
    pub fn new(name: &str) -> Result<Instance, InvalidInstance> {
        let ok = (1..=32).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if ok {
            Ok(Instance(name.to_owned()))
        } else {
            Err(InvalidInstance(name.to_owned()))
        }
    }

    /// The default instance (name `default`).
    #[must_use]
    pub fn default_instance() -> Instance {
        Instance("default".to_owned())
    }

    /// `{env_prefix}_INSTANCE` if set, else the default instance.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidInstance`] if the variable is set to an invalid name.
    pub fn from_env(app: &App) -> Result<Instance, InvalidInstance> {
        let var = std::env::var_os(format!("{}_INSTANCE", app.env_prefix));
        Self::from_env_value(var.as_deref())
    }

    fn from_env_value(value: Option<&OsStr>) -> Result<Instance, InvalidInstance> {
        // Text that isn't Unicode gets a replacement character, which no name may have.
        value.map_or_else(
            || Ok(Self::default_instance()),
            |v| Instance::new(&v.to_string_lossy()),
        )
    }

    #[must_use]
    pub fn is_default(&self) -> bool {
        self.0 == "default"
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_names() {
        assert!(Instance::new("test-1").is_ok());
        assert!(Instance::new("").is_err());
        assert!(Instance::new("Bad Name").is_err());
        assert!(Instance::new(&"a".repeat(33)).is_err());
        assert!(Instance::default_instance().is_default());
    }

    #[test]
    fn env_value() {
        assert!(Instance::from_env_value(None).unwrap().is_default());
        let from = |v: &str| Instance::from_env_value(Some(v.as_ref()));
        assert_eq!(from("dev").unwrap().name(), "dev");
        assert!(from("Bad").is_err());
        // Not the default instance, which would be the user's real data.
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            assert!(Instance::from_env_value(Some(OsStr::from_bytes(b"\xff"))).is_err());
        }
    }

    #[test]
    fn from_env_reads_the_apps_variable() {
        // A prefix nothing sets: falls back to the default instance.
        let app = App::new("t", "t", "BEALS_TEST_UNSET");
        assert!(Instance::from_env(&app).unwrap().is_default());
    }
}
