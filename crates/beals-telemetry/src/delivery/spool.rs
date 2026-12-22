//! A folder of telemetry bodies waiting to be sent. Each `put` writes one file, so nothing is lost
//! if the app stops, and the drain reads them back oldest first.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{create_new, warn};

/// A half-written file older than this was left by a run that died.
const STALE_TMP: Duration = Duration::from_mins(10);
/// A file of the spool's in `rejected/` older than this is deleted, unless the app says otherwise.
pub(super) const KEEP_REJECTED: Duration = Duration::from_hours(336);
/// How long the counted size is trusted: other processes add and remove files too.
const RECOUNT: Duration = Duration::from_secs(60);

#[cfg(test)]
thread_local! {
    /// The folders this thread has listed, for tests: that is the work that grows with the spool.
    pub(crate) static LISTED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Every listing of the spool's folders goes through here.
fn list(dir: &Path) -> io::Result<fs::ReadDir> {
    #[cfg(test)]
    LISTED.with(|listed| listed.borrow_mut().push(dir.to_owned()));
    fs::read_dir(dir)
}

/// Process-wide, so two `Spool`s on one folder never pick the same name.
static COUNTER: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Traces,
    Metrics,
    Logs,
}

impl Signal {
    const ALL: [Signal; 3] = [Signal::Traces, Signal::Metrics, Signal::Logs];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Signal::Traces => "traces",
            Signal::Metrics => "metrics",
            Signal::Logs => "logs",
        }
    }

    /// The OTLP/HTTP path this signal is posted to.
    pub(crate) fn path(self) -> &'static str {
        match self {
            Signal::Traces => "/v1/traces",
            Signal::Metrics => "/v1/metrics",
            Signal::Logs => "/v1/logs",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    pub(crate) signal: Signal,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum PutError {
    /// The spool holds as much as it may.
    #[error("the spool is full")]
    Full,
    #[error(transparent)]
    Io(#[from] io::Error),
}

pub(crate) struct Spool {
    dir: PathBuf,
    max_bytes: u64,
    /// How long `rejected/` keeps a file, unless its space is needed. `None`: until it is.
    keep_rejected: Option<Duration>,
    /// The size of the pending files and `rejected/`, and when it was counted. `None` until the first
    /// `put` counts it: that takes long in a big spool, and `open` runs on the app's own thread.
    size: Mutex<Option<(Instant, u64)>>,
    /// Whether passing half of `max_bytes` was warned about. A process has one spool.
    warned_half: AtomicBool,
    refused: AtomicU64,
    rejected: AtomicU64,
    /// Test fault: this many of the next `done` calls fail.
    #[cfg(test)]
    pub(crate) fail_done: AtomicU32,
}

impl Spool {
    /// Creates `dir` and `dir/rejected`, and looks at nothing in them: the first `put` does.
    pub(crate) fn open(dir: PathBuf, max_bytes: u64) -> io::Result<Spool> {
        crate::folder::create(&dir.join("rejected"))?;
        Ok(Spool {
            size: Mutex::new(None),
            dir,
            max_bytes,
            keep_rejected: Some(KEEP_REJECTED),
            warned_half: AtomicBool::new(false),
            refused: AtomicU64::new(0),
            rejected: AtomicU64::new(0),
            #[cfg(test)]
            fail_done: AtomicU32::new(0),
        })
    }

    /// Deletes the spool's own `.tmp` files that a dead run left behind.
    fn sweep_tmp(&self) {
        for e in list(&self.dir).into_iter().flatten().flatten() {
            let path = e.path();
            let stale = is_ours(&path)
                && path.extension().is_some_and(|x| x == "tmp")
                && e.metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > STALE_TMP));
            if stale {
                let _ = fs::remove_file(path);
            }
        }
    }

    pub(crate) fn keep_rejected(self, keep_rejected: Option<Duration>) -> Spool {
        Spool {
            keep_rejected,
            ..self
        }
    }

    /// Writes `body` as a new file named `<unix ms>-<pid>-<n>.<signal>.json`, unless that would pass
    /// the cap even without the refused files, the oldest of which make room for it. `pending` sorts by the numbers; the process id and counter keep names apart. The first
    /// one also counts what the spool holds, and cleans up after dead runs.
    pub(crate) fn put(&self, signal: Signal, body: &[u8]) -> Result<(), PutError> {
        let len = body.len() as u64;
        let past_half = {
            // Checked and reserved together, so threads can't each fit under the cap.
            let mut size = self.size.lock().unwrap_or_else(PoisonError::into_inner);
            if size.is_none() {
                self.sweep_tmp();
            }
            let bytes = self.counted(&mut size)?;
            let over = bytes.saturating_add(len).saturating_sub(self.max_bytes);
            if over > 0 {
                *bytes = bytes.saturating_sub(self.make_room(over));
            }
            if bytes.saturating_add(len) > self.max_bytes {
                self.refused.fetch_add(1, Ordering::Relaxed);
                return Err(PutError::Full);
            }
            *bytes += len;
            *bytes > self.max_bytes / 2
        };
        // Not under the lock: a warning goes to the app's own log.
        if past_half && !self.warned_half.swap(true, Ordering::Relaxed) {
            warn("the spool is more than half full; once it is full, new batches are lost");
        }
        self.write(signal, body).map_err(|e| {
            self.shrink(len);
            e.into()
        })
    }

    fn write(&self, signal: Signal, body: &[u8]) -> io::Result<()> {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("{ms:013}-{}-{n:06}.{}", std::process::id(), signal.name());
        let tmp = self.dir.join(format!("{name}.tmp"));
        let write_tmp = || {
            let mut file = create_new(&tmp)?;
            file.write_all(body)?;
            // On disk before the rename, or a crash could leave a named file with no body.
            beals_platform::sync_file(&file)
        };
        let result = write_tmp()
            .or_else(|e| {
                // The folder may have been deleted while the app runs.
                if e.kind() != io::ErrorKind::NotFound {
                    return Err(e);
                }
                fs::create_dir_all(&self.dir)?;
                write_tmp()
            })
            // Rename is atomic, so `pending` never sees a half-written file.
            .and_then(|()| fs::rename(&tmp, self.dir.join(format!("{name}.json"))));
        match result {
            Ok(()) => {
                // The rename itself must survive a crash too. Windows can't open a folder like this.
                // The file is in place by now, so a failure here doesn't fail the `put`.
                #[cfg(unix)]
                let _ = fs::File::open(&self.dir).and_then(|d| beals_platform::sync_file(&d));
                Ok(())
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                Err(e)
            }
        }
    }

    /// The `.json` files, oldest first.
    pub(crate) fn pending(&self) -> io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        for e in list(&self.dir)?.flatten() {
            let path = e.path();
            let Some(key) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(parse_name)
            else {
                continue;
            };
            out.push((
                key,
                Entry {
                    path,
                    signal: key.3,
                },
            ));
        }
        // By number, not text: the process id has no padding.
        out.sort_by_key(|(k, _)| (k.0, k.2, k.1));
        Ok(out.into_iter().map(|(_, e)| e).collect())
    }

    pub(crate) fn read(e: &Entry) -> io::Result<Vec<u8>> {
        fs::read(&e.path)
    }

    pub(crate) fn done(&self, e: &Entry) -> io::Result<()> {
        #[cfg(test)]
        if self
            .fail_done
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(io::Error::other("test fault"));
        }
        let len = fs::metadata(&e.path).map_or(0, |m| m.len());
        self.remove(&e.path, len)
    }

    /// Deletes a counted file of `len` bytes. Under the lock, so that a count sees it either there or
    /// already taken off.
    fn remove(&self, path: &Path, len: u64) -> io::Result<()> {
        let mut size = self.size.lock().unwrap_or_else(PoisonError::into_inner);
        fs::remove_file(path)?;
        if let Some((_, bytes)) = &mut *size {
            *bytes = bytes.saturating_sub(len);
        }
        Ok(())
    }

    /// Moves a body the server refused out of the queue, keeping it for a look.
    pub(crate) fn reject(&self, e: &Entry) -> io::Result<()> {
        let name = e
            .path
            .file_name()
            .ok_or_else(|| io::Error::other("entry has no name"))?;
        let rejected = self.dir.join("rejected");
        let target = rejected.join(name);
        // So that a count doesn't miss the file, or see it in both folders.
        let _counting = self.size.lock().unwrap_or_else(PoisonError::into_inner);
        match fs::rename(&e.path, &target) {
            // The folder was deleted: make it again, or the file stays pending and is sent again.
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(&rejected)?;
                fs::rename(&e.path, &target)?;
            }
            done => done?,
        }
        self.rejected.fetch_add(1, Ordering::Relaxed);
        // A rename keeps the modified time, and `prune_rejected` counts a file's age from it. The
        // file is moved either way, so a failure here only shortens how long it is kept.
        let _ = fs::File::options()
            .write(true)
            .open(&target)
            .and_then(|f| f.set_modified(SystemTime::now()));
        Ok(())
    }

    /// Deletes the spool's files that `rejected/` has kept for longer than it should as of `now`.
    pub(crate) fn prune_rejected(&self, now: SystemTime) {
        let Some(keep) = self.keep_rejected else {
            return;
        };
        let Ok(files) = list(&self.dir.join("rejected")) else {
            return;
        };
        for e in files.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if !is_ours(&e.path()) {
                continue;
            }
            let old = meta
                .modified()
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > keep);
            if old {
                let _ = self.remove(&e.path(), meta.len());
            }
        }
    }

    /// Deletes the files in `rejected/` that were refused first until `needed` bytes are free, and gives
    /// how many are. If all of them wouldn't be enough, it deletes none. For `put`, which holds the
    /// lock and takes them off the size.
    fn make_room(&self, needed: u64) -> u64 {
        let files = list(&self.dir.join("rejected")).into_iter().flatten();
        let mut files: Vec<_> = files
            .flatten()
            .filter(|e| is_ours(&e.path()))
            .filter_map(|e| Some((e.metadata().ok()?, e.path())))
            .map(|(meta, path)| (meta.modified().ok(), path, meta.len()))
            .collect();
        if files.iter().map(|(_, _, len)| len).sum::<u64>() < needed {
            return 0;
        }
        files.sort();
        let mut freed = 0;
        for (_, path, len) in files {
            if freed >= needed {
                break;
            }
            if fs::remove_file(path).is_ok() {
                freed += len;
            }
        }
        freed
    }

    /// The size of the pending files and `rejected/`, counted at most once a minute. `None` before the
    /// first `put` has counted it.
    pub(crate) fn bytes(&self) -> Option<u64> {
        let mut size = self.size.lock().unwrap_or_else(PoisonError::into_inner);
        size.as_ref()?;
        self.counted(&mut size).ok().copied()
    }

    /// The size in `size`, counted again if there is none or it's old.
    fn counted<'a>(&self, size: &'a mut Option<(Instant, u64)>) -> io::Result<&'a mut u64> {
        if size.is_none_or(|(at, _)| at.elapsed() > RECOUNT) {
            *size = Some((Instant::now(), self.count()?));
        }
        let (_, bytes) = size.get_or_insert((Instant::now(), 0));
        Ok(bytes)
    }

    /// How many batches `put` turned away because the spool was full.
    pub(crate) fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// How many batches this process moved to `rejected/`.
    pub(crate) fn rejected(&self) -> u64 {
        self.rejected.load(Ordering::Relaxed)
    }

    fn shrink(&self, len: u64) {
        let mut size = self.size.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, bytes)) = &mut *size {
            *bytes = bytes.saturating_sub(len);
        }
    }

    /// Adds up the pending files and `rejected/`, from disk. Fails if the pending ones can't be listed:
    /// taking that for an empty spool would let it grow past its cap.
    fn count(&self) -> io::Result<u64> {
        let pending = match self.pending() {
            // The folder was deleted: `write` makes it again.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            pending => pending?,
        };
        let pending = pending.into_iter().map(|e| e.path);
        let rejected = list(&self.dir.join("rejected"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_ours(p));
        Ok(pending
            .chain(rejected)
            .filter_map(|p| fs::metadata(p).ok())
            .map(|m| m.len())
            .sum())
    }
}

/// Whether the spool wrote this file: `<ms>-<pid>-<n>.<signal>` and `.json` or `.tmp`. Nothing else
/// in the folder is the spool's to delete or count.
pub(crate) fn is_ours(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        n.strip_suffix(".json")
            .or_else(|| n.strip_suffix(".tmp"))
            .is_some_and(|stem| parse_stem(stem).is_some())
    })
}

/// Reads `<ms>-<pid>-<n>.<signal>.json` into (ms, pid, n, signal); other names are not ours.
fn parse_name(name: &str) -> Option<(u128, u32, u32, Signal)> {
    parse_stem(name.strip_suffix(".json")?)
}

fn parse_stem(stem: &str) -> Option<(u128, u32, u32, Signal)> {
    let (base, signal) = stem.rsplit_once('.')?;
    let signal = Signal::ALL.into_iter().find(|s| s.name() == signal)?;
    let mut parts = base.split('-');
    let ms = parts.next()?.parse().ok()?;
    let pid = parts.next()?.parse().ok()?;
    let n = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((ms, pid, n, signal))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIG: u64 = 1 << 30;

    fn open(dir: &tempfile::TempDir) -> Spool {
        Spool::open(dir.path().to_path_buf(), BIG).unwrap()
    }

    #[test]
    fn put_then_pending_then_done() {
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        for body in [&b"one"[..], b"two", b"three"] {
            spool.put(Signal::Traces, body).unwrap();
        }
        let pending = spool.pending().unwrap();
        let bodies: Vec<_> = pending.iter().map(|e| Spool::read(e).unwrap()).collect();
        assert_eq!(
            bodies,
            [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
        );
        assert_eq!(spool.bytes(), Some(11));
        // <13 digit ms>-<pid>-<6 digit n>.traces.json
        let name = pending[0].path.file_name().unwrap().to_str().unwrap();
        let (ms, rest) = name.split_once('-').unwrap();
        let (pid, rest) = rest.split_once('-').unwrap();
        let (n, tail) = rest.split_once('.').unwrap();
        assert_eq!((ms.len(), n.len(), tail), (13, 6, "traces.json"));
        assert_eq!(pid, std::process::id().to_string());
        spool.done(&pending[1]).unwrap();
        assert_eq!(spool.bytes(), Some(8));
        assert_eq!(spool.pending().unwrap().len(), 2);
    }

    #[test]
    fn put_names_match_alt_tab() {
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        spool.put(Signal::Traces, b"x").unwrap();
        let name = spool.pending().unwrap().remove(0).path;
        let name = name.file_name().unwrap().to_str().unwrap();
        let parts: Vec<_> = name.split(['-', '.']).collect();
        assert_eq!(parts.len(), 5, "{name}");
        assert!(
            parts[..3]
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        );
        assert_eq!(parts[3..], ["traces", "json"]);
        // No temp file is left behind.
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            2,
            "the file and rejected/"
        );
    }

    #[test]
    fn signal_survives_the_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        spool.put(Signal::Logs, b"x").unwrap();
        spool.put(Signal::Metrics, b"y").unwrap();
        let signals: Vec<_> = spool
            .pending()
            .unwrap()
            .iter()
            .map(|e| e.signal.path())
            .collect();
        assert_eq!(signals, ["/v1/logs", "/v1/metrics"]);
    }

    #[test]
    fn reject_moves_to_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        spool.put(Signal::Metrics, b"bad").unwrap();
        let entry = spool.pending().unwrap().remove(0);
        spool.reject(&entry).unwrap();
        assert!(spool.pending().unwrap().is_empty());
        let moved = dir
            .path()
            .join("rejected")
            .join(entry.path.file_name().unwrap());
        assert_eq!(fs::read(moved).unwrap(), b"bad");
    }

    #[test]
    fn reject_remakes_a_deleted_rejected_folder() {
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        spool.put(Signal::Logs, b"bad").unwrap();
        fs::remove_dir_all(dir.path().join("rejected")).unwrap();
        let entry = spool.pending().unwrap().remove(0);
        spool.reject(&entry).unwrap();
        assert!(spool.pending().unwrap().is_empty());
        assert!(
            dir.path()
                .join("rejected")
                .join(entry.path.file_name().unwrap())
                .exists()
        );
    }

    #[test]
    fn put_remakes_a_deleted_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("spool");
        let spool = Spool::open(path.clone(), BIG).unwrap();
        fs::remove_dir_all(&path).unwrap();
        spool.put(Signal::Logs, b"x").unwrap();
        assert_eq!(spool.pending().unwrap().len(), 1);
    }

    #[test]
    fn two_spools_never_collide() {
        let dir = tempfile::tempdir().unwrap();
        let a = open(&dir);
        let b = open(&dir);
        fs::write(dir.path().join("x.tmp"), b"half").unwrap();
        std::thread::scope(|s| {
            for spool in [&a, &b] {
                s.spawn(move || {
                    for _ in 0..500 {
                        spool.put(Signal::Logs, b"{}").unwrap();
                    }
                });
            }
        });
        assert_eq!(a.pending().unwrap().len(), 1000);
    }

    fn listed() -> usize {
        LISTED.with(|listed| listed.take().len())
    }

    #[test]
    fn passing_half_the_cap_is_warned_about_once() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        let warned = || crate::delivery::WARNED.take();
        spool.put(Signal::Logs, &[b'x'; 500]).unwrap();
        assert_eq!(warned(), Vec::<String>::new(), "half, not past it");
        spool.put(Signal::Logs, b"x").unwrap();
        assert_eq!(warned().len(), 1);
        spool.put(Signal::Logs, b"x").unwrap();
        for entry in spool.pending().unwrap() {
            spool.done(&entry).unwrap();
        }
        spool.put(Signal::Logs, &[b'x'; 600]).unwrap();
        assert_eq!(warned(), Vec::<String>::new());
        // What an earlier run left counts.
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        spool.put(Signal::Logs, b"x").unwrap();
        assert_eq!(warned().len(), 1);
    }

    /// Several exporters put their first batch at once: none gets past the count of the others.
    #[test]
    fn first_puts_at_once_hold_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        open(&dir).put(Signal::Logs, &[b'x'; 600]).unwrap();
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        let barrier = std::sync::Barrier::new(3);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| {
                    barrier.wait();
                    let _ = spool.put(Signal::Logs, &[b'x'; 300]);
                });
            }
        });
        assert_eq!((spool.bytes(), spool.refused()), (Some(900), 2));
    }

    /// A folder that can be written to but not listed isn't an empty one.
    #[cfg(unix)]
    #[test]
    fn a_spool_that_cannot_be_counted_takes_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        let mode =
            |mode| fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
        mode(0o300);
        if fs::read_dir(dir.path()).is_ok() {
            return; // root can list anything
        }
        let put = spool.put(Signal::Logs, b"x");
        mode(0o700);
        assert!(matches!(put, Err(PutError::Io(_))), "{put:?}");
        assert_eq!(spool.bytes(), None);
        spool.put(Signal::Logs, b"x").unwrap();
    }

    /// The app's main thread opens the spool, and it can hold thousands of files.
    #[test]
    fn opening_lists_no_folder() {
        let dir = tempfile::tempdir().unwrap();
        open(&dir).put(Signal::Logs, &[b'x'; 600]).unwrap();
        listed();
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        assert_eq!(listed(), 0);
        // The first batch is only taken once the rest is counted.
        assert!(matches!(
            spool.put(Signal::Logs, &[b'x'; 600]),
            Err(PutError::Full)
        ));
        assert!(listed() > 0);
        spool.put(Signal::Logs, &[b'x'; 300]).unwrap();
        listed();
        // And once is enough.
        spool.put(Signal::Logs, &[b'x'; 10]).unwrap();
        assert_eq!(listed(), 0);
    }

    #[test]
    fn the_first_put_sweeps_stale_tmp() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("0000000000001-1-000001.logs.tmp");
        let foreign = dir.path().join("other.tmp");
        let fresh = dir.path().join("0000000000002-1-000002.logs.tmp");
        fs::write(&fresh, b"x").unwrap();
        for p in [&old, &foreign] {
            let f = fs::File::create(p).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_mins(11))
                .unwrap();
        }
        open(&dir).put(Signal::Logs, b"x").unwrap();
        assert!(!old.exists());
        assert!(foreign.exists(), "not named by the spool");
        assert!(fresh.exists());
    }

    #[test]
    fn full_spool_refuses_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        let body = [b'x'; 400];
        spool.put(Signal::Logs, &body).unwrap();
        spool.put(Signal::Logs, &body).unwrap();
        assert!(matches!(
            spool.put(Signal::Logs, &body),
            Err(PutError::Full)
        ));
        assert_eq!((spool.refused(), spool.pending().unwrap().len()), (1, 2));
        // Room is made by sending one.
        let first = spool.pending().unwrap().remove(0);
        spool.done(&first).unwrap();
        spool.put(Signal::Logs, &body).unwrap();
    }

    #[test]
    fn a_full_spool_counts_what_an_earlier_run_left() {
        let dir = tempfile::tempdir().unwrap();
        open(&dir).put(Signal::Logs, &[b'x'; 600]).unwrap();
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        assert!(matches!(
            spool.put(Signal::Logs, &[b'x'; 600]),
            Err(PutError::Full)
        ));
    }

    #[test]
    fn rejected_counts_toward_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        spool.put(Signal::Logs, &[b'x'; 600]).unwrap();
        let entry = spool.pending().unwrap().remove(0);
        spool.reject(&entry).unwrap();
        assert_eq!(spool.bytes(), Some(600));
        // A new spool on the folder counts it from disk, once something is put there.
        let again = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        assert_eq!(again.bytes(), None);
        again.put(Signal::Logs, b"x").unwrap();
        assert_eq!(again.bytes(), Some(601));
    }

    /// A spool of at most 1,000 bytes with these files in `rejected/`, the first one refused first.
    fn refused_files(dir: &tempfile::TempDir, sizes: &[usize]) -> (Spool, Vec<PathBuf>) {
        let spool = Spool::open(dir.path().to_path_buf(), 1_000).unwrap();
        let mut refused = Vec::new();
        for (i, &size) in sizes.iter().enumerate() {
            spool.put(Signal::Logs, &vec![b'x'; size]).unwrap();
            let entry = spool.pending().unwrap().remove(0);
            spool.reject(&entry).unwrap();
            let path = dir
                .path()
                .join("rejected")
                .join(entry.path.file_name().unwrap());
            // Refused a minute apart, long ago.
            let at = SystemTime::now() - Duration::from_mins(60 - i as u64);
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(at).unwrap();
            refused.push(path);
        }
        (spool, refused)
    }

    fn exist(paths: &[PathBuf]) -> Vec<bool> {
        paths.iter().map(|p| p.exists()).collect()
    }

    #[test]
    fn refused_files_make_room_for_new_ones() {
        for keep in [None, Some(KEEP_REJECTED), Some(Duration::MAX)] {
            let dir = tempfile::tempdir().unwrap();
            let (spool, refused) = refused_files(&dir, &[300, 300, 300]);
            let spool = spool.keep_rejected(keep);
            // It fits: nothing goes, and `rejected/` isn't even listed.
            listed();
            spool.put(Signal::Logs, &[b'x'; 100]).unwrap();
            assert_eq!((listed(), exist(&refused)), (0, vec![true; 3]));
            // The oldest goes, and only as many as it takes.
            spool.put(Signal::Logs, &[b'x'; 300]).unwrap();
            assert_eq!(exist(&refused), [false, true, true], "{keep:?}");
            spool.put(Signal::Logs, &[b'x'; 500]).unwrap();
            assert_eq!(exist(&refused), [false; 3]);
            assert_eq!((spool.refused(), spool.bytes()), (0, Some(900)));
            // Waiting files never go.
            assert!(matches!(
                spool.put(Signal::Logs, &[b'x'; 200]),
                Err(PutError::Full)
            ));
            assert_eq!((spool.refused(), spool.pending().unwrap().len()), (1, 3));
        }
    }

    /// Deleting them wouldn't make the batch fit, so they stay for a look.
    #[test]
    fn refused_files_stay_when_they_cannot_make_room() {
        let dir = tempfile::tempdir().unwrap();
        let (spool, refused) = refused_files(&dir, &[200]);
        let notes = dir.path().join("rejected").join("notes.json");
        fs::write(&notes, [b'x'; 900]).unwrap();
        for too_big in [1_001, usize::from(u16::MAX)] {
            let put = spool.put(Signal::Logs, &vec![b'x'; too_big]);
            assert!(matches!(put, Err(PutError::Full)));
        }
        spool.put(Signal::Logs, &[b'x'; 700]).unwrap();
        assert!(matches!(
            spool.put(Signal::Logs, &[b'x'; 400]),
            Err(PutError::Full)
        ));
        assert_eq!(exist(&refused), [true]);
        spool.put(Signal::Logs, &[b'x'; 200]).unwrap();
        assert_eq!(exist(&refused), [false]);
        assert!(notes.exists(), "not the spool's");
    }

    #[test]
    fn old_rejected_files_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        spool.put(Signal::Logs, b"bad").unwrap();
        let entry = spool.pending().unwrap().remove(0);
        // Queued for a month before the server refused it: the 14 days start at the rejection.
        let day = Duration::from_hours(24);
        let queued = fs::File::options().write(true).open(&entry.path).unwrap();
        queued.set_modified(SystemTime::now() - 30 * day).unwrap();
        drop(queued);
        spool.reject(&entry).unwrap();
        let moved = dir
            .path()
            .join("rejected")
            .join(entry.path.file_name().unwrap());
        spool.prune_rejected(SystemTime::now() + 13 * day);
        assert!(moved.exists());
        assert_eq!(spool.bytes(), Some(3));
        spool.prune_rejected(SystemTime::now() + 15 * day);
        assert!(!moved.exists());
        assert_eq!(spool.bytes(), Some(0));
    }

    #[test]
    fn how_long_rejected_files_are_kept_can_be_chosen() {
        let day = Duration::from_hours(24);
        for (keep, after, kept) in [
            (Some(2 * day), day, true),
            (Some(2 * day), 3 * day, false),
            (None, 10_000 * day, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let spool = open(&dir).keep_rejected(keep);
            spool.put(Signal::Logs, b"bad").unwrap();
            spool.reject(&spool.pending().unwrap().remove(0)).unwrap();
            spool.prune_rejected(SystemTime::now() + after);
            assert_eq!(spool.bytes() == Some(3), kept, "{keep:?} after {after:?}");
        }
    }

    #[test]
    fn prune_rejected_keeps_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        let rejected = dir.path().join("rejected");
        let ours = rejected.join("0000000000001-1-000001.logs.json");
        let foreign = [
            rejected.join("notes.json"),
            rejected.join("other.tmp"),
            rejected.join("old.txt"),
        ];
        for p in foreign.iter().chain([&ours]) {
            fs::write(p, b"x").unwrap();
        }
        spool.prune_rejected(SystemTime::now() + Duration::from_hours(24 * 15));
        assert!(!ours.exists());
        assert!(foreign.iter().all(|p| p.exists()));
    }

    #[test]
    fn rejected_foreign_files_do_not_count() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("rejected")).unwrap();
        fs::write(dir.path().join("rejected").join("notes.json"), b"xxxx").unwrap();
        let spool = open(&dir);
        spool.put(Signal::Logs, b"x").unwrap();
        assert_eq!(spool.bytes(), Some(1));
    }

    #[test]
    fn is_ours_takes_what_the_spool_writes() {
        for ok in [
            "0000000000001-1-000001.logs.json",
            "0000000000001-1-000001.logs.tmp",
            "1-2-3.traces.json",
        ] {
            assert!(is_ours(Path::new(ok)), "{ok}");
        }
        for no in [
            "notes.json",
            "other.tmp",
            "1-2-3.logs",
            "1-2-3.other.json",
            "1-2.logs.json",
            "1-2-3-4.logs.tmp",
            "x.logs.tmp",
        ] {
            assert!(!is_ours(Path::new(no)), "{no}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn spool_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let spool = open(&dir);
        spool.put(Signal::Logs, b"x").unwrap();
        let entry = spool.pending().unwrap().remove(0);
        assert_eq!(
            fs::metadata(entry.path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}
