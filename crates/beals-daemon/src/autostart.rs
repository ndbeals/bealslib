//! Programs the OS starts by itself, from an entry registered with it.

use std::io;

use crate::Started;

/// An entry, registered with the OS, that starts a program at sign-in. It can also be run at any
/// other time, for a daemon that needs what the entry gives it (on Windows, to start elevated).
///
/// | OS | The entry | `name` |
/// |---|---|---|
/// | Windows | a Task Scheduler task | the task's name |
/// | others | none yet: every call fails with `Unsupported` | |
///
/// The app registers the entry itself. What an OS does is in `platform`: one function there for
/// each method here.
#[derive(Debug, Clone, Copy)]
pub struct Autostart<'a> {
    name: &'a str,
}

impl<'a> Autostart<'a> {
    /// The entry called `name`. Doesn't look whether there is one.
    #[must_use]
    pub fn new(name: &'a str) -> Self {
        Autostart { name }
    }

    /// Runs the entry now, without a console. For a [`StartOptions::hook`](crate::StartOptions::hook):
    /// the command line the hook gets isn't used, the entry has its own.
    ///
    /// # Errors
    ///
    /// Fails when the entry can't be run (for example, there is none), and with `Unsupported` on an
    /// OS without a backend, where the hook can spawn the daemon instead.
    pub fn start(&self) -> io::Result<Started> {
        crate::platform::start_entry(self.name).map(|()| Started::Elsewhere)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_that_is_not_there_does_not_start() {
        let error = Autostart::new("beals-test-no-such-entry")
            .start()
            .unwrap_err();
        let unsupported = error.kind() == io::ErrorKind::Unsupported;
        assert_eq!(unsupported, !cfg!(windows), "{error}");
    }
}
