//! Who runs this process.

use std::io;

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

    #[cfg(unix)]
    #[test]
    fn user_id_is_the_effective_uid() {
        assert_eq!(
            user_id().unwrap(),
            rustix::process::geteuid().as_raw().to_string()
        );
    }
}
