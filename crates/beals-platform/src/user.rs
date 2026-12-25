//! Who runs this process, and running a program with more rights or with fewer.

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
    check(program, args)?;
    platform::run_elevated(program, args)
}

/// Starts `program` (an absolute path to an existing `.exe`) with `args` in `folder`, **without admin rights**, also
/// when this process has them, and returns its process id. It doesn't wait for it. A console program gets no window,
/// and input and output go nowhere.
///
/// For the tray icon or settings window of an app that itself runs elevated. If this process is elevated, the program
/// starts as a child of the desktop's (Explorer), with that one's rights, the environment of a new sign-in and nothing
/// of this process. If it isn't, it starts as any other.
///
/// It never falls back on admin rights: where it can't start the program without them, it gives an error.
///
/// # Errors
///
/// - `NotConnected`: no desktop is up yet, as in the first seconds after sign-in or while Explorer restarts. Try again a
///   moment later. A service never has one.
/// - `PermissionDenied`: the desktop itself has admin rights, because UAC is off or someone started Explorer so; or it
///   is another user's, because this process was elevated with another account's password.
/// - `InvalidInput`: `program` isn't absolute or no `.exe`, or an argument has a NUL in it.
/// - `NotFound`: `program` isn't a file, or `folder` isn't a folder.
/// - `Unsupported`: any OS but Windows.
/// - Anything else: the OS's error, such as for a program that asks for admin rights in its manifest.
pub fn start_unelevated(program: &Path, args: &[&str], folder: &Path) -> io::Result<u32> {
    check(program, args)?;
    if !folder.is_dir() {
        let why = format!("{} is not a folder", folder.display());
        return Err(io::Error::new(io::ErrorKind::NotFound, why));
    }
    platform::start_unelevated(program, args, folder)
}

fn check(program: &Path, args: &[&str]) -> io::Result<()> {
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
    Ok(())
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

    #[test]
    fn nothing_starts_without_a_program_and_a_folder() {
        let exe = std::env::current_exe().unwrap();
        let folder = exe.parent().unwrap();
        let kind = |program: &Path, folder: &Path| {
            start_unelevated(program, &[], folder).unwrap_err().kind()
        };
        assert_eq!(kind(Path::new("app"), folder), io::ErrorKind::InvalidInput);
        let missing = exe.with_file_name("no-such-program");
        assert_eq!(kind(&missing, folder), io::ErrorKind::NotFound);
        assert_eq!(kind(&exe, &missing), io::ErrorKind::NotFound);
        #[cfg(not(windows))]
        assert_eq!(kind(&exe, folder), io::ErrorKind::Unsupported);
        // cmd.exe would read its arguments by other rules.
        #[cfg(windows)]
        {
            let script = std::env::temp_dir().join(format!("beals-{}.bat", std::process::id()));
            std::fs::write(&script, "").unwrap();
            let refused = kind(&script, folder);
            std::fs::remove_file(&script).unwrap();
            assert_eq!(refused, io::ErrorKind::InvalidInput);
        }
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
