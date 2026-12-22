# An overlay to run any command on: design

2026-12-22. Status: built for Linux. The owner chose an overlay of our own over FUSE, on `sandfs-core`,
with an interface that lets `vfs` plus wrappers take its place.

## Why

`--dry-run` and `--review` cover what `beals` writes itself. cargo, git and every other program write to
a folder, so to preview them the folder itself has to be the preview.

## Parts

1. **`Engine`** (`beals-overlay`): the files of an overlay. Reads fall through to the real folder, writes
   are kept apart, `changes` lists what differs. Nothing outside `sandfs.rs` names `sandfs-core`.
2. **`mount::Mount`**: serves an `Engine` as a real folder (`fuser`, Linux). It owns what every engine
   would need: file numbers, open files, files removed while open.
3. **`beals try -- <command>`**: runs the command on a mounted overlay of the repository, shows the diff,
   asks, and writes the changes to the real files. With `-n` it only shows them.

## Engines

| | `sandfs-core` (chosen) | `vfs` plus wrappers |
|---|---|---|
| Links, executable bits, change list | built in | ours to add; a spike did it in about 30 dense lines |
| Times of written files | ours | ours |
| Backing | one author, small, MIT | long-lived, widely used; `beals` has it already |

To swap: implement `Engine`, return it from `engine` in `tests/engine.rs`, and pass those tests. They say
what a wrapper has to get right, such as links and bits that follow a moved folder.

The interface has no hard links: git and cargo do without, and `vfs` cannot have them.

## Where written files are kept

A build writes gigabytes, so memory is the exception. Files nobody wrote are read from the real folder and
never copied.

- What git ignores is always on disk, also while it is being written.
- The rest is in memory up to 1 MB a file and 64 MB together, then on disk. The second limit is for
  projects that do not ignore their build folder.
- Outside a git repository all of it is on disk.
- "On disk" is `/var/tmp`, as `/tmp` is memory on many Linux systems. A copy goes as soon as its file is
  replaced or removed.
- `beals try` names changed files over 1 MB without showing a diff, and copies them a piece at a time.

Only the ignore rules on disk when the command starts count here. Which files are left out of the changes
is asked of git afterwards, in the overlay.

## Rules of `beals try`

- What is approved is what is written: nothing can change the overlay after the unmount, not even a program
  that still runs in it.
- If a file it would write changed on disk since the command started, nothing is written. That includes
  `.git/index`, which a plain `git status` may rewrite.
- Files git ignores are left out and counted: build output made in the overlay names the overlay's path.
- A linked worktree or a submodule is refused: its git data is outside the folder, so a commit would be
  real.
- Changes are listed after the unmount, which waits up to 5 seconds for programs left running. Git's
  automatic maintenance is off in the overlay, so its background repacking is never caught halfway.
- Git's own files are written objects first, refs last. A write that fails halfway leaves the earlier ones.
- It is no sandbox. What a command does outside the project, or through a link that leads out of it, is
  real, and so is what it sends over the network.

## Left for later

- macOS (`fuser` with macFUSE, or NFS) and Windows (`winfsp_wrs`) mounts.
- `semver release` and `--dry-run` on this overlay, in place of the worktree rehearsal and the `vfs` one.
- Approving file by file, in a TUI.
- Permissions other than the executable bit, inside the overlay. The real file keeps its own.
