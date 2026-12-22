//! Programs the OS starts by itself, from an entry registered with it.

use std::io;
use std::path::Path;

use crate::{Started, platform};

/// An entry, registered with the OS, that starts a program when this user signs in. It can also be
/// run at any other time, for a daemon that needs what the entry gives it (on Windows, to start
/// elevated).
///
/// | OS | A plain entry | An elevated one |
/// |---|---|---|
/// | Windows | a value of the user's `Run` registry key | a Task Scheduler task |
/// | others | none yet: every call fails with `Unsupported` | the same |
///
/// A name has at most one entry: registering either kind replaces the other. What an OS does is in
/// `platform`: one function there for each method here.
#[derive(Debug, Clone, Copy)]
pub struct Autostart<'a> {
    name: &'a str,
}

impl<'a> Autostart<'a> {
    /// The entry called `name`: on Windows the name of the `Run` value or the task. Doesn't look
    /// whether there is one. Every method fails with `InvalidInput` for a name that can't be a file
    /// name (Windows' rules, on every OS).
    #[must_use]
    pub fn new(name: &'a str) -> Self {
        Autostart { name }
    }

    /// Registers `program` (an absolute path to an existing file) with `args`, in place of any entry
    /// of this name.
    ///
    /// With `elevated` it starts with the user's full rights, without a prompt. Registering that
    /// takes an elevated process, and so does replacing an elevated entry by a plain one; nothing here
    /// asks for elevation. When another account's password was used to elevate, the entry is that
    /// account's.
    ///
    /// # Errors
    ///
    /// - `InvalidInput`: `program` isn't absolute, or an argument has a control character. On Windows
    ///   also: a plain entry's command line is over 260 characters, the most the `Run` key takes.
    /// - `NotFound`: `program` isn't a file.
    /// - `PermissionDenied`: it takes an elevated process. The entry that was there is still there.
    /// - `Unsupported`: this OS has no backend.
    /// - Anything else: the OS refused. If it did so between the two steps of a replacement, there may
    ///   be no entry or both; registering again puts that right.
    pub fn register(&self, program: &Path, args: &[&str], elevated: bool) -> io::Result<()> {
        self.check_name()?;
        if !program.is_absolute() {
            return Err(invalid(format!(
                "{} is not an absolute path",
                program.display()
            )));
        }
        if !program.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} is not a file", program.display()),
            ));
        }
        if args.iter().any(|arg| arg.contains(char::is_control)) {
            return Err(invalid("an argument has a control character".into()));
        }
        platform::register_entry(self.name, program, args, elevated)
    }

    /// Removes the entry, of either kind. Fine when there is none.
    ///
    /// # Errors
    ///
    /// `PermissionDenied` when there is an elevated entry and this process isn't elevated (a plain one
    /// is removed all the same), `Unsupported` on an OS without a backend, else the OS's error.
    pub fn unregister(&self) -> io::Result<()> {
        self.check_name()?;
        platform::unregister_entry(self.name)
    }

    /// Whether there is an entry, of either kind. One the user turned off in the OS's own settings
    /// (Task Manager's startup list) still counts.
    ///
    /// # Errors
    ///
    /// `Unsupported` on an OS without a backend, else the OS's error when it can't tell.
    pub fn is_registered(&self) -> io::Result<bool> {
        self.check_name()?;
        platform::entry_registered(self.name)
    }

    /// Runs the entry now, without a console. For a [`StartOptions::hook`](crate::StartOptions::hook):
    /// the command line the hook gets isn't used, the entry has its own.
    ///
    /// An elevated entry is run by the OS, elevated, also when this process isn't
    /// (`Started::Elsewhere`). A plain one is spawned from here as
    /// [`spawn_detached`](crate::spawn_detached) does (`Started::Child`), in the program's folder. An
    /// elevated process refuses that: any program of the user can change a plain entry, and would
    /// get its command run elevated.
    ///
    /// # Errors
    ///
    /// - `NotFound`: there is no entry, and only then. The hook can spawn the daemon instead.
    /// - `PermissionDenied`: a plain entry, and this process is elevated.
    /// - `Unsupported`: this OS has no backend; as for `NotFound`.
    /// - Anything else: there is an entry, and running it failed.
    pub fn start(&self) -> io::Result<Started> {
        self.check_name()?;
        platform::start_entry(self.name)
    }

    /// Not only for looks: `schtasks /delete` takes `*` for every task there is.
    fn check_name(&self) -> io::Result<()> {
        let bad = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
        if self.name.is_empty() || self.name.contains(bad) {
            return Err(invalid(format!(
                "{:?} can't name an autostart entry",
                self.name
            )));
        }
        Ok(())
    }
}

fn invalid(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Refused before the OS is asked, so this changes nothing on Windows either.
    #[test]
    fn a_name_that_is_not_a_file_name_is_refused() {
        let exe = std::env::current_exe().unwrap();
        for name in ["", "*", "/f", r"a\b", "a\"b", "a\nb"] {
            let entry = Autostart::new(name);
            for error in [
                entry.register(&exe, &[], false).unwrap_err(),
                entry.unregister().unwrap_err(),
                entry.is_registered().unwrap_err(),
                entry.start().unwrap_err(),
            ] {
                assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
            }
        }
    }

    #[test]
    fn a_program_or_argument_that_cannot_work_is_refused() {
        let entry = Autostart::new("beals-test-no-such-entry");
        let exe = std::env::current_exe().unwrap();
        let kind = |program: &Path, args: &[&str]| {
            let error = entry.register(program, args, false).unwrap_err();
            error.kind()
        };
        let relative = Path::new("appd");
        assert_eq!(kind(relative, &[]), io::ErrorKind::InvalidInput);
        assert_eq!(kind(&exe, &["a\0b"]), io::ErrorKind::InvalidInput);
        let missing = exe.with_file_name("no-such-program");
        assert_eq!(kind(&missing, &[]), io::ErrorKind::NotFound);
        // A folder is there, but can't be run.
        assert_eq!(kind(exe.parent().unwrap(), &[]), io::ErrorKind::NotFound);
    }

    #[cfg(not(windows))]
    #[test]
    fn every_call_is_unsupported_here() {
        let entry = Autostart::new("beals-test-no-such-entry");
        let exe = std::env::current_exe().unwrap();
        for error in [
            entry.register(&exe, &["--x"], false).unwrap_err(),
            entry.register(&exe, &[], true).unwrap_err(),
            entry.unregister().unwrap_err(),
            entry.is_registered().unwrap_err(),
            entry.start().unwrap_err(),
        ] {
            assert_eq!(error.kind(), io::ErrorKind::Unsupported, "{error}");
        }
    }
}
