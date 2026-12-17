# beals-files Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One crate, `crates/beals-files`, holding the config-file code that PCPanel-rs and lghub-rs each copy, working on Windows, Linux and macOS.

**Architecture:** Port lghub-rs's copy (the superset) file by file, replacing each app-specific name with a parameter. The safe-save core is always on; `watch`, `backup`, `history` and `testing` are optional features. Windows code is proven; the Unix parts are new and tested in WSL and in CI.

**Tech Stack:** Rust (toolchain from `rust-toolchain.toml`), `windows` 0.62, `notify` 9.0, `tokio`, `jiff` 1, `tracing`, dev: `tempfile`. Tests run with nextest.

**Spec:** `docs/superpowers/specs/2026-12-15-beals-files-design.md`

**Before starting (gate, not a task):** the `beals` session has merged its work, and the user has created the public GitHub repo. Source of the port: `../lghub-rs/crates/lghub-daemon/src/config/` (call it **L/**) and `../PCPanel-rs/crates/pcpanel-daemon/src/config/` (**P/**). Both are read-only.

## Global Constraints

- Builds and passes tests on Windows, Linux and macOS (CI matrix: windows-latest, ubuntu-latest, macos-latest).
- Features, none on by default: `watch`, `backup`, `history`, `testing`. Each must build alone: `cargo check -p beals-files --no-default-features --features X`.
- MIT. Public repo. Used by apps through a git tag. Not published to crates.io.
- Keep `notify` 9.0, `jiff` 1, `windows` 0.62, `tokio`. No `notify-debouncer-full`, `undo`, `vfs`, `windows-sys`.
- Defaults: backup interval 10 minutes, keep 10 rolling per file; watcher `QUIET` 300 ms, `LONGEST` 2 s, `RESCAN_EVERY` 30 s; history limit 100 steps.
- Private files on Unix: `0600` (files) and `0700` (folders), set at creation. A replace keeps the old file's mode.
- Names must match what the apps produce today: temp `.<file>.<pid>-<n>.<app>-tmp`; backup `<stem>-<YYYYMMDD>-<HHMMSS>[-<n>][.<label>].toml`.
- Layout follows `crates/beals` (workspace lints, edition, `mise run test` / `mise run lint`). `unsafe_code` is denied workspace-wide: allow it only in `platform/windows.rs` and `platform/unix.rs`.
- Plan calls not in the spec: the backup extension stays `.toml`; `tracing` is a dependency of `watch` and `backup`.

## Review Focus

1. Unix: replacing a hand-made `0644` file keeps `0644` (Task 2).
2. Unix: replacing a symlinked config file writes the target and leaves the link (Task 2).
3. Another app's temp files are not mistaken for ours: `is_temp_name(".a.toml.12-3.pcpanel-tmp", "lghub")` is false (Task 1).
4. Backups: the never-back-up list matches case-insensitively and inside folders, e.g. `"Secrets.TOML"` (Task 5).
5. Watcher: a config folder that does not exist at start, then appears, is noticed (`Interest::Hint` on its creation) (Task 6).

## File structure

```
crates/beals-files/
  Cargo.toml
  README.md                  how an app passes its parameters
  src/lib.rs                 module and feature gates, re-exports
  src/fs.rs                  Fs, Replaced, RealFs, TempFile, is_temp_name   (L/fs.rs)
  src/platform/mod.rs        picks windows.rs or unix.rs
  src/platform/windows.rs    ACL files/folders, no-clobber rename, user_sid (L/win32.rs)
  src/platform/unix.rs       modes, no-clobber rename, copy_mode, sync_dir
  src/testing.rs             TestFs, Op (feature testing)                   (L/test_fs.rs)
  src/history.rs             History<T>, Step<T> (feature history)          (L/history.rs)
  src/backup.rs              Backups, rules (feature backup)                (L/backup.rs, P/backup.rs)
  src/watch.rs               Watching, Places (feature watch)               (L/watch.rs, P/watch.rs)
.github/workflows/test.yml, mise.ci.toml, .github/dependabot.yml   (Task 7)
```

### Task 1: Core Fs on Windows

**Files:** Create `crates/beals-files/{Cargo.toml,src/lib.rs,src/fs.rs,src/platform/mod.rs,src/platform/windows.rs}`.

**Interfaces:**
- Produces (the trait is unchanged from L/fs.rs:19-76; `Fs` methods: `read`, `list`, `create_dir`, `replace`, `write_new`, `remove`, `pause`):
  - `pub enum Replaced { Done, Changed }`
  - `pub trait Fs: Send + 'static`
  - `pub struct RealFs { app: &'static str }` (`Debug, Clone, Copy`) with `pub const fn new(app: &'static str) -> RealFs`. Temp suffix is `.{app}-tmp`.
  - `pub fn is_temp_name(name: &str, app: &str) -> bool`
  - `pub(crate) fn platform::user_sid() -> io::Result<String>` (Windows): the current process token's SID string. Replaces `<app>_ipc::user_sid()`.

- [ ] **Step 1: Port the tests.** Copy the tests module of L/fs.rs (line 358 on) into `src/fs.rs`, using `RealFs::new("test")` and `tempfile`. Change `is_temp_name(x)` calls to `is_temp_name(x, "test")`. Add `is_temp_name_ignores_other_apps`: `is_temp_name(".a.toml.12-3.pcpanel-tmp", "lghub")` is `false`, and `is_temp_name(".a.toml.12-3.lghub-tmp", "lghub")` is `true`.
- [ ] **Step 2: Run** `cargo nextest run -p beals-files`. Expected: compile errors (nothing defined yet).
- [ ] **Step 3: Port the code.** Copy L/fs.rs and L/win32.rs; replace the `TEMP_SUFFIX` const with a value built from `self.app` (pass it through `write_over` and `TempFile::write`); add `user_sid` in `platform/windows.rs` (token SID via the `windows` crate) and use it in `private_sddl`. Make the `windows` dependency `cfg(windows)`-only.
- [ ] **Step 4: Run** `cargo nextest run -p beals-files` on Windows. Expected: all pass, including the DACL test (`private_files_and_folders_admit_only_the_user_and_system`).
- [ ] **Step 5: Commit** `feat(beals-files): safe replace and Fs trait (Windows)`.

### Task 2: Unix and macOS platform code

**Files:** Create `src/platform/unix.rs`; modify `src/platform/mod.rs`, `src/fs.rs`.

**Interfaces:**
- Consumes: Task 1's `Fs`, `RealFs`.
- Produces in `platform` (`pub(crate)`, same on both OSes): `create_private_file(&Path) -> io::Result<File>`, `create_private_dir(&Path) -> io::Result<()>`, `rename_no_replace(&Path, &Path) -> io::Result<()>`; Unix only: `copy_mode(from: &Path, to: &Path) -> io::Result<()>`, `sync_dir(&Path) -> io::Result<()>`.

- [ ] **Step 1: Write the failing tests** (`#[cfg(unix)]`, in `src/fs.rs` tests): `private_files_and_folders_are_0600_and_0700`; `replace_keeps_the_mode_of_a_hand_made_file` (create `0644`, replace, assert `0644`; and a `private: true` replace of a new file is `0600`); `replace_through_a_symlink_writes_the_target` (link stays a symlink, target has new bytes); `a_new_file_never_overwrites_one_that_has_appeared` and the read-only test, as in Task 1.
- [ ] **Step 2: Run** the tests on Linux (WSL, see below). Expected: the mode tests fail.
- [ ] **Step 3: Implement.** `unix.rs`: from the `#[cfg(not(windows))] mod platform` in L/fs.rs:327-352, plus `copy_mode` (set the temp file's permissions to the old file's before the rename, when one exists and `private` is false) and `sync_dir` (open the folder and `sync_all`; on macOS use `libc::fcntl(F_FULLFSYNC)` if `sync_all` is not enough, builder's judgement). `rename_no_replace`: keep hard link plus remove as the fallback; use `renameat2(RENAME_NOREPLACE)` on Linux and `renamex_np(RENAME_EXCL)` on macOS only if the fallback proves to fail on common file systems.
- [ ] **Step 4: Run** in WSL: `wsl -d Ubuntu-26.04 -- bash -lc "CARGO_TARGET_DIR=~/beals-target cargo nextest run -p beals-files"`. Expected: all pass. Tests use `tempfile` under `/tmp` (native ext4), which keeps mode bits honest; do not point them at a Windows drive mounted under `/mnt`. If Rust is not installed in WSL, run this step in CI after the push and say so.
- [ ] **Step 5: Commit** `feat(beals-files): Unix and macOS platform code`.

### Task 3: `testing` feature (TestFs)

**Files:** Create `src/testing.rs`; modify `src/lib.rs`, `Cargo.toml`.

**Interfaces:**
- Consumes: `Fs`, `RealFs`, `Replaced`.
- Produces (feature `testing`, from L/test_fs.rs, unchanged): `pub enum Op`, `pub struct TestFs`, `TestFs::new() -> TestFs` (wraps `RealFs::new("test")`), `fail`, `fail_with`, `before`, `pauses`; `impl Fs for TestFs`.

- [ ] **Step 1: Port** L/test_fs.rs; add one test that a `fail(op, path, 1)` for the `Op` variant that covers replace (L/test_fs.rs:12-19) makes the first `replace` return an error and the second succeed.
- [ ] **Step 2: Run** `cargo nextest run -p beals-files --features testing`. Expected: pass.
- [ ] **Step 3: Commit** `feat(beals-files): fault-injecting TestFs`.

### Task 4: `history` feature

**Files:** Create `src/history.rs`.

**Interfaces:**
- Produces (from L/history.rs, generic): `pub struct Step<T> { pub label: String, pub target: Option<String>, pub before: Arc<T>, pub after: Arc<T> }`; `pub struct History<T>` (`Default` without requiring `T: Default`) with the methods of L/history.rs:43-130 unchanged, `pub fn configs(&self) -> impl Iterator<Item = &T>` public.

- [ ] **Step 1: Write the tests** (`T = String`; the apps only cover history through their store tests): `push_then_undone_then_redone`; `record_merges_into_an_open_step_with_the_same_target` (keeps the first `before`, takes the new `after` and label); `push_closes_the_open_step`; `a_101st_step_drops_the_oldest` (100 kept); `debug_shows_the_label_only`.
- [ ] **Step 2: Port the code**, replace `Config` with `T`.
- [ ] **Step 3: Run** `cargo nextest run -p beals-files --features history`. Expected: pass.
- [ ] **Step 4: Commit** `feat(beals-files): undo history`.

### Task 5: `backup` feature

**Files:** Create `src/backup.rs`.

**Interfaces:**
- Consumes: `Fs`.
- Produces (rest as in L/backup.rs; `rolling`, `keep`, `list`, `path_of` and `BackupName` fields as at L/backup.rs:62-129 and 373-385, minus `BackupName::profile`):
  - `pub struct BackupFolder { pub name: String, pub valid: fn(&str) -> bool }` (`valid` gets the decoded file name without `.toml`)
  - `pub struct BackupRules { pub files: Vec<String>, pub folders: Vec<BackupFolder>, pub never: Vec<String> }` (`files`: top-level names such as `"settings.toml"`; `never`: file names, matched case-insensitively on the last path part)
  - `Backups::new(dir: PathBuf, rules: BackupRules) -> Backups`; `pub interval: Duration` (default 10 min); `pub keep: usize` (default 10)
  - `Backups::rolling(&mut self, fs: &impl Fs, file: &str, bytes: &[u8], now: SystemTime, force: bool) -> io::Result<bool>` (`true` if a backup was made)
  - `Backups::parse_name(&self, name: &str) -> Option<BackupName>` (was the free function `parse_name`; uses `rules`)

- [ ] **Step 1: Port the tests** from L/backup.rs (names made generic, using a `profiles` folder and `settings.toml`). Add the golden tests:
  - lghub rules (`folders: [profiles]`): `rolling` of `"profiles/f0e1d2c3b4a5.toml"` at 2026-11-30 14:25:01 UTC creates `profiles-f0e1d2c3b4a5-20261130-142501.toml`.
  - PCPanel rules (`folders: [devices]`, `never: ["secrets.toml"]`): `"devices/F0E1D2C3B4A5.toml"` creates `devices-F0E1D2C3B4A5-20261130-142501.toml`.
  - `never_list_is_case_insensitive`: `rolling(.., "Secrets.TOML", ..)` and `keep(.., "secrets.toml", ..)` are errors, and nothing is written.
- [ ] **Step 2: Run** `cargo nextest run -p beals-files --features backup`. Expected: compile errors, then failures.
- [ ] **Step 3: Port the code** from L/backup.rs; add `rules`; fold in P/backup.rs's `refuse_secrets` as the `never` check; make `parse_name` use `rules` instead of the hard-coded `"settings"` and `"profiles-"`. `rolling` returns `bool` as in P/backup.rs.
- [ ] **Step 4: Run** the Step 2 command. Expected: pass, on Windows and in WSL.
- [ ] **Step 5: Commit** `feat(beals-files): rolling and kept backups`.

### Task 6: `watch` feature

**Files:** Create `src/watch.rs`.

**Interfaces:**
- Consumes: `is_temp_name`.
- Produces: `pub struct Places { pub app: &'static str, pub files: Vec<PathBuf>, pub folders: Vec<PathBuf> }` (`files`: named files that matter, their parent folders are watched and link targets followed; `folders`: folders whose files all matter). `Watching::new(Places)`, `hints()`, `reset_due_at()`, `refresh(periodic, reset, now)`, and the pub items `QUIET`, `LONGEST`, `RESCAN_EVERY`, `Quiet`, `Hints` are as in L/watch.rs.

- [ ] **Step 1: Port the tests** (L/watch.rs:517 on) with `Places { app: "test", files: [cfg/settings.toml, data/secrets.toml], folders: [cfg/profiles] }`. This is PCPanel-rs's layout, the superset. Keep `only_the_config_files_are_listened_to` and its missing-folder cases (`plan(.., |dir| dir != profiles)` watches only `cfg`; a `Create(Folder)` event for `profiles` then gives `Interest::Hint`).
- [ ] **Step 2: Run** `cargo nextest run -p beals-files --features watch`. Expected: compile errors.
- [ ] **Step 3: Port the code**; replace `SETTINGS_FILE`, `PROFILES_DIR`, `secrets_file` and `devices_dir()` with the two lists; `link_targets` considers `files` and the entries of `folders`; use `is_temp_name(name, places.app)`.
- [ ] **Step 4: Run** the Step 2 command on all three OSes. Expected: pass. Use generous timeouts in any test that waits for a real notify event (macOS runners are slow).
- [ ] **Step 5: Commit** `feat(beals-files): config watcher`.

### Task 7: CI, README, feature matrix

**Files:** Create `.github/workflows/test.yml`, `mise.ci.toml`, `.github/dependabot.yml` (copy from `../claude-vscode-worktree/`; change nothing but what does not apply), `crates/beals-files/README.md`; modify `mise.toml` only if `mise run test` lacks a feature run.

- [ ] **Step 1: Copy** the three CI files. Skip `release.yml`, `cliff.toml` and the changelog.
- [ ] **Step 2: Write the README:** what each feature gives, and one code example per parameter set (`RealFs::new`, `Places`, `BackupRules`, `History<T>`).
- [ ] **Step 3: Make `mise run test` cover every feature:** `cargo nextest run -p beals-files --all-features`, plus `cargo check -p beals-files --no-default-features --features X` for each of the four.
- [ ] **Step 4: Push a branch** (if the repo exists) and check all three CI jobs go green. Expected: green on windows, ubuntu and macos. Fix what fails.
- [ ] **Step 5: Commit** `ci: test on Windows, Linux and macOS`. The user cuts the tag (`v0.1.0`).

## Self-review

- Spec coverage: always-on core (T1, T2), `testing` (T3), `history` (T4), `backup` with never-list and parameters (T5), `watch` with files and folders (T6), CI on three OSes, README, each feature alone (T7), names match the apps (T5 golden tests, T1 temp names), Unix modes and mode preservation (T2). Not covered: nothing. Switching the apps is out of scope, as in the spec.
