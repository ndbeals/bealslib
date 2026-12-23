# beals-files: design

2026-12-15. Status: approved 2026-12-15. Candidate #3 in [candidates.md](../../candidates.md).

## Intent

PCPanel-rs and lghub-rs each hold the same ~2,600 lines of code that keep a desktop app's config files safe: a save that never overwrites a file someone else changed, a watcher that notices hand edits, rolling backups, and an undo history. The two copies are already drifting, and every fix has to be made twice. alt-tab has a weaker version of the save (a fixed `.toml.tmp` name, so two saves collide).

`beals-files` is one crate in bealslib that holds one copy. The apps will switch to it later, as a separate request.

## Goals

- One crate, `crates/beals-files`, in the bealslib workspace.
- **Always on:** the `Fs` trait and `RealFs` (read, list, create folder, compare-and-swap replace, no-clobber create, delete, pause), `Replaced`, `is_temp_name`.
- **Optional features** (none on by default): `watch` (the config watcher), `backup` (rolling and kept backups), `history` (undo history), `testing` (the fault-injecting fake filesystem, `TestFs`; the apps keep it behind `cfg(test)` today, but a crate's users need it exported).
- Builds and passes its tests on Windows, Linux and macOS.
- Each app passes in what is app-specific. The crate holds no app names (see Parameters).
- MIT, in the public GitHub repo for bealslib itself (my call: the crate lives in this workspace, not a separate repo). Apps use it through a git dependency with a tag. Not published to crates.io.

## Non-goals

- The config store: the actor, the multi-file save with rollback, the secrets split, edit planning. It is tied to each app's devices and profiles (PCPanel-rs `transaction.rs`, `core.rs`), so it stays in the apps.
- TOML editing (candidate #5, `beals-config`).
- Changing PCPanel-rs, lghub-rs or alt-tab. Switching them is a separate, later request.
- Publishing to crates.io. Any CI beyond tests.

## Anti-goals

A port that works but quietly changes what is on disk. After an app switches, its existing backups must still be recognised and pruned, and its leftover temp files must still be recognised as temp files. The crate must therefore produce exactly the names the apps produce today when given the same parameters (see Done when).

## Approaches

| | Shape | Why / why not |
|---|---|---|
| **A (chosen)** | One crate; `watch`, `backup`, `history`, `testing` as features | One dependency and one template entry. An app that only wants safe saves does not build notify, tokio or jiff. |
| B | Four small crates | Cleaner boundaries, but four of everything to version, template and keep in step. |
| C | Also move the config store | Rejected: coupling is high (devices, panels, letter-case clashes) and the apps' copies differ heavily (PCPanel-rs `transaction.rs` 621 lines, lghub-rs 419). Extract the design later, not the code. |

## Where the code comes from

Both apps keep it in `crates/<app>-daemon/src/config/`: `fs.rs`, `win32.rs`, `test_fs.rs`, `watch.rs`, `backup.rs`, `history.rs`. A diff with app names normalised found:

| File | Difference | Resolution in the crate |
|---|---|---|
| `fs.rs`, `win32.rs`, `test_fs.rs` | None except test file names | Copy once. Take the temp-file suffix (`.pcpanel-tmp`, `.lghub-tmp`) from a parameter. |
| `watch.rs` | PCPanel-rs also watches `secrets.toml` in another folder; the sub-folder is `devices` vs `profiles` | The app passes a list of files and a list of folders whose files all matter. |
| `backup.rs` | PCPanel-rs refuses to back up `secrets.toml`; lghub-rs has adjustable `interval` and `keep`; `rolling` returns `bool` in PCPanel-rs and `()` in lghub-rs; name parsing validates with each app's own check (`serial_from_file_name`, `ProfileId`) | Never-back-up list is a parameter. Adjustable interval and keep, with the same defaults (10 minutes, 10). Return `bool` (it says whether a backup was made). The sub-folder name and the check on the rest of the name are parameters. |
| `history.rs` | Tied to each app's `Config` type | `History<T>`. Keep `configs()` public (lghub-rs makes it test-only). |

The apps' own tests for these files move with the code, with app-specific names made generic.

## Parameters the app supplies

- App name, for the temp suffix.
- For `watch`: files and folders to watch.
- For `backup`: where backups go, files never to back up, the folders that get their own name part, and the check for names inside them. Top-level files keep the stem as is.
- For `history`: nothing but the type.

Exact types are the builder's to design.

## Changes the port needs

The Windows code is the proven part. These are the new parts:

- **Private files on Unix:** mode `0600` for files and `0700` for folders, set when the crate creates them with `private` set. Windows keeps the user+SYSTEM ACL at creation. The apps' non-Windows branches exist but have never run. A file the user made by hand (say `0644`) is not made private by a later replace: replace keeps its mode (next point). Both rules are my call, and the Unix mode tests assert them.
- **Replace keeps the old file's permissions on Unix.** On Windows the new file inherits the folder's permissions. On Unix a new temp file gets default permissions, so a replace must copy the old file's mode.
- **Sync the folder after the rename** on Unix.
- **No-clobber rename:** Windows uses its own rename call. The apps' fallback elsewhere is hard link plus remove, which needs a file system that supports hard links. Using `renameat2` on Linux and `renamex_np` on macOS is allowed if the builder judges it worth it.
- **The user's Windows SID** (the apps call `<app>_ipc::user_sid()`): the crate carries its own small copy, so it does not depend on candidate #4.
- **Watcher on macOS:** notify uses FSEvents there. The code treats events only as hints and rescans every 30 seconds, which should hold, but is untested.

## Libraries

Chosen after a comparison by a Sonnet subagent (2026-12-12; facts not verified by compiling). We keep what the apps use: `notify` (9.0), `jiff` (1), `windows` (0.62; any newer release is a build-time choice), and `tokio` for the watcher. Not adopted, with reasons:

- No crate does compare-and-swap replace (`tempfile`, `atomicwrites`, `atomic-write-file`, `etag-write` do not). The existing code stays.
- `notify-debouncer-full`: the watcher's own quiet period and rescan already do the job, and it adds symlink and missing-folder handling we still write ourselves.
- `undo`, `undoredo`, `backstep`: the history is 150 lines of snapshot steps; `undo` is command-based.
- `windows-sys`: no gain over the `windows` crate the code already uses.
- `vfs`: cannot inject faults or model atomic rename. Keep `TestFs`. (Since 2026-12-23 `Fs` has the parts of it that keep every write whole, and the crate its own `MemoryFs` and `OverlayFs`.)

## Constraints

- Layout follows the `beals` `rust` template: Rust version from `rust-toolchain.toml`, lints, `mise run test` and `mise run lint`.
- The crate sits beside `crates/beals`. Another session is building `beals` now. My call: the build of `beals-files` starts after that work is merged, so the shared `Cargo.lock`, `mise.toml` and root config are not edited by two sessions at once.
- Tests carry over from the apps (the apps' own unit tests, including the ones using `TestFs`). Light process: no new test framework.

## Testing and CI

- CI runs `mise run test` on Windows, Linux and macOS, copied from `../claude-vscode-worktree`: `.github/workflows/test.yml`, `mise.ci.toml`, `.github/dependabot.yml`. Its `release.yml` and changelog setup are not needed for libraries. The user names and creates the GitHub repo first. My call: once it exists, the builder may push branches to run CI and iterate on it, and the user cuts tags. The CI files go in the repo root after `beals` is merged (or via the `rust` template, if the user adds them there).
- Each feature must build alone (`--no-default-features --features X`), so an app's choice of features cannot break.
- The watcher tests are the likeliest to flake on macOS runners; allow generous timeouts.
- Unix tests check the private file and folder modes, as the Windows test checks the ACL.

## Done when

- The crate builds and its tests pass on Windows, Linux and macOS in CI.
- Every feature builds alone.
- A test, configured with lghub-rs's parameters, produces the same temp file names and backup file names as lghub-rs's tests expect, and the same with PCPanel-rs's. This is what keeps existing backups recognised after an app switches.
- A short README shows how an app passes its parameters.

## Known limits

- Another program can change a file in the split second between the compare and the rename. The existing code documents the same limit; no crate closes it.
- macOS behaviour is covered only by CI, not by hand.
- On Windows, watching a folder whose path is over 260 characters fails (saving works since `b788c1a`), and rename and delete override read-only (the code refuses read-only files first).
- The no-clobber fallback needs hard-link support (not FAT or exFAT).

## Left to the builder

Module layout, error type, how to scope `unsafe` (the template denies `unsafe_code`; the Windows and rename code need an exception), the exact parameter types and names, whether `TestFs` can also fake Unix modes, `renameat2` / `renamex_np` versus the hard-link fallback, fsync details on macOS, the README text.
