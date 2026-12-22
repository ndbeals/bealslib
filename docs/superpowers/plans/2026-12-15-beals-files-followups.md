# beals-files: follow-ups, shortcuts and deferred items

Written 2026-12-16 at the end of the beals-files session. Spec:
[the design](../specs/2026-12-15-beals-files-design.md). Plan: [the plan](2026-12-15-beals-files.md).

## Needs the owner

1. ~~**Cut the `v0.1.0` tag.**~~ Done; the newest tag is `v0.1.10`.
2. **Push `main`.** Several local commits are not on the remote (publish = false, CLAUDE.md,
   `mise run test` running the path-guard test). Watch the macOS job: it runs the path-guard test
   on macOS's own `awk` for the first time.
3. **Fresh clones need `mise run hooks` once.** Git does not copy hooks. CI's `paths` job is the
   backstop. Not decided: making it automatic (a mise hook or the beals template; neither checked).
4. ~~**Scan the commits other sessions added** on `symlink-fix` and `beals-config` (PR #4).~~ Done
   2026-12-17: every author email is a noreply address, and the only paths added are fixtures or marked `path-ok`.
5. **Old branches left alone:** `instance-daemon` (merged; local and remote) and
   `worktree-wt-12152159` belong to other sessions.
6. **A 700 MB build folder in the WSL home** (`beals-target`, outside the repo) is mine. Delete it
   when WSL runs are no longer needed.
7. **GitHub may serve the old, pre-rewrite commits by hash for a while.** Accepted. A purge needs
   GitHub Support.

## Publishing to crates.io

`publish = false` is set in `crates/beals-files/Cargo.toml`, with a comment. To publish: remove
it, add `description` (present), `repository` and `readme`, check the name `beals-files` is free,
run `cargo publish --dry-run`. The README's git-tag dependency line then changes too.

## Shortcuts and known limits in the code

- **Unix no-clobber move** uses `renameat2` (Linux) and `renameatx_np` (macOS) since 2026-12-22, and
  a hard link plus remove where those don't work. Only that fallback needs hard links (not FAT or
  exFAT), and if its remove fails, the caller gets an error although the file is in place.
- **Directory sync after a rename** ignores its own errors (the file is already in place). macOS
  relies on std's `sync_all` doing `F_FULLFSYNC`; no `libc` call.
- **Compare-then-rename race:** another program can change a file in that instant. Documented; no
  crate closes it.
- **Windows:** watching a folder whose path is over 260 characters fails (`notify` passes it on as it is); read-only files are refused first.
- **Mode on replace (Unix):** a replace always keeps the old file's mode, so a `private` replace
  does not tighten a hand-made `0644` file. Windows re-applies the private ACL. The spec says
  "keeps its mode", the plan said otherwise; I followed the spec.
- **Backups:** `BackupRules.files` entries must end in `.toml` (other files are backed up but never
  listed); `keep = 0` behaves as 1; `BackupFolder.valid` is a plain function pointer, so it cannot
  capture state.
- **Watcher:** it resolves links in the watched folders on every `refresh`, so macOS FSEvents paths
  match. That fix has no failing test of its own: the symptom only shows on macOS. The real-notify
  test uses 30 s timeouts and may flake on a slow macOS runner. Names are compared in lower case
  everywhere, which on a case-sensitive file system only causes extra hints. The app must call
  `refresh` after each hint (documented).
- **`TestFs`** always uses the app name `test`.
- **Apps not switched yet:** PCPanel-rs, lghub-rs and alt-tab still hold their own copies. That is a
  separate request. The golden tests prove the crate makes the names those apps expect.

## Path guard (`.githooks/`)

- It reads only added lines. A path that appears only in a merge-conflict resolution is not seen
  (`git log -p` shows no diff for merges).
- Done (`5145059`): an escaped UNC path inside a string literal (four backslashes) is matched.
- Done (`537185d`): the guard fails when git fails. Before, `mise run check-paths` passed without
  checking anything in a clone that has no `origin/main`.
- The user-name check runs only on the machine, never in CI.
- Files in `allow-paths` are never checked for new lines. `watch.rs`, `home.rs` and
  `crates/beals/tests/lock.rs` are off the list since `47b5a18` (single lines carry `path-ok`).
  `CLAUDE.md`, the guard's own test and beals-config test data are still on it.
- A scan of all old history still flags one old line in the instance-daemon plan (a fake home
  folder in a test description). Harmless, and not rescanned because the hooks look at new commits
  only.
- `core.hooksPath` is set in this clone's shared config, so every worktree of it is checked, other
  sessions' commits included.
- Tested with gawk (Windows, WSL) and the Ubuntu runner's awk. macOS's awk is untested until CI.

## History rewrite

- History was rewritten three times (emails to the noreply address, local paths to relative ones,
  a leftover `/mnt` mention). Every hash before the last rewrite is gone locally: reflogs were
  expired, the objects pruned, and the backup bundles deleted. There is no way back, by intent.
- The copyright and the `beals.lock` holder keep the name "Nathan Beals" by choice. Dependabot's
  squash commits carry GitHub's own addresses.

## Process shortcuts

- The final review (Fable) was not repeated after its fixes. The fixes were checked by tests and
  clippy instead, as the executing-plans process says.
- WSL runs used plain `cargo test` with the pinned toolchain on PATH and the compiler wrapper off:
  mise's shims and sccache fail inside WSL, and nextest is not installed there.
- [x] The Windows `windows` crate bump to 0.101 passed CI, but nobody read its release notes for
  behaviour changes in the Win32 calls. Read on 2026-12-17, with the 0.62.2 and 0.101.0 sources
  compared against every Win32 name bealslib imports: nothing breaks. The one point to watch is in
  [the beals-platform follow-ups](2026-12-15-beals-platform-followups.md) (PROPVARIANT).

## `watch_files` and `file_changes` (2026-12-22)

- Built and tested on Linux only. On Windows they were type-checked; macOS was not compiled.
- A write that keeps the size and the modified time isn't seen (two saves of one length within the file system's
  time step). Comparing contents would find it.
- A watch whose callback panics ends without a word, except that `file_changes` gives `None`. There is no
  `is_running`.
- `FAST` tests wait 600 ms of real time for "nothing is reported"; the 30 s and 10 s waits use a made-up clock.
