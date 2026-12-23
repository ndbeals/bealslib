# beals try: shelved

2026-12-22. Shelved by the owner, with no date to pick it up. It works on Linux and lives only on this
branch. Design: [the spec](../specs/2026-12-22-beals-overlay-design.md).

**To bring it back:** `main` contains these commits and one that undoes them, so merging this branch is
not enough. Revert the commit "chore: shelve beals try and beals-overlay" on `main`, then merge this
branch for these notes.

## What it was for

Seeing which git-tracked files a command such as `go mod tidy` would change, before they change. It has to
work on Windows too.

## What we would build now

A temporary `git clone --shared` beside the project, with the uncommitted and new files copied in. Run the
command there, let git say what changed, and write that back after a yes. Not built or timed.

- Works the same on every OS, with no driver. `semver release` rehearses in a worktree in much the same way.
- A clone and not a worktree: worktrees share branches and tags, so a tag made in one is real.
- Beside the project, so that `../other-repo` still resolves.
- Ignored files (`target/`, `node_modules/`, `.env`) are missing in it. Writes to the project's absolute
  path are still real.
- Diff, question, conflict check and write-back in `crates/beals/src/trial.rs` can mostly stay.

## Other ways, and what we know of them

| Way | Tried | Finding |
|---|---|---|
| FUSE on `sandfs-core` (this branch) | yes, Linux | Works; commands see ignored files. Slower than the disk. No hard links, only the executable bit. macOS and Windows need a mount each |
| Kernel overlayfs in a namespace | by hand, Linux 7.0 | At the project's real path, without root: `unshare --map-current-user --keep-caps -m`, then `mount -t overlay … -o userxattr`. Hard links and permissions work, `git status` 0.05 s. `sudo` does not work inside. Some distributions block it |
| `bubblewrap` | no | Does the same with `--overlay-src` and `--overlay` |
| FUSE at the real path, macOS and Windows | no | Not private: every program would see the overlay. WinFsp cannot mount over a folder with files in it |
| Windows bind links (`CreateBindLink`) | no | Can cover the real path, but system-wide and only for administrators |

## Known gaps in this version

- Linux only, and it refuses linked worktrees.
- The tests that mount are ignored by default, so CI does not run them.
- Writing many files is slow: 2 GB in 2,001 files took 18 s.
