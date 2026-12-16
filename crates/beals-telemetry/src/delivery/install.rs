//! The install ID: a random UUID kept in the data folder, so telemetry from one install can be
//! grouped. It isn't derived from the machine or the user. Also whether the first-run telemetry
//! notice was shown.

use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;
use std::{fs, thread};

use uuid::Uuid;

use super::create_new;

const FILE: &str = "install-id";
const NOTICE: &str = "telemetry-notice-seen";
/// How long a file that holds no UUID yet is given to be filled by the process that made it.
const WAIT: Duration = Duration::from_millis(10);
const WAITS: u32 = 20;

/// Reads `<dir>/install-id`, or makes a UUID v4 and writes it there. The file is created with
/// `create_new`, so processes racing on an empty folder agree: the losers read the winner's id.
/// A file that stays invalid for about 200 ms is replaced.
pub fn install_id(dir: &Path) -> io::Result<String> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    let mut waited = 0;
    loop {
        match create_new(&path) {
            Ok(mut file) => {
                let id = Uuid::new_v4().to_string();
                return file.write_all(id.as_bytes()).map(|()| id).inspect_err(|_| {
                    let _ = fs::remove_file(&path);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                let text = fs::read_to_string(&path).unwrap_or_default();
                if let Ok(id) = Uuid::parse_str(text.trim()) {
                    return Ok(id.to_string());
                }
                // Empty or short: the winner may not have written yet. Still bad after a while: garbled.
                if waited == WAITS {
                    fs::remove_file(&path)?;
                    waited = 0;
                } else {
                    waited += 1;
                    thread::sleep(WAIT);
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Whether the first-run telemetry notice is still to be shown.
pub fn notice_pending(dir: &Path) -> bool {
    !dir.join(NOTICE).exists()
}

/// Remembers that the notice was shown. If the write fails, it shows again next time.
pub fn mark_notice_seen(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(NOTICE), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_id_is_made_once() {
        let dir = tempfile::tempdir().unwrap();
        let first = install_id(dir.path()).unwrap();
        assert_eq!(first.len(), 36);
        assert!(Uuid::parse_str(&first).is_ok());
        assert_eq!(install_id(dir.path()).unwrap(), first);
    }

    #[test]
    fn notice_is_shown_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(notice_pending(dir.path()));
        mark_notice_seen(dir.path()).unwrap();
        assert!(!notice_pending(dir.path()));
    }

    #[test]
    fn install_id_replaces_a_garbled_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(FILE), "x").unwrap();
        let id = install_id(dir.path()).unwrap();
        assert!(Uuid::parse_str(&id).is_ok());
        assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), id);
    }

    #[test]
    fn install_id_fails_in_an_unwritable_dir() {
        // A folder can't be made under a file.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        fs::write(&file, "").unwrap();
        assert!(install_id(&file.join("data")).is_err());
    }

    #[test]
    fn install_id_racers_agree() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let ids: Vec<String> = thread::scope(|s| {
            let racers: Vec<_> = (0..8)
                .map(|_| s.spawn(|| install_id(&data).unwrap()))
                .collect();
            racers.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
        assert!(Uuid::parse_str(&ids[0]).is_ok());
    }
}
