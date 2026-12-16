//! Delivery: the on-disk spool of batches waiting to be sent, and the install ID.

#[allow(dead_code)] // `start` (next task) runs the drain.
mod drain;
mod install;
mod spool;

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::time::Duration;

pub use install::{install_id, mark_notice_seen, notice_pending};
#[allow(unused_imports)] // `PutError`: the spool sink (next task) is the user.
pub(crate) use spool::{Entry, PutError, Signal, Spool};
#[allow(unused_imports)] // `start` (next task) is the user.
pub(crate) use drain::{Drain, Drainer, HttpSender, Outcome, Round, Sender, classify};

/// Where this process sends its telemetry, and how.
pub struct Delivery {
    /// The collector's `https://` base URL.
    pub endpoint: String,
    /// The bearer token.
    pub token: String,
    /// Whether this process sends the spool. The others only add to it.
    pub drain: bool,
    /// The time between two requests.
    pub pace: Duration,
    /// Where the spool stops taking new batches: pending files and `rejected/` together.
    pub max_bytes: u64,
    /// The resource attribute that carries the install ID, if the app wants one.
    pub install_id_key: Option<&'static str>,
}

impl Delivery {
    /// Delivery with a request every 667 ms (1.5 a second), a 1 GiB cap and no install ID.
    pub fn new(endpoint: &str, token: &str, drain: bool) -> Delivery {
        Delivery {
            endpoint: endpoint.to_owned(),
            token: token.to_owned(),
            drain,
            pace: Duration::from_millis(667),
            max_bytes: 1 << 30,
            install_id_key: None,
        }
    }
}

// By hand: the token and the endpoint must never reach a log.
impl fmt::Debug for Delivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Delivery")
            .field("drain", &self.drain)
            .finish_non_exhaustive()
    }
}

/// Deletes what the spool holds unsent (`spool/*.json`, `spool/*.tmp` and `spool/rejected/`) and
/// keeps `install-id`. A missing folder is fine.
#[allow(dead_code)] // Called by `start` (a later task).
pub(crate) fn purge(data_dir: &Path) -> io::Result<()> {
    let dir = data_dir.join("spool");
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    // Keeps going after a failure, so one stuck file doesn't keep the rest.
    let mut result = Ok(());
    for path in entries.flatten().map(|e| e.path()) {
        let ours = path.extension().is_some_and(|x| x == "json" || x == "tmp");
        if ours && let Err(e) = fs::remove_file(&path) && e.kind() != io::ErrorKind::NotFound {
            result = result.and(Err(e));
        }
    }
    match fs::remove_dir_all(dir.join("rejected")) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => result.and(Err(e)),
        _ => result,
    }
}

/// A new file for writing that is private to the user (mode 0600 on Unix) and fails if it exists.
pub(crate) fn create_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_shows_only_drain() {
        let shown = format!("{:?}", Delivery::new("https://e.example", "tok-123", true));
        assert!(shown.contains("drain: true"), "{shown}");
        assert!(!shown.contains("tok-123") && !shown.contains("e.example"), "{shown}");
    }

    #[test]
    fn purge_clears_pending_and_rejected_and_keeps_install_id() {
        let data = tempfile::tempdir().unwrap();
        let spool = Spool::open(data.path().join("spool"), 1 << 20).unwrap();
        spool.put(Signal::Traces, b"a").unwrap();
        spool.put(Signal::Logs, b"b").unwrap();
        let first = spool.pending().unwrap().remove(0);
        spool.reject(&first).unwrap();
        fs::write(data.path().join("spool").join("half.tmp"), b"x").unwrap();
        let id = install_id(data.path()).unwrap();

        purge(data.path()).unwrap();

        assert_eq!(fs::read_dir(data.path().join("spool")).unwrap().count(), 0);
        assert_eq!(install_id(data.path()).unwrap(), id);
        assert!(data.path().join("install-id").exists());
    }

    #[test]
    fn purge_of_a_missing_folder_is_ok() {
        let data = tempfile::tempdir().unwrap();
        purge(data.path()).unwrap();
    }
}
