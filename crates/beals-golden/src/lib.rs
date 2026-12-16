//! Golden-file checks for tests: a generated file is current, or an environment variable
//! rewrites it.
//!
//! - [`check`]: a whole generated file.
//! - [`check_region`]: the text between two markers in a hand-written file.
//!
//! Without the variable a stale file panics and nothing is written. The panic names the path and
//! the first differing line. With the variable set (to any value) the file is rewritten and the
//! test passes. Each test names its own variable.

use std::fs;
use std::path::Path;

/// Panics unless the file at `path` holds `fresh`. CRLF in the file counts as LF.
///
/// If the file differs and the environment variable `var` is set (to any value), writes `fresh`
/// instead (creating parent folders) and returns. A missing file reads as empty.
///
/// ```no_run
/// // in a test
/// let schema = String::from("{}") + "\n";
/// beals_golden::check(
///     concat!(env!("CARGO_MANIFEST_DIR"), "/schema/app.schema.json"),
///     &schema,
///     "APP_UPDATE_SCHEMA",
/// );
/// ```
#[track_caller]
pub fn check(path: impl AsRef<Path>, fresh: &str, var: &str) {
    check_with(path.as_ref(), fresh, var, std::env::var_os(var).is_some());
}

// `update` is a parameter so tests never set process env vars (that races between tests).
// `var` only goes into the message.
#[track_caller]
fn check_with(path: &Path, fresh: &str, var: &str, update: bool) {
    let old = read_lf(path);
    if old == fresh {
        return;
    }
    if update {
        write(path, fresh);
        return;
    }
    panic!(
        "{} is out of date, first difference at {}\nrun with {var}=1 to rewrite it",
        path.display(),
        first_difference(&old, fresh),
    );
}

/// The file's text with CRLF turned into LF; a missing file reads as empty.
fn read_lf(path: &Path) -> String {
    match fs::read_to_string(path) {
        Ok(text) => text.replace("\r\n", "\n"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    }
}

/// `line {n}:\n  file: ..\n  new:  ..` for the first line where `old` and `new` differ.
/// Lines split on `\n` only, so a missing final newline shows as an extra empty line.
fn first_difference(old: &str, new: &str) -> String {
    let (mut old_lines, mut new_lines) = (old.split('\n'), new.split('\n'));
    for n in 1.. {
        let (a, b) = (old_lines.next(), new_lines.next());
        if a != b {
            return format!(
                "line {n}:\n  file: {}\n  new:  {}",
                a.unwrap_or("(end of file)"),
                b.unwrap_or("(end of file)"),
            );
        }
        if a.is_none() {
            break;
        }
    }
    String::from("no difference")
}

/// Writes `text` to `path`, creating parent folders.
fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .unwrap_or_else(|e| panic!("cannot create {}: {e}", parent.display()));
    }
    fs::write(path, text).unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    /// The panic message of `f`; fails the test if `f` returns.
    fn panic_text(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let err = std::panic::catch_unwind(f).expect_err("expected a panic");
        err.downcast_ref::<String>()
            .cloned()
            .or_else(|| err.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .expect("panic payload is a string")
    }

    fn stale(path: &Path) -> String {
        panic_text(|| check_with(path, "a\nc\n", "V", false))
    }

    #[test]
    fn current_file_passes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.txt");
        fs::write(&path, "a\nb\n").unwrap();
        check_with(&path, "a\nb\n", "V", false);
    }

    #[test]
    fn stale_file_panics_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.txt");
        fs::write(&path, "a\nb\n").unwrap();
        let msg = stale(&path);
        for want in [
            path.to_str().unwrap(),
            "line 2",
            "b",
            "c",
            "run with V=1 to rewrite it",
        ] {
            assert!(msg.contains(want), "{want:?} not in {msg}");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nb\n");
    }

    #[test]
    fn stale_file_is_rewritten_when_updating() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.txt");
        fs::write(&path, "a\nb\n").unwrap();
        check_with(&path, "a\nc\n", "V", true);
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nc\n");
    }

    #[test]
    fn missing_file_panics_with_hint() {
        let dir = tempfile::tempdir().unwrap();
        let msg = stale(&dir.path().join("none.txt"));
        assert!(msg.contains("line 1") && msg.contains("V=1"), "{msg}");
    }

    #[test]
    fn crlf_on_disk_is_current() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.txt");
        fs::write(&path, "a\r\nb\r\n").unwrap();
        check_with(&path, "a\nb\n", "V", false);
        check_with(&path, "a\nb\n", "V", true);
        assert_eq!(fs::read(&path).unwrap(), b"a\r\nb\r\n");
    }

    #[test]
    fn update_creates_parent_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/sub/x.json");
        check_with(&path, "{}\n", "V", true);
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}\n");
    }

    #[test]
    fn missing_trailing_newline_names_the_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.txt");
        fs::write(&path, "a").unwrap();
        let msg = panic_text(|| check_with(&path, "a\n", "V", false));
        assert!(msg.contains("line 2") && msg.contains("(end of file)"), "{msg}");
    }
}
