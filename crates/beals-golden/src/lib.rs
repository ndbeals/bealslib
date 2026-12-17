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
    check_text(path, &read_lf(path), &lf(fresh), var, update);
}

/// Passes if `old` is `wanted`; else rewrites the file with `wanted` when `update`, else panics.
#[track_caller]
fn check_text(path: &Path, old: &str, wanted: &str, var: &str, update: bool) {
    if old == wanted {
        return;
    }
    if update {
        write(path, wanted);
        return;
    }
    panic!(
        "{} is out of date, first difference at {}\nrun with {var}=1 to rewrite it",
        path.display(),
        first_difference(old, wanted),
    );
}

/// Panics unless the text between `start` and `end` in the file at `path` is `fresh`.
///
/// The region is the text after the first `start` and before the first `end` that follows it.
/// CRLF in the file counts as LF. If the region differs and the environment variable `var` is
/// set (to any value), rewrites it, keeping the markers and everything outside them. A missing
/// file or marker always panics, because the file was edited by hand, as do empty markers.
/// A rewrite also turns every CRLF in the file into LF, not only those in the region.
///
/// ```no_run
/// // in a test
/// let table = String::from("| key | default |\n|---|---|\n");
/// beals_golden::check_region(
///     concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/config.md"),
///     "<!-- settings:start -->\n",
///     "<!-- settings:end -->\n",
///     &table,
///     "APP_UPDATE_DOCS",
/// );
/// ```
#[track_caller]
pub fn check_region(path: impl AsRef<Path>, start: &str, end: &str, fresh: &str, var: &str) {
    check_region_with(
        path.as_ref(),
        start,
        end,
        fresh,
        var,
        std::env::var_os(var).is_some(),
    );
}

#[track_caller]
fn check_region_with(path: &Path, start: &str, end: &str, fresh: &str, var: &str, update: bool) {
    // An empty marker matches at once, so the "region" would be empty and each update would
    // insert `fresh` again.
    assert!(
        !start.is_empty() && !end.is_empty(),
        "{}: start and end markers must not be empty",
        path.display()
    );
    assert!(path.exists(), "{}: file not found", path.display());
    let (start, end, fresh) = (lf(start), lf(end), lf(fresh));
    let (start, end) = (start.as_str(), end.as_str());
    let old = read_lf(path);
    let Some(from) = old.find(start).map(|i| i + start.len()) else {
        missing(path, "start", start)
    };
    let Some(to) = old[from..].find(end).map(|i| from + i) else {
        missing(path, "end", end)
    };
    let wanted = format!("{}{fresh}{}", &old[..from], &old[to..]);
    check_text(path, &old, &wanted, var, update);
}

#[track_caller]
fn missing(path: &Path, what: &str, marker: &str) -> ! {
    panic!("{}: {what} marker {marker:?} not found", path.display())
}

/// `text` with CRLF turned into LF. Applied to the file and to everything the caller passes in,
/// so a checkout with CRLF (`core.autocrlf`) never makes a current file look stale.
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The file's text with CRLF turned into LF; a missing file reads as empty.
#[track_caller]
fn read_lf(path: &Path) -> String {
    match fs::read_to_string(path) {
        Ok(text) => lf(&text),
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
            let (a, b) = (a.unwrap_or("(end of file)"), b.unwrap_or("(end of file)"));
            // Quote the lines when only trailing whitespace differs, so the difference shows.
            return if a.trim_end() == b.trim_end() {
                format!("line {n}:\n  file: {a:?}\n  new:  {b:?}")
            } else {
                format!("line {n}:\n  file: {a}\n  new:  {b}")
            };
        }
        if a.is_none() {
            break;
        }
    }
    String::from("no difference")
}

/// Writes `text` to `path`, creating parent folders.
#[track_caller]
fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        // Not `unwrap_or_else(|e| panic!(..))`: a closure isn't `track_caller`, so the panic would
        // point here instead of at the caller.
        if let Err(e) = fs::create_dir_all(parent) {
            panic!("cannot create {}: {e}", parent.display());
        }
    }
    if let Err(e) = fs::write(path, text) {
        panic!("cannot write {}: {e}", path.display());
    }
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
            "run with V=1 to rewrite it",
            "file: b",
            "new:  c",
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
        assert!(
            msg.contains("line 2") && msg.contains("(end of file)"),
            "{msg}"
        );
    }

    const S: &str = "<!-- s -->\n";
    const E: &str = "<!-- e -->\n";
    const DOC: &str = "# Doc\n<!-- s -->\nT\n<!-- e -->\nafter\n";

    fn doc_file(dir: &tempfile::TempDir, text: &str) -> std::path::PathBuf {
        let path = dir.path().join("doc.md");
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn current_region_passes() {
        let dir = tempfile::tempdir().unwrap();
        let path = doc_file(&dir, DOC);
        check_region_with(&path, S, E, "T\n", "V", false);
    }

    #[test]
    fn stale_region_panics() {
        let dir = tempfile::tempdir().unwrap();
        let path = doc_file(&dir, DOC);
        let msg = panic_text(|| check_region_with(&path, S, E, "U\n", "V", false));
        assert!(msg.contains("line 3") && msg.contains("V=1"), "{msg}");
        assert!(msg.contains(path.to_str().unwrap()), "{msg}");
        assert_eq!(fs::read_to_string(&path).unwrap(), DOC);
    }

    #[test]
    fn region_update_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = doc_file(&dir, DOC);
        check_region_with(&path, S, E, "U\n", "V", true);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# Doc\n<!-- s -->\nU\n<!-- e -->\nafter\n"
        );
    }

    #[test]
    fn missing_marker_panics_even_when_updating() {
        let dir = tempfile::tempdir().unwrap();
        let text = "# Doc\n<!-- s -->\nT\n";
        let path = doc_file(&dir, text);
        let msg = panic_text(|| check_region_with(&path, S, E, "U\n", "V", true));
        assert!(
            msg.contains(path.to_str().unwrap()) && msg.contains("<!-- e -->"),
            "{msg}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn end_before_start_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let text = "<!-- e -->\n<!-- s -->\nT\n";
        let path = doc_file(&dir, text);
        let msg = panic_text(|| check_region_with(&path, S, E, "U\n", "V", true));
        assert!(
            msg.contains("end marker") && msg.contains("<!-- e -->"),
            "{msg}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn missing_file_region_panics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("none.md");
        let msg = panic_text(|| check_region_with(&path, S, E, "U\n", "V", true));
        assert!(msg.contains(path.to_str().unwrap()), "{msg}");
        assert!(!path.exists());
    }

    #[test]
    fn crlf_in_fresh_counts_as_lf() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.txt");
        fs::write(&path, "a\nb\n").unwrap();
        check_with(&path, "a\r\nb\r\n", "V", false);
        check_with(&path, "a\r\nc\r\n", "V", true);
        assert_eq!(fs::read_to_string(&path).unwrap(), "a\nc\n");
    }

    #[test]
    fn crlf_in_region_arguments_counts_as_lf() {
        let dir = tempfile::tempdir().unwrap();
        let path = doc_file(&dir, DOC);
        let (s, e) = ("<!-- s -->\r\n", "<!-- e -->\r\n");
        check_region_with(&path, s, e, "T\r\n", "V", false);
        check_region_with(&path, s, e, "U\r\n", "V", true);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# Doc\n<!-- s -->\nU\n<!-- e -->\nafter\n"
        );
    }

    #[test]
    fn empty_markers_panic_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let path = doc_file(&dir, DOC);
        for (s, e) in [("", ""), (S, ""), ("", E)] {
            let msg = panic_text(|| check_region_with(&path, s, e, "U\n", "V", true));
            assert!(msg.contains("must not be empty"), "{msg}");
            assert!(msg.contains(path.to_str().unwrap()), "{msg}");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), DOC);
    }

    #[test]
    fn missing_region_file_says_file_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let msg =
            panic_text(|| check_region_with(&dir.path().join("none.md"), S, E, "U\n", "V", true));
        assert!(msg.contains("file not found"), "{msg}");
    }

    /// The line `f` panics at, and its message; fails the test if `f` returns.
    fn panic_line_and_text(f: impl FnOnce() + std::panic::UnwindSafe) -> (u32, String) {
        use std::sync::{Arc, Mutex};
        // The panic hook is process-wide: one swap at a time.
        static HOOK: Mutex<()> = Mutex::new(());
        let _guard = HOOK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let seen = Arc::new(Mutex::new(None));
        let (hook_seen, me) = (Arc::clone(&seen), std::thread::current().id());
        let previous = std::panic::take_hook();
        // Keyed by thread so a panic in a parallel test is ignored.
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().id() == me {
                *hook_seen.lock().unwrap() = info.location().map(std::panic::Location::line);
            }
        }));
        let text = panic_text(f);
        std::panic::set_hook(previous);
        let line = seen.lock().unwrap().expect("the hook saw a panic");
        (line, text)
    }

    #[test]
    fn marker_panic_points_at_the_caller() {
        let dir = tempfile::tempdir().unwrap();
        let path = doc_file(&dir, "no markers\n");
        let call_line = line!() + 1;
        let (line, _) = panic_line_and_text(|| check_region_with(&path, S, E, "U\n", "V", true));
        assert_eq!(line, call_line);
    }

    #[test]
    fn read_and_write_panics_point_at_the_caller() {
        let dir = tempfile::tempdir().unwrap();
        // A folder where the file should be: it can't be read or written as a file.
        let folder = dir.path().join("folder");
        fs::create_dir(&folder).unwrap();
        let call_line = line!() + 1;
        let (line, msg) = panic_line_and_text(|| check_with(&folder, "a\n", "V", false));
        assert_eq!(line, call_line);
        assert!(msg.starts_with("cannot read "), "{msg}");

        let call_line = line!() + 1;
        let (line, msg) = panic_line_and_text(|| write(&folder, "a\n"));
        assert_eq!(line, call_line);
        assert!(msg.starts_with("cannot write "), "{msg}");

        // A file where the parent folder should be.
        let file = dir.path().join("file");
        fs::write(&file, "x").unwrap();
        let call_line = line!() + 1;
        let (line, msg) = panic_line_and_text(|| write(&file.join("x.txt"), "a\n"));
        assert_eq!(line, call_line);
        assert!(msg.starts_with("cannot create "), "{msg}");
    }

    #[test]
    fn public_functions_read_the_variable() {
        let dir = tempfile::tempdir().unwrap();
        let var = "BEALS_GOLDEN_TEST_NEVER_SET";
        assert!(std::env::var_os(var).is_none());
        let whole = dir.path().join("x.txt");
        fs::write(&whole, "a\n").unwrap();
        check(&whole, "a\n", var);
        let msg = panic_text(|| check(&whole, "b\n", var));
        assert!(msg.contains(&format!("{var}=1")), "{msg}");
        assert_eq!(fs::read_to_string(&whole).unwrap(), "a\n");
        let doc = doc_file(&dir, DOC);
        check_region(&doc, S, E, "T\n", var);
        let msg = panic_text(|| check_region(&doc, S, E, "U\n", var));
        assert!(msg.contains(&format!("{var}=1")), "{msg}");
        assert_eq!(fs::read_to_string(&doc).unwrap(), DOC);
    }

    #[test]
    fn region_with_crlf_file_passes_and_rewrite_normalises_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let crlf = DOC.replace('\n', "\r\n");
        let path = doc_file(&dir, &crlf);
        check_region_with(&path, S, E, "T\n", "V", false);
        assert_eq!(fs::read_to_string(&path).unwrap(), crlf);
        check_region_with(&path, S, E, "U\n", "V", true);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# Doc\n<!-- s -->\nU\n<!-- e -->\nafter\n"
        );
    }

    #[test]
    fn trailing_whitespace_difference_is_visible() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.txt");
        fs::write(&path, "a \n").unwrap();
        let msg = panic_text(|| check_with(&path, "a\n", "V", false));
        assert!(msg.contains("\"a \"") && msg.contains("\"a\""), "{msg}");
    }
}
