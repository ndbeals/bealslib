# beals-instance and beals-daemon Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Two crates, `crates/beals-instance` and `crates/beals-daemon`, holding the instance, lock, daemon-lifecycle and shutdown code that PCPanel-rs and lghub-rs each copy, working on Windows, Linux and macOS. Plus one change to `beals-files` (file owner under root).

**Architecture:** Port lghub-rs's copy (the superset) and replace each app-specific name with a parameter. `beals-instance` has no tokio: app parameters (`App`), base folders, `Paths`, the config-folder guard, the file lock and the user identity, including "act for the invoking user" under root on Unix. `beals-daemon` builds on it:
- client side: find, start, stop and force-stop the daemon, through a `Daemon` trait the app implements
- daemon side: `Shutdown<R>`, OS signals, and the `stop_plan!` macro, whose timing is checked at compile time

The Windows code is proven. Unix, the macro and the root mode are new.

**Tech Stack:**
- Rust (toolchain from `rust-toolchain.toml`, 1.100.1)
- `directories` 6, `windows` 0.62
- `rustix` 1 (Unix), `libc` 0.2 (Unix user lookup), `libproc` 0.15 (macOS)
- `tokio`, `tokio-util` 0.7, `tracing`
- dev: `tempfile`, `trybuild`
- tests run with nextest

**Spec:** `docs/superpowers/specs/2026-12-15-beals-instance-daemon-design.md`

**Before starting (gate, not a task):**
- beals-files is merged on `main` (it is: `crates/beals-files`, CI in `.github/workflows/test.yml`). Work in a worktree.
- Read-only sources for the port:
  - **L/** = `../lghub-rs/crates/lghub-ipc/src/`
  - **P/** = `../PCPanel-rs/crates/pcpanel-ipc/src/`
  - **PD/** = `../PCPanel-rs/crates/pcpanel-daemon/` (`src/shutdown.rs`, `src/main.rs:74-90,675-775`, `tests/lifecycle.rs`)
- **Linux runs** use WSL, as in the beals-files plan: `wsl -d Ubuntu-26.04 -- bash -lc "CARGO_TARGET_DIR=~/beals-target cargo nextest run -p <crate>"`. If WSL has no Rust, run in CI and say so. **macOS runs only in CI.**

## Global Constraints

- Builds and passes tests on Windows, Linux and macOS (CI matrix: windows-latest, ubuntu-latest, macos-latest).
- MIT. Public repo. Used by apps through a git tag. Not published to crates.io.
- No app names in either crate. Every app-specific value is a parameter.
- **Windows names must match the apps today**, given the same parameters:
  - config `%APPDATA%\<name>\config`
  - default instance dir `%LOCALAPPDATA%\<name>\data`, other instances `...\data\instances\<instance>`
  - lock `<stem>.lock`, PID `<stem>.pid`
  - endpoint `<prefix>-<SID>-<instance>`
  - env vars `<PREFIX>_INSTANCE`, `<PREFIX>_CONFIG_DIR`
- Instance names: 1 to 32 characters of `[a-z0-9-]`. The default instance is named `default`.
- Defaults:
  - start timeout 5 s, stop timeout 10 s, tray wait 3 s
  - lock retry against probes 250 ms
  - force-stop verify window 1 s, force-stop wait 5 s
  - `EXIT_ALREADY_RUNNING` = 3
  - `LOGOFF_LIMIT` = 4.5 s (the same on every OS)
- macOS layouts:
  - XDG (default): `~/.config/<name>` and `~/.local/share/<name>`
  - Native (opt-in): `~/Library/Application Support/<name>/` and `.../<name>/data/`
- Linux is XDG: `XDG_CONFIG_HOME`/`XDG_DATA_HOME` when set and absolute, else `~/.config`, `~/.local/share`.
- **"Act for the invoking user":**
  - Unix only, opt-in, and only at effective uid 0.
  - The user is an explicit uid, else `SUDO_UID`, else `PKEXEC_UID`. With none of them it is refused.
  - Root's `XDG_*` variables are ignored in this mode.
- **Elevated = Windows token elevation, or effective uid 0.** An elevated process ignores exe-path variables, and for the daemon also `PATH`.
- `unsafe_code` is denied workspace-wide. It is allowed only in `src/platform/windows.rs` and `src/platform/unix.rs` of each crate (`#![allow(unsafe_code)]` plus a `// SAFETY:` comment per block).
- Each crate's `Cargo.toml` has `[lints] workspace = true` and uses `*.workspace = true`. Shared dependencies go in the root `[workspace.dependencies]`.
- **Tests:**
  - Tests that need `sudo` are named `live_*` and marked `#[ignore]`. They run only when `BEALS_SUDO_TESTS=1`, which only CI sets. Agents never set it.
  - Run one cargo command at a time. While working, run only the crate you touch: `mise exec -- cargo nextest run -p <crate> <filter>`.

## Review Focus

1. A normal client probes a lock file it cannot write (a root daemon's `0644` file, or read-only): the probe must still report `Held`. Test in Task 3.
2. After an upgrade replaced the daemon exe on Linux, `/proc/<pid>/exe` ends in ` (deleted)`. `force_stop` must still recognise the process. Test in Task 7.
3. Two clients start the daemon at once. The loser exits with code 3, and its client must keep connecting and succeed, not report an error. Test in Task 6.
4. An elevated client with `<APP>D_PATH` set: the start error must name the ignored variable and say why. Test in Task 5.
5. `sudo app status` where root's environment has `XDG_CONFIG_HOME=/root/.config`: in "act for user" mode the folders must come from the user's home, not root's variables. Test in Task 4.

---

## File structure

```
crates/beals-instance/
  Cargo.toml, README.md
  src/lib.rs            re-exports
  src/app.rs            App, MacLayout, ActFor                              (new)
  src/instance.rs       Instance, InvalidInstance                           (L/instance.rs:1-60)
  src/dirs.rs           Bases, base_folders (pure) + the real lookup         (new; L/instance.rs:113-140)
  src/home.rs           Home: the resolved app + account; Paths             (L/instance.rs:86-140)
  src/config_dir.rs     ConfigDir, ConfigDirError, choose_config_dir         (L/instance.rs:149-330)
  src/lock.rs           InstanceLock, LockError, LockState, acquire, probe   (L/lock.rs)
  src/platform/mod.rs   picks windows.rs or unix.rs
  src/platform/windows.rs  user SID (copy of beals-files'), is_elevated, test-only dacl_of
  src/platform/unix.rs  uid/euid, user lookup (getpwuid_r), chown
crates/beals-daemon/
  Cargo.toml, README.md
  src/lib.rs
  src/exe.rs            find_exe, daemon_exe, is_elevated re-export          (L/lifecycle.rs:39-90)
  src/spawn.rs          daemon_command, spawn_detached, Started, start_via_task (L/lifecycle.rs:109-150,160-179)
  src/client.rs         Daemon, Connect, connect_or_start, compat, stop_daemon, wait_stopped (L/lifecycle.rs:151-320)
  src/force.rs          force_stop, is_daemon_process                        (L/lifecycle.rs:321-383)
  src/platform/{mod,windows,unix}.rs  process proof and kill per OS; setsid  (L/win32.rs:84-243)
  src/shutdown.rs       Shutdown<R>, on_os_signals                           (PD/src/shutdown.rs)
  src/plan/mod.rs       stop_plan!, Plan, Report, Outcome, ms, secs, LOGOFF_LIMIT
  src/plan/check.rs     const fn check (longest chain, cycles, duplicates, message)
  src/bin/beals-test-daemon.rs   test daemon (feature test-daemon)
  tests/lifecycle.rs    end-to-end with the test daemon
  tests/plan_fail.rs + tests/plan_fail/*.rs   trybuild compile-fail cases
crates/beals-files/src/fs.rs, src/platform/unix.rs   owner rule (Task 10)
.github/workflows/test.yml   sudo step (Task 11)
```

### Task 1: beals-instance: App, Instance, base folders, Paths

**Files:**
- Create `crates/beals-instance/{Cargo.toml,src/lib.rs,src/app.rs,src/instance.rs,src/dirs.rs,src/home.rs,src/platform/{mod,windows,unix}.rs}`.
- Modify root `Cargo.toml`: `[workspace.dependencies]` gets `directories = "6"`, `rustix = "1"`, `libc = "0.2"`.

**Interfaces:**
- Produces:
  - `pub struct App { pub name: &'static str, pub endpoint_prefix: &'static str, pub env_prefix: &'static str, pub protected: &'static [&'static str], pub mac_layout: MacLayout, pub act_for: ActFor }`
  - `App::new(name, endpoint_prefix, env_prefix) -> App`: the other fields default to `&[]`, `MacLayout::Xdg` and `ActFor::Me`.
  - `pub enum MacLayout { Xdg, Native }`
  - `pub enum ActFor { Me, Invoker, Uid(u32) }`: `Invoker` reads `SUDO_UID`, then `PKEXEC_UID`; Task 4 implements both.
  - `pub struct Instance` with `new(&str) -> Result<Instance, InvalidInstance>`, `default_instance()`, `from_env(app: &App)`, `is_default()`, `name()`.
  - `pub(crate) struct Bases { pub config: PathBuf, pub data: PathBuf }`
  - `pub(crate) enum Os { Windows { roaming: PathBuf, local: PathBuf }, Linux, Mac(MacLayout) }`
  - `pub(crate) fn base_folders(os: &Os, home: &Path, env: impl Fn(&str) -> Option<OsString>, name: &str) -> Bases`: pure, so every layout is tested on every OS.
  - `pub struct Home`, built with `Home::new(app: App) -> io::Result<Home>`. It resolves the account and `Bases` once. Methods:
    - `app()`
    - `paths(&self, &Instance) -> io::Result<Paths>`: creates `instance_dir`
    - `config_base(&self) -> &Path`
  - `pub struct Paths { pub instance_dir: PathBuf, pub log_dir: PathBuf, owner: Option<Owner> }`, with `Paths::for_dir(PathBuf) -> Paths` for tests and `Paths::hand_over(&self, &Path) -> io::Result<()>` (a no-op until Task 4).

- [ ] **Step 1: Port the tests.**
  - Copy the `Instance` tests from L/instance.rs. Pass an `App` with `env_prefix: "TEST"` to `from_env`.
  - Add `base_folders` tests:
    - Windows with `roaming=R`, `local=L`, name `lghub-rs` gives `R/lghub-rs/config` and `L/lghub-rs/data`.
    - Linux with no variables gives `H/.config/lghub-rs` and `H/.local/share/lghub-rs`.
    - Linux with `XDG_CONFIG_HOME=/x` gives `/x/lghub-rs`. A relative `XDG_CONFIG_HOME=x` is ignored.
    - Mac XDG is the same as Linux.
    - Mac Native gives `H/Library/Application Support/lghub-rs` and `.../lghub-rs/data`.
  - Add the golden test `windows_folders_match_directories` (`#[cfg(windows)]`): for `pcpanel-rs` and `lghub-rs`, `Home::new` gives the same config and data folders as `directories::ProjectDirs::from("", "", name)` `.config_dir()` and `.data_local_dir()`.
  - Add `paths_for_a_named_instance`: `<data>/instances/test-1`, `log_dir = <instance_dir>/logs`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-instance`. Expected: compile errors.
- [ ] **Step 3: Implement.**
  - On Windows, the real lookup takes `roaming` and `local` from `directories::BaseDirs` (`config_dir`, `data_local_dir`).
  - On Unix, `home` comes from `directories::BaseDirs::home_dir` until Task 4 replaces it for `ActFor`.
  - Copy beals-files' `user_sid` (`crates/beals-files/src/platform/windows.rs:51-106`) into `platform/windows.rs`.
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals-instance): app parameters, instances, folders`.

### Task 2: beals-instance: config-folder guard

**Files:** Create `src/config_dir.rs`.

**Interfaces:**
- Consumes: `Home`, `Paths`, `Instance`, `App::protected`.
- Produces:
  - `pub struct ConfigDir { pub path: PathBuf, pub custom: bool }`
  - `pub enum ConfigDirError { NoHome, ProtectedDir(PathBuf), Io(io::Error) }`
  - `Home::config_dir(&self, &Instance, &Paths, flag: Option<&Path>) -> Result<ConfigDir, ConfigDirError>`
  - `fn choose_config_dir(instance, instance_dir, default_dir, env, flag, protected: &[&str])`, private and pure, as in L/instance.rs:202.
  - With `MacLayout::Native`, `Home::new` returns `InvalidInput` if `protected` contains `data`, case-insensitively.

- [ ] **Step 1: Port the tests** from L/instance.rs (the `choose_config_dir` cases, symlinks, `..`, letter case, missing last parts). Use `protected: &["profiles"]` and also `&["devices"]`. Add `native_mac_layout_refuses_a_protected_folder_named_data`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-instance config_dir`. Expected: compile errors.
- [ ] **Step 3: Port the code.** Replace the `DEVICES` const with the `protected` list: every listed sub-folder of both real folders is protected. `<PREFIX>_CONFIG_DIR` comes from `App::env_prefix`, and is ignored when acting for another user (Task 4 wires that).
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals-instance): config folder choice and guard`.

### Task 3: beals-instance: lock

**Files:** Create `src/lock.rs`; modify `src/platform/windows.rs` (add test-only `dacl_of`).

**Interfaces:**
- Consumes: `Paths` (`instance_dir`, `hand_over`).
- Produces:
  - `pub struct InstanceLock`: removes the PID file and unlocks on drop.
  - `pub enum LockError { AlreadyRunning { pid: Option<u32> }, Io(io::Error) }`
  - `pub enum LockState { Free, Held { pid: Option<u32> } }`
  - `pub fn acquire(paths: &Paths, stem: &str) -> Result<InstanceLock, LockError>`
  - `pub fn probe(paths: &Paths, stem: &str) -> io::Result<LockState>`
  - `pub fn read_pid(paths: &Paths, stem: &str) -> Option<u32>`
  - `pub fn lock_file(paths: &Paths, stem: &str) -> PathBuf` and `pid_file(..)`: `<instance_dir>/<stem>.lock` and `.pid`.

- [ ] **Step 1: Port the tests.**
  - Port the 10 tests of L/lock.rs, with stems `appd`, `app-tray` and `app-gui` in place of the three `acquire_*` functions. PCPanel-rs's `acquire_within` 30 s variant is a private `acquire_with_retry`.
  - Add `probe_works_on_a_lock_file_it_cannot_write`:
    - Take the lock, then make `<stem>.lock` read-only (`set_readonly(true)` on Windows; mode `0444` on Unix).
    - `probe` returns `Held { pid: Some(_) }`.
    - Restore the permission before the temp dir is dropped.
  - Add `#[cfg(windows)] lock_file_grants_the_user_read_and_write`: after `acquire` in a temp dir under `%TEMP%`, `dacl_of(lock_file)` has an allow ACE for `user_sid()` whose rights are `FA`, or include both `FR` and `FW`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-instance lock`. Expected: compile errors.
- [ ] **Step 3: Port the code** from L/lock.rs:
  - `probe` opens the lock file with `read(true)` only, without `create`. A missing file is `Free`.
  - `acquire` keeps read, write and create, and calls `paths.hand_over` on both files after writing the PID.
  - Copy `dacl_of` from `crates/beals-files/src/platform/windows.rs:258-283`.
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals-instance): single-instance lock with PID and probe`.

### Task 4: beals-instance: identity, endpoint name, act for the invoking user

**Files:** Modify `src/home.rs`, `src/app.rs`, `src/platform/unix.rs`, `src/platform/windows.rs`.

**Interfaces:**
- Produces:
  - `pub struct Owner { pub uid: u32, pub gid: u32 }` (Unix)
  - `Home::owner(&self) -> Option<(u32, u32)>`: `Some` only when acting for another user. Apps pass it to `RealFs::with_owner` in Task 10. It is `None` on Windows.
  - `Home::user_id(&self) -> &str`: the SID on Windows; the acting user's uid as decimal on Unix.
  - `Home::endpoint_name(&self, &Instance) -> String`: `<endpoint_prefix>-<user_id>-<instance>`.
  - `pub fn user_sid() -> io::Result<String>` (Windows only).
  - `pub fn is_elevated() -> bool`: token elevation from L/win32.rs:85-110; `geteuid() == 0` on Unix.
  - `pub(crate) fn account(act_for: ActFor, euid: u32, env: impl Fn(&str) -> Option<OsString>, lookup: impl Fn(u32) -> io::Result<(PathBuf, u32)>) -> io::Result<Account>`: pure, for tests. `lookup` returns home and primary gid.
  - `Account { uid, gid, home, other: bool }`

- [ ] **Step 1: Write the tests** (pure `account`, any OS):
  - `me_is_the_current_user`.
  - `invoker_uses_sudo_uid_then_pkexec_uid` (euid 0, `SUDO_UID=1000` gives uid 1000; with only `PKEXEC_UID=1001`, uid 1001).
  - `explicit_uid_wins`.
  - `invoker_without_a_user_is_refused` (euid 0, no variables: error with kind `PermissionDenied`).
  - `not_root_ignores_act_for` (euid 1000 with `ActFor::Invoker` and `SUDO_UID=0`: acts as 1000, `other == false`).
  - `acting_for_a_user_ignores_roots_xdg_variables`: `XDG_CONFIG_HOME=/root/.config`, euid 0, `SUDO_UID=1000`, home `/home/u`, giving config `/home/u/.config/<name>`.
  - `endpoint_name_shape`: `lghub-<id>-default`.
  - `#[cfg(windows)] endpoint_matches_lghub`: `lghub-<user_sid()>-default`.
  - `#[cfg(unix)] hand_over_is_a_noop_for_me`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-instance`. Expected: failures.
- [ ] **Step 3: Implement.**
  - `platform/unix.rs`: `lookup` uses `libc::getpwuid_r` (retry with a bigger buffer on `ERANGE`); `chown(path, owner)` uses `rustix::fs::chown`.
  - `Home::new`:
    - On Unix, it calls `account` with the real `geteuid` and environment.
    - When `other`, `base_folders` gets an `env` that returns `None` for `XDG_*` and the user's home, and `Paths::owner` is set.
    - `hand_over` changes the owner when `owner` is `Some`.
    - `Home::paths` hands over every folder it creates.
    - `config_dir` ignores `<PREFIX>_CONFIG_DIR` when `other`.
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. Expected: pass.
- [ ] **Step 5: Write the README** (`crates/beals-instance/README.md`): one `App` for each of PCPanel-rs and lghub-rs, `Home::new`, `paths`, `config_dir`, `acquire` and `probe`, and `ActFor` with the udev-rule advice.
- [ ] **Step 6: Commit** `feat(beals-instance): user identity, endpoint name, act for the invoking user`.

### Task 5: beals-daemon: finding and spawning

**Files:**
- Create `crates/beals-daemon/{Cargo.toml,src/lib.rs,src/exe.rs,src/spawn.rs,src/platform/{mod,windows,unix}.rs}`.
- Root `Cargo.toml`: add `tokio-util = "0.7"`, `libproc = "0.15"`, `trybuild = "1"`.

**Interfaces:**
- Consumes: `beals_instance::{Home, Instance, is_elevated}`.
- Produces:
  - `pub fn find_exe(env_var: &str, name: &str) -> Option<PathBuf>`: as at L/lifecycle.rs:47-70. `name` is the base name; `.exe` is added on Windows.
  - `pub struct ExeSpec { pub name: &'static str, pub env_var: &'static str }`
  - `pub fn daemon_exe(spec: &ExeSpec, explicit: Option<&Path>) -> Result<PathBuf, ExeError>`. Order: explicit, then the env var, then next to the current exe, then the bare name on `PATH`. When elevated, the env var and `PATH` are skipped.
  - `pub enum ExeError { NotFound { tried: Vec<PathBuf> }, IgnoredWhileElevated { var: &'static str } }`. Its `Display` reads exactly: `{var} ignored because this process is elevated; put the daemon next to the client or pass an explicit path`.
  - `pub fn daemon_command(instance: &Instance, exe: &Path) -> std::process::Command`: `--instance <name>`, stdio null, working directory set to the exe's folder or else the temp dir.
  - `pub fn spawn_detached(cmd: &mut Command) -> io::Result<Child>`:
    - Windows: `DETACHED_PROCESS|CREATE_NEW_PROCESS_GROUP|CREATE_BREAKAWAY_FROM_JOB`, retried without breakaway on `PermissionDenied`.
    - Unix: `setsid` in `pre_exec`, in `platform/unix.rs`.
  - `pub enum Started { Child(Child), Elsewhere }`
  - `#[cfg(windows)] pub fn start_via_task(task: &str) -> io::Result<Started>`: `schtasks /run /tn <task>` with `CREATE_NO_WINDOW`. A non-zero exit is an error naming the status. It returns `Elsewhere`.

- [ ] **Step 1: Port the tests** from L/lifecycle.rs (`find_exe_from`, and `daemon_command` always passing `--instance`). Add:
  - `elevated_daemon_lookup_skips_the_variable_and_path`, via a pure `daemon_exe_from(explicit, env_value, elevated, exe_dir, path_lookup)`.
  - `elevated_with_the_variable_set_names_it_in_the_error`: `IgnoredWhileElevated { var: "APPD_PATH" }`, whose `to_string()` contains `APPD_PATH ignored because this process is elevated`.
  - `explicit_path_wins_even_when_elevated`.
  - `spawn_detached_child_survives_and_is_in_its_own_session` (Unix: the child's `getsid` equals its pid). It uses `sleep 5` as the program and kills it after.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-daemon`. Expected: compile errors.
- [ ] **Step 3: Port the code.** The `windows` features follow L/win32.rs. `rustix` features: `process`, `fs`, `param`.
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals-daemon): find and spawn the daemon`.

### Task 6: beals-daemon: Daemon trait, connect_or_start, stop, test daemon

**Files:**
- Create `src/client.rs`, `src/bin/beals-test-daemon.rs`, `tests/lifecycle.rs`.
- `Cargo.toml`: feature `test-daemon = ["dep:beals-files"]`, with `[[bin]] name = "beals-test-daemon" required-features = ["test-daemon"]`.

**Interfaces:**
- Consumes: Task 5's items, and `beals_instance::{Home, Paths, lock}`.
- Produces:
  - The `Daemon` trait (`async fn` in trait; no `Send` bound required):

```rust
pub trait Daemon {
    type Client;
    type Error: std::error::Error + Send + Sync + 'static;
    async fn connect(&self, instance: &Instance) -> Result<Self::Client, Connect<Self::Error>>;
    async fn protocol(&self, client: &Self::Client) -> Result<String, Self::Error>;
    async fn shutdown(&self, client: &Self::Client) -> Result<(), Self::Error>;
}
pub enum Connect<E> { NotRunning, Failed(E) }
```

  - `pub struct StartOptions<'a>`: `exe: ExeSpec`, `explicit_exe: Option<PathBuf>`, `lock_stem: &'static str`, `timeout: Duration` (default `DEFAULT_START_TIMEOUT` = 5 s), `hook: Option<&'a dyn Fn(Command) -> io::Result<Started>>`. With no hook, `spawn_detached` is used.
  - `pub async fn connect_or_start<D: Daemon>(d: &D, home: &Home, instance: &Instance, opts: &StartOptions<'_>) -> Result<D::Client, StartError<D::Error>>`. The backoff and the early-exit check are as at L/lifecycle.rs:151-212. Exit code 3 means keep connecting until the timeout.
  - `pub enum StartError<E> { Exe(ExeError), Spawn(io::Error), Timeout { log_dir: PathBuf }, Exited { code: Option<i32>, log_dir: PathBuf }, Connect(E) }`
  - `pub fn protocol_compatible(ours: &str, theirs: &str) -> bool`: semver; a 0.x minor change is breaking (from L/types.rs:18-36).
  - `pub async fn ensure_compatible<D: Daemon>(d, client, ours: &str) -> Result<String, CompatError<D::Error>>`
  - `pub struct StopOptions { pub lock_stem: &'static str, pub timeout: Duration /* 10 s */, pub tray: Option<(&'static str, Duration)> /* stem, 3 s */ }`
  - `pub async fn stop_daemon<D: Daemon>(d, home, instance, opts: &StopOptions) -> Result<StopOutcome, StopError<D::Error>>`
  - `pub enum StopOutcome { Stopped, StoppedTrayOpen, NotRunning }`
  - `pub async fn wait_stopped(paths: &Paths, lock_stem: &str, limit: Duration) -> Result<(), StopError<Infallible>>`
  - `pub const EXIT_ALREADY_RUNNING: i32 = 3`, `DEFAULT_STOP_TIMEOUT`, `DEFAULT_TRAY_WAIT`
  - **Test daemon** (`beals-test-daemon --instance <name> [--exit-after-lock <ms>] [--act-for-invoker]`):
    - It takes the lock (stem `beals-test-daemon`), exiting 3 if held.
    - It binds `127.0.0.1:0` and writes the port to `<instance_dir>/beals-test-daemon.port`.
    - It answers the line `protocol` with `0.1.0`. On `shutdown` it replies `ok`, drops the lock and exits 0.
    - With `--act-for-invoker`, `App::act_for = ActFor::Invoker`, and it saves `<config>/saved.toml` through `RealFs::new("test")` plus `with_owner(home.owner())` (Task 10).
    - `TestDaemon` in `tests/lifecycle.rs` implements `Daemon` over that port file. A missing file or a refused connection is `NotRunning`.

- [ ] **Step 1: Write the tests** in `tests/lifecycle.rs`. Each test uses a fresh instance `t-<random>`, an explicit exe from `env!("CARGO_BIN_EXE_beals-test-daemon")`, and removes its instance dir at the end.
  - `connect_or_start_starts_then_reuses`
  - `a_lost_start_race_still_connects`: two `connect_or_start` at once both succeed, one process remains, and `probe` is `Held`.
  - `early_exit_is_reported_with_its_code` (`--exit-after-lock 0`: `Exited { code: Some(0) }`)
  - `stop_daemon_stops_and_frees_the_lock`
  - `stop_when_not_running_is_not_running`
  - `wait_stopped_returns_once_the_daemon_has_exited` (ported from PD/tests/lifecycle.rs)
  - `a_hook_returning_elsewhere_is_waited_on`: the hook spawns itself and returns `Elsewhere`.
  - `protocol_compatible` table: `0.1.0` vs `0.1.5` true, `0.1.0` vs `0.2.0` false, `1.2.0` vs `1.9.0` true, `1.0.0` vs `2.0.0` false.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-daemon --features test-daemon --test lifecycle`. Expected: compile errors.
- [ ] **Step 3: Implement** from L/lifecycle.rs, generic over `Daemon`. lghub-rs's schtasks branch is gone (apps use `hook` with `start_via_task`), and so is PCPanel-rs's `pass_trace` (also the hook).
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. Expected: pass.
- [ ] **Step 5: Commit** `feat(beals-daemon): connect-or-start and stop through a Daemon trait`.

### Task 7: beals-daemon: force_stop on Windows, Linux and macOS

**Files:** Create `src/force.rs`; modify `src/platform/{windows,unix}.rs`.

**Interfaces:**
- Consumes: `lock::{probe, read_pid, pid_file}`, `ExeSpec`.
- Produces:
  - `pub fn force_stop(paths: &Paths, lock_stem: &str, exe: &ExeSpec) -> Result<StopOutcome, StopError<Infallible>>`
  - `StopError` gains `UnknownPid` and `UnverifiedPid { pid: u32 }`.
  - `fn is_daemon_process(image: &Path, exe_name: &str, started: SystemTime, pid_written: SystemTime) -> bool`: pure. The file name matches case-insensitively, a trailing ` (deleted)` is stripped, and `started <= pid_written`.
  - `platform::Proof` has `fn open(pid) -> io::Result<Proof>`, `fn image() -> io::Result<PathBuf>`, `fn started() -> io::Result<SystemTime>` and `fn kill(self) -> io::Result<()>`:
    - **Windows:** a process handle, as in L/win32.rs (pinned until it is killed).
    - **Linux:** `rustix::process::pidfd_open` first, then read `/proc/<pid>/exe` and the start time (field 22 of `/proc/<pid>/stat` divided by clock ticks, plus `btime` from `/proc/stat`), then `pidfd_send_signal(SIGKILL)`.
    - **macOS:** `libproc` `pidpath` and `BSDInfo` (`pbi_start_tvsec`, `pbi_start_tvusec`), then `kill(SIGKILL)`.

- [ ] **Step 1: Write the tests:**
  - Port `is_daemon_process` from L/lifecycle.rs. Add `a_replaced_exe_still_matches` (`/usr/bin/appd (deleted)` matches `appd`) and `a_process_started_after_the_pid_file_is_refused`.
  - In `tests/lifecycle.rs`:
    - `force_stop_kills_the_verified_daemon`: start the test daemon, `force_stop` gives `Stopped`, and `probe` is `Free` within 5 s.
    - `force_stop_refuses_a_pid_that_is_not_the_daemon`: hold the lock from the test, write a `sleep 30` child's PID into the PID file, expect `UnverifiedPid`, and the child is still alive.
    - `force_stop_when_free_is_not_running`.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-daemon --features test-daemon force`. Expected: failures.
- [ ] **Step 3: Implement** per the Interfaces. The verify loop and the 1 s / 5 s timeouts are as at L/lifecycle.rs:348-383.
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. macOS runs in CI (Task 11).
- [ ] **Step 5: Commit** `feat(beals-daemon): force_stop with proof on every OS`.

### Task 8: beals-daemon: Shutdown<R> and OS signals

**Files:** Create `src/shutdown.rs`.

**Interfaces:**
- Produces:
  - `pub struct Shutdown<R>` (`Clone`, `Default`) wrapping `CancellationToken` and `Arc<OnceLock<R>>`:
    - `request(&self, reason: R)`: the first reason wins, and the token is cancelled.
    - `token(&self) -> &CancellationToken`
    - `reason(&self) -> Option<R>` (where `R: Clone`)
  - `pub fn on_os_signals<R: Clone + Send + Sync + 'static>(s: &Shutdown<R>, reason: R) -> tokio::task::JoinHandle<()>`:
    - Unix: Ctrl+C and SIGTERM.
    - Windows: `ctrl_c`, `ctrl_close`, `ctrl_logoff` and `ctrl_shutdown`.

- [ ] **Step 1: Port** `the_first_reason_wins_and_cancels` from PD/src/shutdown.rs, with `R = &'static str` and `reason()` `None` before any request. Add `#[cfg(unix)] sigterm_requests_shutdown`: spawn `on_os_signals`, raise `SIGTERM` on our own process with `rustix::process::kill_process`, and the token is cancelled within 2 s.
- [ ] **Step 2: Run, implement, run.** `mise exec -- cargo nextest run -p beals-daemon shutdown`. Expected: pass.
- [ ] **Step 3: Commit** `feat(beals-daemon): shutdown token and OS signals`.

### Task 9: beals-daemon: stop_plan! with compile-time timing check

**Files:** Create `src/plan/mod.rs`, `src/plan/check.rs`, `tests/plan_fail.rs`, `tests/plan_fail/{over_limit,over_logoff,cycle,duplicate,unknown}.rs` and their `.stderr` files.

**Interfaces:**
- Produces:
  - `pub const LOGOFF_LIMIT: Duration = Duration::from_millis(4500)`
  - `pub const fn ms(n: u64) -> Duration`, `pub const fn secs(n: u64) -> Duration`
  - `#[doc(hidden)] pub struct Shape { pub name: &'static str, pub max: Duration, pub after: &'static [usize], pub needs: &'static [usize] }`
  - `#[doc(hidden)] pub const fn check<const N: usize>(stages: &[Shape; N], limit: Duration)`: panics at compile time with a message:
    - `shutdown plan takes {total} ms (ipc -> hid -> store), limit is {limit} ms`. The limit shown is `min(limit, LOGOFF_LIMIT)`, plus ` (the Windows logoff limit)` when `LOGOFF_LIMIT` is the smaller one.
    - `shutdown plan has a cycle at stage {name}`
    - `shutdown plan has two stages named {name}`
    - Text is built in a fixed `[u8; 512]` buffer and passed through `core::str::from_utf8` to `panic!("{}", s)`. This was verified on 1.100.1.
    - Algorithm: Kahn's sort over `after ∪ needs`, with end time = max(end of predecessors) + `max`. The chain is kept with a predecessor index. Any stages left unplaced are in a cycle.
  - `stop_plan! { limit: <const expr>; <name> (<max expr> [, after [a, b]] [, needs [c]]) => <future expr>, ... }`. It expands into a block that:
    - declares `#[allow(non_camel_case_types)] enum __Stage { <names> }`, so a typo in `after` or `needs` is a rustc error at the typo
    - emits `const _: () = $crate::plan::check(&[Shape { .. }, ..], <limit>);` using `__Stage::x as usize`
    - evaluates to a `Plan<'a>` holding each future boxed as `Pin<Box<dyn Future<Output = StageResult> + 'a>>`
  - `pub trait IntoStageResult`, implemented for `()` and `Result<(), E: Display>`
  - `Plan::run(self) -> impl Future<Output = Report>`:
    - It runs in the calling task (no spawn, no `'static` or `Send` needed).
    - Stages start when their `after` and `needs` stages have ended.
    - Each stage is limited with `tokio::time::timeout`.
    - A panic is caught with `catch_unwind(AssertUnwindSafe(..))` around each poll.
    - A `needs` stage whose dependency did not end `Ok` is `Skipped`.
    - A stage that fails, times out or panics is logged with `tracing::warn!`.
  - `pub struct Report { pub stages: Vec<(&'static str, Outcome)> }`
  - `pub enum Outcome { Ok, Failed(String), TimedOut, Panicked, Skipped }`

- [ ] **Step 1: Write the runtime tests** (`#[tokio::test(start_paused = true)]`):
  - `after_runs_even_when_its_predecessor_failed`
  - `needs_is_skipped_when_its_dependency_timed_out`
  - `a_stage_past_its_max_is_abandoned_and_others_continue`
  - `a_panicking_stage_does_not_stop_the_others`
  - `unordered_stages_run_concurrently`: two 400 ms stages finish by 400 ms of paused time.
  - `pcpanel_plan_compiles`: the spec's 4-stage example at limit 4 s; its report lists 4 `Ok` stages in dependency order.
- [ ] **Step 2: Write the compile-fail tests** with `trybuild`. Each `.stderr` must contain the message:
  - `over_limit.rs`: ipc at 3000 ms, making the plan `5500 ms (ipc -> hid -> store)`
  - `over_logoff.rs`: limit 10 s, plan 5 s, so the message names the Windows logoff limit
  - `cycle.rs`
  - `duplicate.rs`
  - `unknown.rs`: `after [hdi]` gives "no variant ... named `hdi`"
- [ ] **Step 3: Run** `mise exec -- cargo nextest run -p beals-daemon plan` and `mise exec -- cargo test -p beals-daemon --test plan_fail`. Expected: compile errors, then failures.
- [ ] **Step 4: Implement.** Generate the `.stderr` files once with `TRYBUILD=overwrite`, then read each one and check that it shows the intended message.
- [ ] **Step 5: Run** Step 3's commands on Windows and in WSL. Expected: pass. If `.stderr` output differs between OSes only in paths, trybuild normalises them; any other difference must be fixed in the message, not in the file.
- [ ] **Step 6: Commit** `feat(beals-daemon): stop_plan! with compile-time timing check`.

### Task 10: beals-files: keep the owner under root

**Files:** Modify `crates/beals-files/src/fs.rs`, `crates/beals-files/src/platform/unix.rs`, `crates/beals-files/Cargo.toml` (`rustix` under `cfg(unix)`), `crates/beals-files/README.md`.

**Interfaces:**
- Produces:
  - `RealFs` gets a field `owner: Option<(u32, u32)>`; `RealFs::new` sets `None`.
  - `pub const fn with_owner(self, owner: Option<(u32, u32)>) -> RealFs`, present on every OS and ignored on Windows.
  - `platform::copy_owner(from: &Path, to: &Path) -> io::Result<()>` and `platform::set_owner(path, (uid, gid))` (Unix). Both do nothing when `geteuid() != 0`.
- On `replace` of an existing file, the temp file gets the old file's owner before the rename, next to the existing `copy_mode` call (`fs.rs:253-255`). A new file, or a folder from `create_dir`, gets `owner` when it is `Some`.

- [ ] **Step 1: Write the tests:**
  - `#[cfg(unix)] owner_calls_are_noops_when_not_root`: a replace with `with_owner(Some((0, 0)))` as a normal user succeeds, and the file is still owned by us.
  - The root case is covered by Task 11's live test.
- [ ] **Step 2: Run** `mise exec -- cargo nextest run -p beals-files --all-features`. Expected: compile error, then fail.
- [ ] **Step 3: Implement** per the Interfaces. Add one README line: "running as root for a user: pass `home.owner()` from beals-instance."
- [ ] **Step 4: Run** Step 2's command on Windows and in WSL. Expected: pass, and the existing tests are unchanged.
- [ ] **Step 5: Commit** `feat(beals-files): keep the file owner when running as root`.

### Task 11: root live test, CI, READMEs

**Files:** Modify `crates/beals-daemon/tests/lifecycle.rs`, `.github/workflows/test.yml`, `crates/beals-daemon/README.md` (create).

- [ ] **Step 1: Write** `live_root_daemon_acts_for_the_user` (`#[ignore]`):
  - It returns early with a printed note unless `BEALS_SUDO_TESTS=1` and `sudo -n true` succeeds.
  - Start: `sudo -n <test daemon> --instance t-<random> --act-for-invoker` (sudo sets `SUDO_UID`).
  - As the normal user:
    - `probe` is `Held`
    - `TestDaemon` connects and `protocol` returns `0.1.0`
    - `stop_daemon` gives `Stopped`
  - Then the instance dir, the `.lock` and `.pid` files, and `<config>/saved.toml` are all owned by our uid.
- [ ] **Step 2: Add a CI step** after `mise run test`, for `runner.os != 'Windows'`, with env `BEALS_SUDO_TESTS: "1"`: `mise exec -- cargo nextest run -p beals-daemon --features test-daemon --run-ignored only -E 'test(live_root)'`. If macOS runners lack passwordless sudo, the test prints its skip note and passes. Report which happened.
- [ ] **Step 3: Write** `crates/beals-daemon/README.md`:
  - a `Daemon` impl outline
  - `connect_or_start` with lghub-rs's hook (`start_via_task` when the task exists, else `spawn_detached`) and PCPanel-rs's hook (add the trace, then `spawn_detached`)
  - `stop_daemon`
  - the PCPanel-rs `stop_plan!` example
  - `on_os_signals`
- [ ] **Step 4: Run** `mise run lint`, then `mise run test`. Expected: clean, then pass. Push the branch (if the user agrees) and check that all three CI jobs pass. Fix what fails.
- [ ] **Step 5: Run** `graphify update .`. Commit: `ci: root live test; docs: beals-instance and beals-daemon READMEs`. The user cuts the tag.

## Self-review

- **Spec coverage:**
  - `Instance`, folders and layouts (T1)
  - config guard and protected folders (T2)
  - lock, read-only probe and the Windows ACL test (T3)
  - SID, uid, endpoint name, act-for-user and `hand_over` (T4)
  - `find_exe`, `daemon_exe` with the elevated rule and its error, `spawn_detached`, the start hook and `start_via_task` (T5, T6)
  - `connect_or_start`, compatibility, `stop_daemon`, `wait_stopped` and the tray wait (T6)
  - `force_stop` on three OSes (T7)
  - `Shutdown<R>` and signals (T8)
  - `stop_plan!` with its semantics and compile-time checks (T9)
  - the beals-files owner rule (T10)
  - the Linux root test, CI and READMEs (T11)
  - the Windows golden names: T1 (folders) and T4 (endpoint). Lock names follow from the stem.
- **Not covered, by design:** switching the apps, IPC (#6) and autostart registration (#10).
