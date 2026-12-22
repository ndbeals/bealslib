//! Getting a file's bytes onto the disk.

use std::fs::File;
use std::io;

/// `File::sync_all`, also on a disk that refuses it. On macOS that call asks the drive to empty its own
/// cache too, which some network volumes don't support: there this does what they do support, a plain
/// `fsync`. `file` can be an open folder on Unix.
///
/// # Errors
///
/// As `File::sync_all`.
pub fn sync_file(file: &File) -> io::Result<()> {
    match file.sync_all() {
        #[cfg(target_os = "macos")]
        Err(e) if refused(&e) => Ok(rustix::fs::fsync(file)?),
        done => done,
    }
}

/// Not for any error: after a failed write a second sync can succeed, and hide it.
#[cfg(target_os = "macos")]
fn refused(error: &io::Error) -> bool {
    use rustix::io::Errno;
    let refusals = [Errno::NOTSUP, Errno::OPNOTSUPP, Errno::INVAL, Errno::NOTTY];
    Errno::from_io_error(error).is_some_and(|e| refusals.contains(&e))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn only_a_refusal_falls_back() {
        use rustix::io::Errno;
        assert!(refused(&Errno::NOTSUP.into()));
        assert!(!refused(&Errno::IO.into()) && !refused(&Errno::NOSPC.into()));
    }
}
