# beals-telemetry: a root process writes no telemetry where someone else can interfere

**Status: built on 2026-12-22, with macOS ACLs (the owner's choice).** The code is
`crates/beals-telemetry/src/folder.rs`, and it wins over the sketch below: `LocalFiles::open` and `run.rs` came after this
plan and use it too, `purge` checks before it lists anything, and any ACL entry on macOS that isn't a denial
refuses the folder. The question was: when beals-telemetry runs as root and others can
change its log or data folder, should it refuse the folder (this plan), get an owner option, or stay as documented? Until
then the limit was written down at `Options::log_dir` and in
[2026-12-15-beals-telemetry-followups.md](2026-12-15-beals-telemetry-followups.md).

**Recommendation: refuse, don't add an owner setting.** One small module and six call sites. No new option, no copy of
nofollow.rs, nothing changed in beals-otlp-file.

From reading the code at `bff664a`. Nothing was compiled or run. A separate review by reading listed every place where telemetry opens,
moves or deletes files; the table below covers all of them, apart from what "Left out" names.

## Why not an owner setting
`RealFs::with_owner` replaces whole files; telemetry appends to open ones, so it would need a new API or a third copy of the
walk. `tracing-appender` opens the readable log by path on every rotation and can't be made safe from outside, so it would
have to be replaced. The spool has about a dozen more path calls. And a root daemon acting for a user can't serve on Unix
today anyway (beals-ipc refuses to bind).

## Design
When the effective uid is 0, check the folder before using it. Every step from `/` down must belong to root and be writable
by root alone. If that holds, nobody else can plant or swap anything there, so the plain-path code after it is safe, later
rotations included. One check per folder at the start is enough.

- **Links:** followed if they belong to root; the target must pass the same check.
- **Sticky folders (`/tmp`):** fine on the way, if the next step exists and is root's. Not as the last existing folder, where
  anyone could create a name first.
- **Group-writable counts as writable by others.** This can refuse a folder like `/var/log` where a distribution makes it
  group-writable (Ubuntu does, from memory). The app then needs its own root-only folder.
- **Windows:** no change. The instance spec decided Windows needs no such mode.

## Where it goes in

| Place | If refused |
|---|---|
| `pipeline.rs` `start_with`, log folder | `Err(TelemetryError::Dir)`, before anything is deleted or created |
| `delivery/spool.rs` `Spool::open` | a warning; local files go on, nothing is sent (as today for a spool that can't be opened) |
| `delivery/install.rs` `install_id`, `mark_notice_seen` | `PermissionDenied` |
| `delivery/mod.rs` `purge` | nothing is deleted, a warning |
| `readable.rs` `open` | no readable file, a warning on stderr, the rest goes on |

Already covered: `daily.rs` runs only after `start_with`'s check. beals-otlp-file's own file opening isn't used, because
telemetry hands the exporters a writer. `notice_pending` only looks whether a file exists.

## Steps
One branch.

### 1. `crates/beals-telemetry/Cargo.toml`
Add `[target.'cfg(unix)'.dependencies]` with `rustix = { workspace = true, features = ["process"] }`. rustix is already in the
workspace; `Cargo.lock` gains one line.

### 2. New `src/folder.rs`, and `mod folder;` in lib.rs

```rust
//! The log and data folders. They are used by plain path, so a root process takes only folders
//! that nobody else can change: it would follow a symlink another user planted there.

use std::io;
use std::path::Path;

/// Creates `dir` and its missing parents, if [`check`] allows it.
pub(crate) fn create(dir: &Path) -> io::Result<()> {
    check(dir)?;
    std::fs::create_dir_all(dir)?;
    check(dir) // again: under a umask of 0 the new folder is open to everyone
}

/// For root on Unix: refuses (`PermissionDenied`) a folder that someone else could change, or
/// swap through a folder or symlink on the way. A missing one is fine if only root can make it.
#[cfg_attr(
    not(unix),
    allow(clippy::unnecessary_wraps, reason = "the check can fail on Unix")
)]
pub(crate) fn check(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if unix::is_root() {
        return unix::only_root_changes(&std::path::absolute(dir)?, 0);
    }
    let _ = dir;
    Ok(())
}

#[cfg(unix)]
pub(crate) mod unix {
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use std::{fs, io};

    /// Symlinks followed at most, as Linux's own limit.
    const MAX_LINKS: u32 = 40;

    #[cfg(test)]
    thread_local! {
        /// Makes this thread pass for root, for tests.
        pub(crate) static AS_ROOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub(super) fn is_root() -> bool {
        #[cfg(test)]
        if AS_ROOT.get() {
            return true;
        }
        rustix::process::geteuid().is_root()
    }

    /// `path` must be absolute. `trust` is a uid that counts as root (0 outside tests).
    pub(super) fn only_root_changes(path: &Path, trust: u32) -> io::Result<()> {
        if walk(path, trust, 0)? {
            return Err(refused(path));
        }
        Ok(())
    }

    /// Goes down from `/`, so each step is looked up in folders already found safe. Returns whether
    /// anyone may add names to the last folder that exists (a sticky one, like `/tmp`).
    fn walk(path: &Path, trust: u32, links: u32) -> io::Result<bool> {
        let mut steps: Vec<&Path> = path.ancestors().collect();
        steps.reverse();
        let mut shared = false;
        for step in steps {
            let meta = match fs::symlink_metadata(step) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => break, // root makes the rest
                found => found?,
            };
            if meta.uid() != 0 && meta.uid() != trust {
                return Err(refused(step));
            }
            shared = if meta.file_type().is_symlink() {
                if links == MAX_LINKS {
                    return Err(io::Error::other("too many levels of symbolic links"));
                }
                let target = step.parent().unwrap_or(step).join(fs::read_link(step)?);
                walk(&target, trust, links + 1)?
            } else {
                let others_write = meta.mode() & 0o022 != 0;
                if others_write && meta.mode() & 0o1000 == 0 {
                    return Err(refused(step));
                }
                others_write
            };
        }
        Ok(shared)
    }

    fn refused(path: &Path) -> io::Error {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "someone other than root can change {}, so a root process writes nothing there",
                path.display()
            ),
        )
    }
}
```

### 3. Call sites
- `start_with`: inside `if options.local_files`, call `crate::folder::check(&options.log_dir)?` before `prune`. Further down,
  `create_dir_all(&options.log_dir)` becomes `crate::folder::create`.
- `Spool::open`, `install_id_with`, `mark_notice_seen` and `open` in readable.rs: their `create_dir_all` becomes
  `crate::folder::create`. The later ones in `Spool::write` and `Spool::reject` stay: their parent was checked.
- `purge`: `crate::folder::check(&dir)?` after `read_dir` succeeded and before the first removal. In that order a missing spool
  stays silent, so an app without delivery gets no warning.

### 4. Tests
In folder.rs, `cfg(unix)`, no root needed. Set every mode with `set_permissions`.
- `only_root_changes` with `trust` = our uid, in a temp folder:
  - accepted: the folder itself; a missing one below it; an existing folder of ours inside a 1777 one; a link of ours to a
    good folder
  - refused: a folder with mode 777, 775, or 1777 as the last one; a missing folder below a 1777 one; a link to a 777 folder;
    a link to a link that lies in a 777 folder
  - a link to itself is an error, not a hang
- The same with `trust` 0 refuses our own temp folder: the real case, root in a user's folder. Return early if really root.

The wiring, `cfg(unix)`, with `AS_ROOT` set on the test's thread and the same early return, beside each function's other tests:
- `start_with` gives `Err(TelemetryError::Dir(_))`, and an old `appd-logs-<day>.jsonl` is still there
- `subscriber` sets `parts.lost`, and stderr still gets its lines
- `Sending::open` is `None`, one `WARNED` entry, no `spool` folder
- `install_id` and `mark_notice_seen` are `PermissionDenied` and create nothing
- `purge` fails and keeps a seeded `.json`; on a missing spool it is `Ok`

### 5. Docs (replacing today's warnings)
- `Options::log_dir`: a root process on Unix uses it and `data_dir` only if nobody else can change them; what happens if not.
- The `# Errors` docs of `start`, `install_id` and `mark_notice_seen`, and the doc of `init_logging`.
- README "Good to know": one bullet saying the same.
- Telemetry follow-ups: the owner entry stays as possible later work, no longer a hole: an app that acts for a user gets no
  telemetry files in that user's folder. In the instance-daemon follow-ups, "Two open limits" becomes one.

Commit: `fix(telemetry): root writes no telemetry where another user can interfere`.

## Checks
On Windows:
- `mise exec -- cargo nextest run -p beals-telemetry --all-features`
- `mise exec -- cargo clippy -p beals-telemetry --all-targets --all-features -- -D warnings`
- `mise exec -- cargo check -p beals-telemetry --lib` (without delivery)

They prove only that Windows behaves as before. **Left to CI:** whether the `cfg(unix)` code compiles, and all the new tests.
**Untested, also in CI:** a process that really is root. The tests stand in `AS_ROOT` for it.

## What an app notices
No new option and no changed signature. Nothing on Windows or for a normal user. A root process on Unix:
- in folders only root can change: nothing
- in a user's folder, also when `HOME` still points there under `sudo`: `start` fails, and the README's pattern (print it, go on
  with `Telemetry::off`) then runs without files. `init_logging` goes on with stderr only.

None of the four apps uses this crate yet, going by their tracked `.rs` and `.toml` files.

## Left out
- The owner setting, until an app acts for a user and wants its logs in that user's folder.
- Files already planted in a folder before it became root's alone.
