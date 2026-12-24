//! Who runs this process, and running a program with more rights.

use std::io;
use std::path::Path;

use crate::platform;

/// The current user: the SID on Windows (looked up once), the effective uid in decimal on Unix.
///
/// # Errors
/// The OS error when the process token or its SID can't be read.
pub fn user_id() -> io::Result<String> {
    platform::user_id()
}

/// Whether this process is elevated: an administrator token on Windows, effective uid 0 on Unix.
/// The error is returned rather than a default, because apps disagree on which default is safe.
///
/// # Errors
/// The OS error when the process token can't be queried.
pub fn is_elevated() -> io::Result<bool> {
    platform::is_elevated()
}

/// Runs `program` (an absolute path to an existing file) with `args` as administrator, without a window,
/// waits for it to end and returns its exit code. Windows shows the user its UAC prompt first, unless
/// this process is elevated already.
///
/// For a step that needs the rights while the app itself doesn't have them, such as registering an
/// elevated autostart entry: run the app's own program with a command that does only that. It blocks for as
/// long as the prompt is open, so don't call it on a UI thread.
///
/// **The program must be where only administrators can write**, such as `Program Files`: any program of
/// the user can replace another file between the prompt and the start. Nothing here checks that.
///
/// # Errors
///
/// - `InvalidInput`: `program` isn't absolute, or an argument has a NUL in it.
/// - `NotFound`: `program` isn't a file.
/// - `PermissionDenied`: the user refused.
/// - `Unsupported`: any OS but Windows.
/// - Anything else: the OS's error.
pub fn run_elevated(program: &Path, args: &[&str]) -> io::Result<i32> {
    let error = |kind, why: String| Err(io::Error::new(kind, why));
    // Windows would look a bare name up in folders the user can write to.
    if !program.is_absolute() {
        let why = format!("{} is not an absolute path", program.display());
        return error(io::ErrorKind::InvalidInput, why);
    }
    if args.iter().any(|arg| arg.contains('\0')) {
        return error(io::ErrorKind::InvalidInput, "an argument has a NUL".into());
    }
    if !program.is_file() {
        let why = format!("{} is not a file", program.display());
        return error(io::ErrorKind::NotFound, why);
    }
    platform::run_elevated(program, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_id_is_stable() {
        assert_eq!(user_id().unwrap(), user_id().unwrap());
    }

    #[test]
    fn is_elevated_answers() {
        is_elevated().unwrap();
    }

    /// Refused before Windows is asked, so no prompt shows there either.
    #[test]
    fn a_program_or_argument_that_cannot_work_is_not_run() {
        let exe = std::env::current_exe().unwrap();
        let kind = |program: &Path, args: &[&str]| run_elevated(program, args).unwrap_err().kind();
        assert_eq!(kind(Path::new("app"), &[]), io::ErrorKind::InvalidInput);
        assert_eq!(kind(&exe, &["a\0b"]), io::ErrorKind::InvalidInput);
        let missing = exe.with_file_name("no-such-program");
        assert_eq!(kind(&missing, &[]), io::ErrorKind::NotFound);
        #[cfg(not(windows))]
        assert_eq!(kind(&exe, &[]), io::ErrorKind::Unsupported);
    }

    #[cfg(unix)]
    #[test]
    fn user_id_is_the_effective_uid() {
        assert_eq!(
            user_id().unwrap(),
            rustix::process::geteuid().as_raw().to_string()
        );
    }
}
