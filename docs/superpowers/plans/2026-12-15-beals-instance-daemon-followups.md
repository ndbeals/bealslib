# beals-instance and beals-daemon: follow-ups

Possible later work, not part of the first build. Design: [../specs/2026-12-15-beals-instance-daemon-design.md](../specs/2026-12-15-beals-instance-daemon-design.md).

- **`#[derive(StopPlan)]` as an alternative to `stop_plan!`.** Stages become struct fields with `#[stage(max = "...", after(...))]`.
  - Gains: better editor support, a compile error for a stage left out, errors pointing at the stage for name mistakes and cycles.
  - Costs: a `beals-daemon-macros` crate (`syn`, `quote`), one generic per stage or boxed futures, about a day.
  - It can sit on top of the same compile-time check function, so nothing is thrown away.
- ~~**beals-files uses beals-instance's user SID**~~ Done: both use `beals-platform` (candidate #8).
- **alt-tab switches** from its `Local\\` mutexes to the file lock, with one stem per role: switcher and settings.
  - Its folders (`%APPDATA%\\alt-tab`, `%LOCALAPPDATA%\\alt-tab`) are not the `directories` layout (`...\\alt-tab\\config`, `...\\data`). Done (2026-12-22): it keeps them with `WindowsLayout::Flat`, so nothing moves.
  - It treats an admin-held mutex as running. The file lock should give the same result (past v0.2.0; read and tested
    without elevating, not yet checked on a real elevated process):
    - Windows keeps the lock with the file, whoever holds it, and `probe` only needs to read the file. In
      `%LOCALAPPDATA%` and `%TEMP%` what an elevated process creates inherits full access for the user, and a file
      without an integrity label counts as medium, so a normal process may write to it too.
    - Where the file can only be read, `acquire` now asks `probe` and says `AlreadyRunning` with the PID. It used to be a
      `PermissionDenied` error.
    - Where it can't even be opened, both give a `PermissionDenied` error, never "free". An app must not start then.
    - **To check by hand on Windows** (from the repo's root, about a minute):
      1. In a normal PowerShell: `cargo build -p beals-instance --example lock_check`, then
         `Remove-Item -Recurse "$env:TEMP\beals-lock-check" -ErrorAction SilentlyContinue`, so that the elevated process
         makes the folder and the file.
      2. In a PowerShell run as administrator, as the same user: `.\target\debug\examples\lock_check.exe hold`. It says
         `probe: Ok(Free)`, `acquire: Ok("taken")`. Leave it open.
      3. In the normal one: `.\target\debug\examples\lock_check.exe`. Right is `probe: Ok(Held { pid: Some(..) })` and
         `acquire: Err(AlreadyRunning { .. })`, with the elevated process's PID. `Ok(Free)` or `Ok("taken")` is a bug.
      4. Press Enter in the elevated one and repeat step 3. Right is `Ok(Free)` and `Ok("taken")`: the file that the
         elevated process left doesn't keep the user out. If `acquire` says `PermissionDenied`, look at
         `icacls "$env:TEMP\beals-lock-check\*"`.
      5. Repeat 1 to 4 with `$env:TEMP` set to a folder in `%LOCALAPPDATA%` in both windows, if the app keeps its lock
         there. Remove `beals-lock-check` afterwards.
      If the administrator is another account, it has its own folders and so its own lock: that is another user, not
      this case.
- ~~**`beals_telemetry::mark_notice_seen("")`** still writes to the current folder~~ Done (past v0.4.2).
- **Plan durations at runtime** (from config), if an app ever needs them. It would be a runtime-checked builder next to the macro.

## Found while building it (2026-12-16)

Open items from the implementation and its reviews. Both crates are merged (PRs 3 and 4); none of these block them.

### Security, root acting for a user

- Done (`ecbec67`; Linux and macOS never ran outside CI): `force_stop` no longer trusts a PID file the user owns. Linux asks the kernel who holds the lock, and the lock file must be the user's. macOS also wants the process to run as that user, so it refuses a root-run daemon there.
- Done (`dfe0331`; Unix only, never ran outside CI): root writes or gives away only the user's own files or ones it just made. Counting a file's names could be raced, and a root-only file in the user's folder could be renamed to the lock file's name and was then given to them. Not tested anywhere: the race itself, a real root-owned file under those names, and the short retry between two starting root daemons.
- **Root still reads some user paths by path** in `beals-daemon/src/force.rs`, `beals-files/src/watch.rs` and `beals-instance/src/config_dir.rs`. None of them can lead to a write. Check again if one starts to.
- **One open limit (the second was closed on 2026-12-22): fix it before an app first uses `ActFor::Invoker`.** What was checked (2026-12-17, by reading): tavo sets `ActFor::Me`, and the tracked files of alt-tab, PCPanel-rs and lghub-rs don't mention these crates. That doesn't rule out root: an `ActFor::Me` app started with `sudo` while `HOME` is kept also works in the user's folders as root, and then beals-instance and beals-files have no owner to protect either.
    - A folder of root's can be given to the user. Root makes a missing folder, opens it by name and hands it over. In between, the user can move a root-owned folder that already lies in their own folder to that name, and is given that one: its listing and names, not the contents of root's files in it. `Paths::hand_over` on a folder has the same gap without a race. A fix could make two first starts at once fail (`open_dir` in `crates/beals-platform/src/platform/acting_for_user.rs`).
    - Done (2026-12-22; it refuses such a folder instead): beals-telemetry opens its log and data folders by plain path and has no owner setting, so a root process logging into a user's folder follows symlinks they planted there. A fix needs that setting (`Options::log_dir` warns).
- **A user's own symlinked config folder is refused** while a root daemon acts for them (dotfile managers do this). It is documented in the beals-instance README. Decide whether to accept it or add an explicit allow-list.

### API

- Done (`7d63017`, breaking): `StartOptions::lock_stem` is gone; nothing read it. `StartOptions::new` takes only the `ExeSpec`.

### Message parity for an adopting app (2026-12-17)

Breaking changes so an app can keep its own messages; each has a test that pins the text.

- `LockError::AlreadyRunning` gained `what` (new `acquire_as`; `acquire` keeps working and says "instance").
- `ConfigDirError::NoHome` and `ProtectedDir` became struct variants (`var`; `path` and `protected`).
- `StartError::Timeout` gained `after`. A missing exe is now `StartError::Spawn` (kind `NotFound`); `Exe` only holds `IgnoredWhileElevated`.
- `CompatError::Incompatible` gained `name` and `restart`; `Daemon` gained `name` and `restart_hint` (defaults, not breaking).
- `StopError::UnverifiedPid` gained `exe`; its text changed from "another program" to "not `<exe>`".
- `beals_ipc::rpc::RpcDaemon` has `name` and `restart_hint` fields and forwards them to `Daemon`.
- A missing exe keeps its `ExeError` inside the `io::Error` (`get_ref` + `downcast_ref`), so the tried paths stay data.
- `CompatError::Protocol` now reads "asking the daemon for its info failed" (an adopting app's wording); `ensure_compatible` gives back the daemon's whole info since `8ac3165`.
- `beals_platform::exe_of_pid` (query-only path, no terminate right) was added for an app's own `image_path`. Windows tests only; the non-Windows `Unsupported` test was never run locally.
- Open: the timeout prints whole seconds only when exact ("within 1500 milliseconds", not "1 second"). The `exe` in `UnverifiedPid` has no `.exe` on Unix, so an app's literal "tavod.exe" text differs there.
- Done (`5c1c308`, `f13c0ee`): a lifecycle test makes a real `StartError::Timeout`.
- Not verified: only the affected crates' tests, clippy and doc tests ran, on Windows. No full `mise run test`/`lint`, and nothing on Linux or macOS.
- The `beals-daemon` and `beals-instance` README snippets are now compiled as doc tests (`no_run`, with hidden `# ` setup lines). That found two defects: `acquire_as` was not exported, and the `stop_plan!` example's chain (4.5 s) exceeded its own limit (4 s).
- The plan's Interfaces block (`2026-12-15-beals-instance-daemon.md`) was left as the original; the spec and READMEs are current.

### Platform limits (documented in the code)

- **Linux:** kernels before 5.3 have no pidfd, so `force_stop` always refuses with `UnverifiedPid`. It also refuses where a lock doesn't show in `/proc/<pid>/fdinfo`; network file systems weren't checked.
- **macOS:** the PID can be reused between the check and the kill in `force_stop`.
- **Other Unix:** `force_stop` always refuses. It compiles there since 2026-12-22 (type-checked for FreeBSD, never run).
- **Windows lock-file test** accepts Authenticated Users, Users, Everyone or the `LA` alias for the built-in Administrator. It proves the user is not locked out, not that the user has an explicit access entry.

### Test gaps and clean-up

- Done (`1af705a`; Unix only, left to CI): both `MAX_LINKS` limits have a test.
- Done (`5c1c308`): a test runs a second daemon beside the first and checks that it exits with code 3.
- The Windows `ctrl_close`, `ctrl_logoff` and `ctrl_shutdown` handlers are only compile-checked. A signal handler that fails to register is silently ignored.
- Done (`eb08ea3`): the lifecycle tests work in the temp folder, not in the account's data folder. The live root test still uses the real folders and leaves an empty config folder. On Linux the temp folder is shared: once one user (or root) has run the tests, they fail with "permission denied" for another user until `beals-test-daemon` there is deleted. Put the user id in its name if that ever matters.
- `spawn_detached` adds its `setsid` hook on every call (its docs say so since `439b9a3`): rebuild the `Command` with `daemon_command` rather than spawning one twice.
- `rust-toolchain.toml` has `components = ["rust-src"]` so the `trybuild` snapshots match on every OS. Their `.stderr` files quote lines of `beals-daemon/src/plan/check.rs`; if its panic calls move, regenerate them with `TRYBUILD=overwrite`.
- The first macOS CI run of PR 3 was cancelled after exactly 15 minutes for an unknown reason; the re-run passed in about 3.5 minutes. If it recurs, look at that job.

### Not in this plan, by design

- Switching PCPanel-rs and lghub-rs onto these crates.
- IPC (candidate #6) and autostart registration (candidate #10).
- Cutting the version tag.

### Shortcuts, deviations and what was not checked

Code shortcuts: none left (`beals-files`' hard link plus remove is only a fallback since 2026-12-22).

Not tested or never run:
- **`<PREFIX>_CONFIG_DIR` is ignored when acting for another user** (`Home::config_dir`): done (`98ff835`), a test feeds the environment in.
- **The root path ran only in CI.** `live_root_daemon_acts_for_the_user` needs `BEALS_SUDO_TESTS=1` and passwordless sudo; it was never run on a developer machine. It panics, not skips, when the variable is set and sudo is missing.
- **macOS was never compiled locally**, only in CI. CI now runs clippy with `-D warnings` on every OS (`b506f0a`; no CI run yet).
- **The golden Windows names** (config and data folders) are checked against the `directories` crate on Windows only. They were not compared against a real PCPanel-rs or lghub-rs install.
- Done (`0a42d7f`; needs root, so no test shows it): `beals-files` copies the owner before the mode, because a root chown can clear setuid and setgid bits.

Deviations from the plan (all ruled on during the build):
- Windows crate is `windows` 0.101 (the root pin), not the plan's 0.62.
- No `thiserror`: error types have hand-written `Display` and `Error`.
- `rust-toolchain.toml` gained `rust-src` (see above). The CI rustup cache key hashes that file.
- Duplicate stage names in `stop_plan!` fail with rustc's E0428 (a name defined twice), not the plan's "two stages named" message. A unit test covers the exact message.
- The beals-instance Windows lock-file test is weaker than the plan wording (see above).
- Task 10 (`beals-files` owner rule) ran before Task 5, because Task 6's test daemon needs `RealFs::with_owner`.
- Linux checks ran in WSL from a Windows-mounted path, with plain `cargo test` (nextest in WSL needed `mise trust`, which was not run).

Process shortcuts taken (lighter review, as asked):
- Several tasks wrote tests and code together, so there was no separate red run (Tasks 1, 3 and 5, and the beals-instance FIFO test).
- Only the checks you listed were reviewed per task. Style and nits were skipped.
- Four small fixes skipped a scoped re-review: the Task 2 symlink tests, the Task 8 `Clone` bound, and the two CI-only fixes (Windows lock test, loud live test).
- Task 11 had no per-task review; the whole-branch review covered it.
- **`WindowsLayout::Flat` (2026-12-22)** was type-checked for Windows on Linux and tested with made-up base folders, not run on Windows.
- **`until` and the daemon variable (2026-12-22)** ran on Linux only. `until` has no cut-off of its own at the plan's
  limit: the compile-time check keeps it within that, as for fixed times.

## Starting, stopping and supervising (past v0.4.2)

From the [second architecture review](2026-12-24-architecture-review-2.md). `holder.rs` is the one place that knows who holds the lock.

- A daemon that says yes to a stop and then hangs is never killed by `Supervisor::restart`: that takes `force_stop`. Its successor is spared too if
  the supervisor never saw the gap between the two, as when another program started it at once.
- One that takes over 10 s to die after a crash ends in `NotAnswering`, then `GaveUp`.
- A hung daemon that can't even be connected to (`Busy` on Windows) ends in `GaveUp`, not `NotAnswering`.
- On Unix, an app that drops a start and calls nothing afterwards keeps one dead process entry until the supervisor is dropped.
