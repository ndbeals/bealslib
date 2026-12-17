//! A `u64` above what a TOML file holds (`i64::MAX`) is refused with an error where the value is
//! checked, patched or saved, and never panics or wraps.

use beals_config::{ConfigFile, FileType, Mode, Severity};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Limits {
    /// Limit.
    limit: u64,
    /// A size.
    size: usize,
}

impl ConfigFile for Limits {}

const TEXT: &str = "limit = 1\nsize = 2\n";

#[test]
fn check_refuses_a_value_above_i64_max_at_its_path() {
    let found = Limits {
        limit: u64::MAX,
        size: 2,
    }
    .check()
    .expect_err("it can't be written");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].severity, Severity::Error);
    assert_eq!(found[0].path.to_string(), "limit");
}

#[test]
fn patch_refuses_a_value_above_i64_max_and_changes_nothing() {
    let value = Limits {
        limit: u64::MAX,
        size: 2,
    };
    assert!(value.patch(TEXT).is_err());
    // The limit of what a file holds is fine.
    let top = u64::try_from(i64::MAX).expect("positive");
    let patched = Limits {
        limit: top,
        size: 2,
    }
    .patch(TEXT)
    .expect("fits");
    assert!(patched.contains("9223372036854775807"), "{patched}");
}

/// A default that the type can't write: its `Default` is above what a file holds.
#[derive(Clone, Debug, PartialEq, FileType)]
struct NoLimit {
    /// Limit.
    limit: u64,
}

impl Default for NoLimit {
    fn default() -> Self {
        NoLimit { limit: u64::MAX }
    }
}

impl ConfigFile for NoLimit {}

#[test]
fn a_default_above_i64_max_is_an_error_naming_the_key_when_described() {
    let caught = std::panic::catch_unwind(|| NoLimit { limit: 5 }.patch("").is_ok());
    let message = caught
        .expect_err("it panics")
        .downcast::<String>()
        .map(|message| *message)
        .unwrap_or_default();
    assert!(message.contains("the default of `limit`"), "{message}");
}

#[test]
fn a_lenient_read_of_a_typo_falls_back_to_the_default_without_panicking() {
    let lenient = Mode::Lenient { on_problem: None };
    let read = NoLimit::read_with("limit = \"5\"\n", &lenient).expect("it loads");
    assert_eq!(read.value, NoLimit { limit: u64::MAX });
    assert_eq!(read.problems.len(), 1, "{:?}", read.problems);
    assert_eq!(read.problems[0].severity, Severity::Warning);
}
