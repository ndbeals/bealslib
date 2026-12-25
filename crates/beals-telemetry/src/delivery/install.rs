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

/// `InvalidInput` if `dir` is empty: that would be the current folder.
fn create_data_dir(dir: &Path) -> io::Result<()> {
    if super::is_nowhere(dir) {
        let message = "there is no data folder";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
    }
    crate::folder::create(dir)
}

/// Reads `<dir>/install-id`, or makes a UUID v4 and writes it there. The file is created with
/// `create_new`, so processes racing on an empty folder agree: the losers read the winner's id.
/// A file that stays invalid for about 200 ms is replaced (the id is read once more just before it
/// is removed, so one filled in the meantime is kept; a process that stalls between that read and
/// the removal can still lose it, which plain files can't prevent).
///
/// # Errors
///
/// Fails if the folder can't be created, or the file can't be written, read or replaced, and with
/// `InvalidInput` if `dir` is empty (that would be the current folder). For a root process on Unix,
/// with `PermissionDenied` if someone else can change `dir`: see
/// [`Options::log_dir`](crate::Options::log_dir).
pub fn install_id(dir: &Path) -> io::Result<String> {
    install_id_with(dir, WAITS, WAIT, || {})
}

/// `install_id` with the wait as parameters, and `before_reread` called just before the last look
/// at a file that stayed invalid (for tests).
fn install_id_with(
    dir: &Path,
    waits: u32,
    wait: Duration,
    mut before_reread: impl FnMut(),
) -> io::Result<String> {
    create_data_dir(dir)?;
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
                if waited == waits {
                    before_reread();
                    // Another process may have removed it or filled it since the read above.
                    match fs::read_to_string(&path) {
                        Ok(text) if Uuid::parse_str(text.trim()).is_ok() => continue,
                        Ok(_) => match fs::remove_file(&path) {
                            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                            _ => {}
                        },
                        // Gone: go round and make it.
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        // Unreadable (a folder, no permission): waiting won't change that.
                        Err(e) => return Err(e),
                    }
                    waited = 0;
                } else {
                    waited += 1;
                    thread::sleep(wait);
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Whether the first-run telemetry notice is still to be shown. Not if `dir` is empty: without a data
/// folder nothing is sent, and it couldn't be remembered.
#[must_use]
pub fn notice_pending(dir: &Path) -> bool {
    !super::is_nowhere(dir) && !dir.join(NOTICE).exists()
}

/// Remembers that the notice was shown. If the write fails, it shows again next time.
///
/// # Errors
///
/// Fails if the folder can't be created or the marker file can't be written, with `InvalidInput` if
/// `dir` is empty (that would be the current folder), and for a root process on Unix if someone else
/// can change `dir`.
pub fn mark_notice_seen(dir: &Path) -> io::Result<()> {
    create_data_dir(dir)?;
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
    fn install_id_keeps_an_id_written_just_before_the_last_look() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, "").unwrap();
        let id = Uuid::new_v4().to_string();
        let mut reached = false;
        // The wait runs out with the file still empty; the id lands right before the re-read.
        let got = install_id_with(dir.path(), 2, Duration::from_millis(1), || {
            reached = true;
            fs::write(&path, &id).unwrap();
        })
        .unwrap();
        assert!(reached, "the file was never re-read");
        assert_eq!(got, id);
        assert_eq!(fs::read_to_string(&path).unwrap(), id);
    }

    #[test]
    fn install_id_fails_when_the_file_cannot_be_read() {
        // A folder where the file should be: it can't be read, and waiting won't help.
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(FILE)).unwrap();
        assert!(install_id(dir.path()).is_err());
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

    #[test]
    fn without_a_data_folder_there_is_no_notice() {
        // Not in the current folder, which an empty path would be. (This test's own process, under
        // nextest.)
        let dir = tempfile::tempdir().unwrap();
        std::env::set_current_dir(dir.path()).unwrap();
        assert!(!notice_pending(Path::new("")));
        let refused = mark_notice_seen(Path::new("")).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read_dir(".").unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn root_writes_nothing_where_someone_else_can_change_it() {
        let dir = tempfile::tempdir().unwrap();
        if !crate::folder::unix::pass_for_root() {
            return;
        }
        let refused = io::ErrorKind::PermissionDenied;
        assert_eq!(install_id(dir.path()).unwrap_err().kind(), refused);
        assert_eq!(mark_notice_seen(dir.path()).unwrap_err().kind(), refused);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
