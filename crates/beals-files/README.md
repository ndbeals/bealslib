# beals-files

Safe handling of an app's config files, in one crate. It holds what PCPanel-rs and lghub-rs each
used to copy:

- **A save that never overwrites a file someone else changed.** `Fs::replace` swaps a file only if
  it still holds what the caller last saw, through a temporary file in the same folder.
- **A watcher** that notices hand edits (feature `watch`).
- **Rolling backups** and kept copies (feature `backup`).
- **An undo history** (feature `history`).
- **A file only the app writes** (feature `serde-file`): a TOML value loaded and saved, a bad file moved aside, and
  `StateFile`, which keeps such a value and saves its changes on a thread of its own.
- **File systems in memory** (feature `memory`): an empty one, and changes laid over a real one for a dry run.
- **A fault-injecting file system** for your own tests (feature `testing`).

The core (`Fs`, `RealFs`, `Replaced`, `Meta`, `Times`, `is_temp_name`) is always on. The features are off by
default, and each builds alone, so an app only pays for what it uses. The crate holds no app names:
the app passes its own in, as below.

Works on Windows, Linux and macOS. Not on crates.io: use a git dependency with a tag.

```toml
[dependencies]
beals-files = { git = "https://github.com/ndbeals/bealslib", tag = "vX.Y.Z", features = ["backup", "watch"] } # the newest tag
```

## Safe saves: `RealFs::new`

The app name only shapes the temporary file's name, `.<file>.<pid>-<n>.<app>-tmp`, so one app never
mistakes another's leftovers for its own (`is_temp_name(name, app)`).

```rust
use beals_files::{Fs, RealFs, Replaced, is_temp_name};

# fn main() -> std::io::Result<()> {
# let tmp = tempfile::tempdir()?;
# let path = tmp.path().join("settings.toml");
# std::fs::write(&path, b"a = 1")?;
let fs = RealFs::new("myapp");

// Replace only if the file still holds what we read. `private` makes a new file owner-only
// (`0600` on Unix, user and SYSTEM on Windows); a replace keeps an existing file's mode on Unix.
let seen = fs.read(&path)?;
let done = fs.replace(&path, seen.as_deref(), Some(b"a = 2"), false)?;
assert_eq!(done, Replaced::Done);

// Somebody edited it in between: nothing is written.
let stale = fs.replace(&path, Some(b"a = 1"), Some(b"a = 3"), false)?;
assert_eq!(stale, Replaced::Changed);

assert!(is_temp_name(".settings.toml.12-3.myapp-tmp", "myapp"));
assert!(!is_temp_name(".settings.toml.12-3.otherapp-tmp", "myapp"));
# Ok(())
# }
```

Running as root for a user: pass `home.owner()` from beals-instance to `RealFs::with_owner`. Then
no symlink of that user's is followed, not even a folder or file they linked on purpose (a dotfile
manager): it is refused (`PermissionDenied`). Only root's own symlinks in root's own folders count.
Root reads a file of someone else's only if it has one name and everybody may read it (a private
file of root's, linked or moved into the user's folder, is refused); writes only ever go to a new
temporary file that root makes and gives to the user.

Running as administrator on Windows, in the user's own folders: pass `beals_instance::is_elevated()` to
`RealFs::refusing_links`. A junction takes no rights to make, so any program of the user's could otherwise lead a save
to a folder that only an administrator may write to. Before something else writes there, such as a log, call
`links::check_folder` for its folder. Both look for links just before the use, so a link made in between is followed.

## A program's output: `RealFs::write`

For the file a user names after `-o`, which nobody else edits: no compare, whatever the file held. A failed
write leaves an earlier file as it was. A device or a pipe (`/dev/null`, `/dev/stdout`) takes the bytes itself.

```rust
use beals_files::RealFs;

# fn main() -> std::io::Result<()> {
# let tmp = tempfile::tempdir()?;
# let path = tmp.path().join("model.stl");
let fs = RealFs::new("myapp");
fs.write(&path, b"first")?;
fs.write(&path, b"second")?;
assert_eq!(std::fs::read(&path)?, b"second");
# Ok(())
# }
```

## The rest of `Fs`

| | |
|---|---|
| `metadata`, `exists` | what is there: file or folder, size, times |
| `read_range` | a part of a big file, without reading the rest |
| `list`, `list_folders`, `walk` | the files in a folder, its folders, every file below it |
| `copy_new`, `rename_new` | copy or move a file, never over another one |
| `set_times` | a file's modified and accessed time |

```rust
use beals_files::{Fs, RealFs};

# fn main() -> std::io::Result<()> {
# let tmp = tempfile::tempdir()?;
# let dir = tmp.path();
let fs = RealFs::new("myapp");
fs.write_new(&dir.join("a.log"), b"0123456789", false)?;
assert_eq!(fs.metadata(&dir.join("a.log"))?.unwrap().len, 10);
assert_eq!(fs.read_range(&dir.join("a.log"), 8, 100)?.unwrap(), b"89");
fs.create_dir(&dir.join("old"), false)?;
fs.rename_new(&dir.join("a.log"), &dir.join("old/a.log"))?;
assert_eq!(fs.walk(dir)?.unwrap(), [dir.join("old/a.log")]);
# Ok(())
# }
```

Left out on purpose: appending, writing a file in place and open files to write to (a crash would leave half a
file), and removing or moving folders. A type of your own that implements `Fs` needs `metadata`;
`list_folders` (so `walk` too), `rename_new` and `set_times` answer `Unsupported` until you write them.

## In memory: `MemoryFs` and `OverlayFs`

`MemoryFs` starts empty. `OverlayFs` shows another file system with your changes over it, and never writes
to that one. It doesn't check whether the real write would be allowed.

```rust
# #[cfg(feature = "memory")] {
use beals_files::{Fs, OverlayFs, RealFs};

# let tmp = tempfile::tempdir().unwrap();
# let path = tmp.path().join("settings.toml");
# std::fs::write(&path, b"a = 1").unwrap();
let fs = OverlayFs::new(RealFs::new("myapp"));
fs.replace(&path, Some(b"a = 1"), Some(b"a = 2"), false).unwrap();
assert_eq!(fs.read(&path).unwrap().unwrap(), b"a = 2");
assert_eq!(std::fs::read(&path).unwrap(), b"a = 1"); // the disk is as it was
assert_eq!(fs.changes().unwrap()[0].after.as_deref(), Some(&b"a = 2"[..]));
# }
```

## Backups: `BackupRules`

Backups go in one folder, named `<stem>-<YYYYMMDD>-<HHMMSS>[-<n>][.<label>].toml`. The app says which
files and folders it has, what a valid name inside a folder is, and what must never be backed up.
These are the parameters lghub-rs (`profiles`) and PCPanel-rs (`devices`, `secrets.toml`) use today,
and they give the names those apps already have on disk.

```rust
# #[cfg(feature = "backup")] {
use std::time::SystemTime;
use beals_files::{BackupFolder, BackupRules, Backups, RealFs};

# let tmp = tempfile::tempdir().unwrap();
let rules = BackupRules {
    // Top-level files. They must end in `.toml`.
    files: vec!["settings.toml".to_owned()],
    // Folders whose files get the folder's name in theirs. `valid` checks the file name inside
    // (decoded, without `.toml`); it must reject empty names, separators and dots.
    folders: vec![BackupFolder {
        name: "devices".to_owned(),
        valid: |name| !name.is_empty() && !name.contains(['/', '\\', '.']),
    }],
    // Never backed up, whatever the case or folder: asking is an error.
    never: vec!["secrets.toml".to_owned()],
};
let mut backups = Backups::new(tmp.path().join("backups"), rules);
backups.interval = std::time::Duration::from_secs(600); // the default
backups.keep = 10; // the default

let fs = RealFs::new("myapp");
// Before a change: `true` if a backup was made (not within the interval, not a repeat).
let made = backups.rolling(&fs, "devices/F0E1D2C3B4A5.toml", b"old", SystemTime::now(), false).unwrap();
assert!(made);
assert!(backups.rolling(&fs, "secrets.toml", b"x", SystemTime::now(), false).is_err());
# }
```

## Watching files

`Places` lists the files that matter by name and the folders whose files all matter. Pick one:

| | for |
|---|---|
| `watch_files` | an app without async, or with its own message queue: a callback on the watch's thread |
| `file_changes` | an async app on any engine: `changed().await` |
| `Watching` with `Hints` | an app that runs the loop itself, with tokio's timers |

The first two report a change only when a listed file has a new size or modified time, appeared or
went, once per burst. `Timing` sets how long the files must be quiet first, and the longest a steady
stream can put that off (`None`: no limit). The default is `QUIET` and `LONGEST`.

```rust,no_run
# #[cfg(feature = "watch")]
# async fn example() -> std::io::Result<()> {
use std::path::PathBuf;
use std::time::Duration;
use beals_files::{Places, Timing, file_changes, watch_files};

let places = Places { app: "myapp", files: vec![PathBuf::from("config/settings.toml")], folders: vec![] };
let timing = Timing { quiet: Duration::from_millis(200), longest: None };

let (queue, messages) = std::sync::mpsc::channel();
let watch = watch_files(places.clone(), timing, move || { let _ = queue.send("reload"); })?;
drop(watch); // stops it; no call starts after this
# let _ = messages;

let mut changes = file_changes(places, timing)?;
while changes.changed().await.is_some() { /* a listed file changed */ }
# Ok(())
# }
```

Dropping either stops the thread and waits for it, which can take a moment. Don't drop it while you
hold a lock the callback needs. Dropping it inside the callback is fine.

### Your own loop: `Watching`

The watcher treats events as hints only and rescans every 30 seconds; the app looks at the files themselves
when `Hints::arrived` fires and the files have been quiet for `QUIET` (see `Quiet`). Call
`Watching::refresh` after each hint so a folder that has just appeared gets its own watch.

```rust
# #[cfg(feature = "watch")] {
use std::path::PathBuf;
use beals_files::{Places, Watching};

let config = PathBuf::from("config");
let mut watching = Watching::new(Places {
    app: "myapp",
    files: vec![config.join("settings.toml"), PathBuf::from("data/secrets.toml")],
    folders: vec![config.join("devices")],
});
let hints = watching.hints(); // `hints.arrived().await` in the app's loop
watching.refresh(false, false, tokio::time::Instant::now());
# let _ = hints;
# }
```

## Undo: `History<T>`

Steps hold the whole config before and after (`Arc<T>`), merge a continuous edit (a drag) into one
step, and keep the newest 100.

```rust
# #[cfg(feature = "history")] {
use std::sync::Arc;
use beals_files::{History, Step};

let mut history = History::<String>::default();
history.push(Step {
    label: "Edited settings.toml".to_owned(),
    target: None, // `Some(..)` lets `record` merge a continuous change with the same target
    before: Arc::new("a".to_owned()),
    after: Arc::new("b".to_owned()),
});
assert_eq!(history.status(), (true, false)); // can undo, cannot redo
history.undone(); // once the app has made and saved the change
assert_eq!(history.status(), (false, true));
# }
```

## State the app keeps: `serde_file`

For a file nobody edits, such as the daemon's `state.toml`. `load` never fails: it gives the value (the
default when there is no file) and what went wrong, for the app to log. A file that doesn't parse, or isn't
UTF-8, is moved to `<file>.bad` (the latest one wins) and the default is used. `save` writes the value after
a header of comment lines, through `Fs::replace`, so it is atomic and fails if someone changed the file in
between. The folder must exist. The types are reached through the module (`beals_files::serde_file::Loaded`),
since `beals-config` has a `Loaded` too. TOML only; a file people edit is `beals-config`'s job.

```rust
# #[cfg(feature = "serde-file")] {
use beals_files::RealFs;
use beals_files::serde_file::{load, save};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const HEADER: &str = "# Written by myappd. Do not edit by hand.\n\n";

// Every field has a default, so a file from an older version still reads.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    dpi_stage: BTreeMap<String, usize>,
}

# let tmp = tempfile::tempdir().unwrap();
# let path = tmp.path().join("state.toml");
let fs = RealFs::new("myapp");
let loaded = load::<Data>(&fs, &path);
if let Some(problem) = &loaded.problem {
    eprintln!("starting without the state file: {problem}");
}
let mut data = loaded.value;
data.dpi_stage.insert("game2".to_owned(), 3);
save(&fs, &path, &data, HEADER).unwrap();
assert_eq!(load::<Data>(&fs, &path).value, data);
# }
```

### Kept and saved for you: `StateFile`

For a program that runs on, such as a daemon: the value stays in memory, each change of it is saved in the background, and
many changes at once become one save with the newest.

```rust
# #[cfg(feature = "serde-file")] {
use beals_files::{RealFs, StateFile};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    profile: String,
    presses: u64,
}

# let tmp = tempfile::tempdir().unwrap();
# let path = tmp.path().join("state.toml");
let (state, problem) = StateFile::<State>::open(RealFs::new("myapp"), path, "# Written by myappd.\n\n");
if let Some(problem) = problem {
    eprintln!("starting without the state file: {problem}");
}
state.update(|state| state.profile = "game".to_owned());
// What changes at every press is written two seconds later, or with the next change that is saved at once.
state.update_within(Duration::from_secs(2), |state| state.presses += 1);
// At the end: whatever still waits, but no longer than a second.
state.flush(Duration::from_secs(1)).unwrap();
# }
```

A file that is there but can't be read is tried again for half a second. Then the program runs with the defaults and never
writes the file, so they don't replace what it holds. Pass a `RealFs` with `refusing_links` as anywhere else, and in tests
a `MemoryFs`. It blocks in `open` and `flush` only.

## Testing: `TestFs`

`TestFs` wraps the real file system, never sleeps, and fails the calls you choose.

```rust
# #[cfg(feature = "testing")] {
use beals_files::{Fs, Op, TestFs};

# let tmp = tempfile::tempdir().unwrap();
# let path = tmp.path().join("settings.toml");
let fs = TestFs::new();
fs.fail(Op::Replace, &path, 1); // the next replace of this path fails once
assert!(fs.replace(&path, None, Some(b"x"), false).is_err());
assert!(fs.replace(&path, None, Some(b"x"), false).is_ok());
# }
```

## Known limits

- Another program can change a file in the instant between the compare and the rename.
- A read-only file is refused, on every OS, for root too. `refuse_read_only` asks that before a write.
- Windows: watching a folder whose path is over 260 characters fails.
- The no-clobber move needs a file system that can rename without replacing, or on Unix one with hard
  links. On Unix systems other than Linux and macOS only hard links are tried (so not FAT or exFAT).
- On the BSDs a change made in place is noticed only by the regular rescan, not at once.
- The watcher on macOS relies on `FSEvents`; it is tested only in CI.

MIT licensed.
