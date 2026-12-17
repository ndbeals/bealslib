# beals-instance and beals-daemon: design

2026-12-15. Status: approved 2026-12-15. Candidate #4 in [candidates.md](../../candidates.md).

## Intent

PCPanel-rs and lghub-rs each run as one background daemon per user, with clients (CLI, tray, GUI) that start, find and stop it. Both carry the same code for this:

- instance names and per-instance folders
- a single-instance lock
- starting the daemon detached, and stopping it gracefully or by force
- a shutdown that fits the few seconds Windows gives a process at logoff

The copies are drifting (see Where the code comes from). alt-tab solves single-instance its own way, with a named mutex.

Two crates in bealslib hold one copy. The apps switch to them later, as a separate request.

## Goals

- Two crates: `crates/beals-instance`, and `crates/beals-daemon`, which depends on it.
- Every part builds and passes its tests on Windows, Linux and macOS, `force_stop` included.
- The crates hold no app names. Each app passes in its own (see Parameters).
- MIT, public repo, used through a git tag, not published to crates.io (as for beals-files).
- A shutdown is described as stages, and its timing is checked at compile time with a readable error.
- A daemon that must run elevated works without UAC prompts after a one-time setup (Windows), and an opt-in mode lets a root daemon serve one user's clients (Linux, macOS).

## Non-goals

- IPC (candidate #6): transport, pipe or socket binding, the client. beals-daemon reaches the daemon only through an interface the app implements.
- Autostart (#10): registering the scheduled task, and `run_elevated` (the UAC prompt). Triggering an already-registered task is in scope (see Starting and stopping).
- Writing udev rules or other install-time setup. The docs point to them as the usual way to reach USB devices without root.
- Tray supervision (#11), raising an existing window (lghub-rs 6b, alt-tab's open-Settings), and Windows session events and `WM_ENDSESSION` (#8).
- Changing PCPanel-rs, lghub-rs or alt-tab. alt-tab leaving its mutex is part of that later request.
- Any CI beyond tests.

## Anti-goals

- **A switch-over that moves things.** Given the same app parameters, the crates must produce on Windows exactly the folders, lock and PID file names, and endpoint names that the apps produce today. Otherwise a new client would miss a daemon an old build started, and the config folder would move.
- **A force-stop that kills the wrong process.** `force_stop` never kills a process it can't prove is the lock holder, on any OS.

## Approaches

### Crate split

| | Shape | Why / why not |
|---|---|---|
| A | One crate with features | One dependency, as beals-files does. |
| **B (chosen by the user)** | `beals-instance` (names, paths, lock) and `beals-daemon` (start, stop, shutdown) | The tray and GUI need the lock and paths without tokio. Lifecycle and shutdown belong to whatever runs or drives a daemon. |
| C | Lifecycle inside #6 (IPC) | Rejected: #4 would wait on #6, which needs its own design choice first. |

### Single-instance lock

| | Shape | Why / why not |
|---|---|---|
| **1 (chosen)** | File lock plus a separate PID file plus a shared-lock probe (PCPanel-rs, lghub-rs) | std only, runs on all three OSes, and records the PID that `force_stop` needs. |
| 2 | Named `Local\\` mutex (alt-tab) | Windows-only, so Unix would still need a file lock. No PID and no probe. |
| 3 | Both | Double the code for per-session scope, which no app needs. |

### Shutdown

| | Shape | Why / why not |
|---|---|---|
| a | Small helpers. Each app keeps its own `stop_in_order` and its `const` budget asserts. | The developer has to keep the time arithmetic consistent by hand. |
| b | A stage runner checked at startup | Removes the arithmetic, but a bad plan shows up only when the program runs or a test does. |
| **c (chosen)** | Stages with a max time, soft (`after`) and hard (`needs`) ordering, declared in a `macro_rules!` macro. The macro computes the worst case and checks it at compile time. | The developer states only local facts. A bad plan fails `cargo build` with the numbers. A compile-time panic message built in a const buffer was verified on 1.100.1. |
| c' | The same, as a derive macro | Better editor support, but a day more work, a macros crate, and one generic per stage. Recorded in the follow-ups. |
| — | `tokio-graceful-shutdown` and similar | Rejected: one total timeout, no per-stage deadlines, no ordering, no stop reason. |

### Folder layout on macOS

| | Config | `instance_dir` | Why / why not |
|---|---|---|---|
| **XDG (chosen, default)** | `~/.config/<app>` | `~/.local/share/<app>` | Same rule as Linux, where developers look for hand-edited TOML. |
| **Native (chosen, opt-in)** | `~/Library/Application Support/<app>/` | `~/Library/Application Support/<app>/data/` | Apple's folder, for apps that want it. The app picks it in code. |
| Config inside the data folder | `.../Application Support/<app>/config` | `.../Application Support/<app>` | Rejected by the user. |
| `etcetera`'s Apple layout | `~/Library/Preferences/<bundle-id>/` | `.../Application Support/<bundle-id>/` | Rejected: that folder is meant for plists managed by the OS (checked in etcetera's docs). |

No library gives the chosen layouts on macOS (`directories` and `etcetera` both give Apple's), so the crate computes them: a few lines.

### Elevated daemons

| | Shape | Why / why not |
|---|---|---|
| **Launcher registered once (chosen, Windows)** | A scheduled task with highest privileges, registered by #10 with one UAC prompt. Clients trigger it and never elevate. | No prompts after setup, and the exe path lives in the task, so no lookup runs elevated. lghub-rs works this way today. |
| **udev rule (recommended, Linux)** | The daemon runs as the user, and a udev rule grants USB access | Right 99% of the time. Install-time setup, outside these crates. |
| **Root daemon acting for one user (chosen, opt-in, Linux and macOS)** | Root, with folders, endpoint and file ownership taken from the invoking user | For the cases a udev rule can't cover. Turned on in code, never by default. |
| Root daemon with root's own folders | — | Rejected: the user's clients would never find it. |

### Customising the start

| | Shape | Why / why not |
|---|---|---|
| **1 (chosen)** | One start hook. It gets the prepared command and returns a child, or "started elsewhere". | Covers both apps: PCPanel-rs adds its trace, lghub-rs runs `schtasks /run`. |
| 2 | Two narrow hooks | Two things to learn, and the next app's need may fit neither. |
| 3 | None; apps copy `connect_or_start` | Brings back the drift. |

## Where the code comes from

Read-only sources: `<app>-ipc/src/{instance,lock,lifecycle,win32}.rs`, `<app>-daemon/src/shutdown.rs` (PCPanel-rs only), `stop_in_order` in each daemon's `main.rs`, and `<app>-daemon/tests/lifecycle.rs`. A diff with app names normalised found the following (lines present in only one app, tests included):

| File | PCPanel-rs / lghub-rs | Difference | Resolution |
|---|---|---|---|
| `instance.rs` | 0 / 12 | lghub-rs adds tray and GUI lock paths | Locks are named by a stem the app passes |
| `lock.rs` | 22 / 66 | lghub-rs generalises to three named locks, plus 2 tests; PCPanel-rs has `acquire_within` for one test | Port lghub-rs's form, taking a stem |
| `lifecycle.rs` | 69 / 170 | lghub-rs: `find_exe` ignores the override when elevated (a security fix), scheduled-task start, waits for the tray on stop, public `spawn_detached`. PCPanel-rs: telemetry trace, `start_tray`, public `wait_stopped` | Take lghub-rs's version. The trace and the task start move into the start hook. Keep `wait_stopped`. The tray wait is optional. |
| `win32.rs` | 5 / 74 | lghub-rs adds `is_elevated` and `run_elevated` | Take `is_elevated`; `run_elevated` belongs to #10 |
| `tests/lifecycle.rs` | 94 / 10 | PCPanel-rs also tests: the config folder (app-specific), a stop that tells subscribers why (IPC), `wait_stopped` | Port `wait_stopped`; the others stay in the app |
| shutdown | — | `Shutdown` token with a first-wins reason exists only in PCPanel-rs. `stop_in_order` has 5 stages in PCPanel-rs and 2 in lghub-rs | Generic `Shutdown<R>`; stages become a plan (below) |

alt-tab: a `Local\\alt-tab-switcher` and `-settings` mutex. It treats "access denied" as running, because an admin copy holds it. Its folders are `%APPDATA%\\alt-tab` and `%LOCALAPPDATA%\\alt-tab`, not the `directories` layout. Nothing of it is ported now (see the follow-ups).

## Parameters the app supplies

- **beals-instance**:
  - The folder name given to `directories::ProjectDirs::from("", "", name)`: `pcpanel-rs`, `lghub-rs`.
  - The endpoint prefix: `pcpanel`, `lghub`.
  - The environment prefix: `PCPANEL`, `LGHUB`. It gives `<PREFIX>_INSTANCE` and `<PREFIX>_CONFIG_DIR`.
  - The protected config sub-folders: `devices`, `profiles`.
  - The macOS layout: XDG (default) or native.
  - Whether "act for the invoking user" is allowed (off by default).
  - Lock stems per call: `pcpaneld`, `lghubd`, `lghub-tray`, `lghub-gui`.
- **beals-daemon**:
  - The daemon exe's base name (`.exe` is added on Windows) and the environment variable that overrides its path.
  - The start hook.
  - The daemon interface.
  - The stop timeout (default 10 s) and the start timeout (default 5 s).
  - Optionally, a tray lock stem and the tray wait (default 3 s).

Exact types are the builder's to design.

## beals-instance

- **`Instance`**:
  - A name of 1 to 32 characters from `[a-z0-9-]`, or `default`.
  - `from_env` reads `<PREFIX>_INSTANCE`. `is_default` and `name` as today.
- **Base folders:**
  - Windows: `directories`, as today: config `%APPDATA%\\<name>\\config`, data `%LOCALAPPDATA%\\<name>\\data`.
  - Linux, and macOS with XDG: computed by the crate. `XDG_CONFIG_HOME` and `XDG_DATA_HOME` when set and absolute, else `~/.config` and `~/.local/share`, plus `<name>`. On Linux this is the same result `directories` gives today.
  - macOS native: config `~/Library/Application Support/<name>/`, data `.../<name>/data/`. A protected config sub-folder named `data` is refused.
  - The computation takes the home folder and the environment as inputs, so every layout is tested on every OS.
- **`Paths`**:
  - `instance_dir` is the data folder for the default instance, else `<data>/instances/<name>`; it is created on first use.
  - `log_dir` is `instance_dir/logs`. `for_dir` is for tests.
  - App-specific files (secrets, state, reports, backups) are the app's own joins on `instance_dir`.
- **`config_dir`**:
  - Choice as today: the flag, then `<PREFIX>_CONFIG_DIR` (empty counts as unset), then `ProjectDirs::config_dir` for the default instance.
  - A non-default instance uses `instance_dir/config` and ignores the variable.
  - It refuses an explicit folder that is a real config folder, or a protected sub-folder of one. Comparison is after resolving symlinks and `..` and ignores letter case, even when the last parts don't exist yet.
  - Messages an app can reproduce from its parameters: `NoHome { var }` reads "no home directory found; use --config-dir or `<PREFIX>_CONFIG_DIR`"; `ProtectedDir { path, protected }` reads "`<path>` is, or would use, the real config folder or its `<a>` folder, which a non-default instance must not touch", with "its a and b folders" / "its a, b and c folders" for more names and no folder part for none.
- **Lock**:
  - `acquire(paths, stem)`, `acquire_as(paths, stem, what)` and `probe(paths, stem)` on `<stem>.lock` and `<stem>.pid`. `what` (`daemon`, `tray`, `window`; `instance` for `acquire`) is carried in `LockError::AlreadyRunning` and reads "another `<what>` is already running (pid …)". Semantics as today:
    - An exclusive lock fails at once against another holder, and is retried for 250 ms only against probes.
    - A probe opens the file **read-only** and takes a shared lock for an instant. (Today it opens for writing, which fails on a lock file owned by another user.)
    - The PID is written after the lock is taken and removed on drop.
- **User id**: the SID on Windows (cached; `user_sid` is public there), the uid on Unix.
- **Act for the invoking user** (Linux and macOS, opt-in in code):
  - Applies only when the effective uid is 0. Windows needs no such mode, because an elevated process is the same user.
  - The user is: an explicit uid the app passes (for example from a systemd unit's `--user-id`), else `SUDO_UID`, else `PKEXEC_UID`. Root with no identifiable user is refused, so it never falls back to root's own folders.
  - That user's home folder, uid and primary group then drive the folders, the endpoint name, and ownership: every file and folder this crate creates is handed over to the user.
  - It works the same for clients, so `sudo app status` finds the user's daemon.
  - `hand_over(path)` is public, for folders the app has just made itself. It does nothing when not acting for a user, and refuses a file: by path, root's own file can't be told from one of root's that the user linked or moved there. Root writes or gives away only a file that is already the user's or one it just made (`O_EXCL`) and gave them through the same handle: the PID file is always made new, and a lock file that isn't the user's is refused.
- **`endpoint_name`**:
  - `<prefix>-<user id>-<instance>` on every OS.
  - Turning it into a pipe or socket path is #6's job. Unix socket paths have a 104-byte limit (macOS), which #6 must respect.

## beals-daemon

### Starting and stopping (client side)

- **Daemon interface**, implemented by the app:
  - connect to an instance, with "not running" told apart from other errors
  - the protocol version of a connected daemon
  - ask it to shut down
  - optionally its name and restart instruction, which only the protocol-mismatch message uses: `name()` (default "the daemon") and `restart_hint()` (default none: "restart the daemon")
- **`find_exe`** (for siblings such as the tray and GUI):
  - The override variable if set and not empty, else the name next to the current exe.
  - An elevated process ignores the variable. On Unix, elevated means effective uid 0.
- **Finding the daemon exe** (`daemon_exe`):
  - Order as today: an explicit path in the start options, then the override variable, then next to the client, then the bare name on `PATH`.
  - New: an elevated process also skips the variable and `PATH`, which closes the gap lghub-rs's fix left at the most sensitive start. An elevated client then needs the daemon next to it, or an explicit path.
  - The elevated rule has no opt-out. An app that wants a different daemon passes an explicit path.
  - When an elevated process skips a set variable, the error says so: "`LGHUBD_PATH` ignored because this process is elevated; put the daemon next to the client or pass an explicit path".
  - The explicit path stays. Tests use it, since `std::env::set_var` is `unsafe` in edition 2024.
- **Ready-made start through a scheduled task** (Windows): a start option that runs `schtasks /run /tn <name>` without a console and returns `Elsewhere`. The app turns it on when the task exists (lghub-rs: the default instance with its autostart task). Registering the task stays in #10. On Unix, starting a root daemon (`systemctl start`, `pkexec`) goes through the start hook.
- **`spawn_detached`**:
  - Windows: `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB`, retried without breakaway on permission denied.
  - Unix: a new session (`setsid`), or a new process group if the builder shows that is enough.
- **Start hook**:
  - It receives the prepared command: exe, `--instance <name>` always passed explicitly, stdio to null, and a working directory away from the caller's.
  - It returns `Child` or `Elsewhere`. The default calls `spawn_detached`.
  - With `Elsewhere` there is no early-exit detection; the start timeout still applies.
- **`connect_or_start`**:
  - Backoff with early-exit detection.
  - A missing executable (`ExeError::NotFound`) fails as `StartError::Spawn` with kind `NotFound`, so it reads "could not start the daemon: daemon executable not found; tried …", at the same stage as a failed spawn. `IgnoredWhileElevated` stays `StartError::Exe`.
  - `StartError::Timeout` carries the wait: "the daemon did not come up within 5 seconds; see the logs in …" (a whole number of seconds, else milliseconds).
  - `EXIT_ALREADY_RUNNING` = 3 (a `pub const` both sides read) means another start won, so keep connecting.
- **`ensure_compatible` and `protocol_compatible`**: semver, where a 0.x minor version change is breaking. A mismatch reads "`<name>` speaks protocol X, this client expects Y; `<restart hint>`" (`CompatError::Incompatible` carries both).
- **Stopping**:
  - `stop_daemon` returns `Stopped`, `StoppedTrayOpen` or `NotRunning`.
  - `wait_stopped(limit)` waits for the lock to come free.
- **`force_stop`**:
  - Proof that a process is ours, required on every OS:
    - the lock is held
    - the PID file names the process
    - the process's exe file name matches
    - the process holds the lock (Linux: one of its open files is the lock file and holds an exclusive flock, read from `/proc/<pid>/fdinfo/<fd>`, so a PID file a user forged can only name the holder or be refused; when root acts for a user, the lock file must also be that user's, or they could link it to another user's), or started no later than the PID file's write time (Windows, macOS)
  - A refusal (`StopError::UnverifiedPid { pid, exe }`) names the file it expected: "(not `<exe>`, or started after the file was written)".
  - A stale PID is re-checked for 1 s, then refused.
  - Per OS:
    - **Windows:** as today. An open handle pins the process.
    - **Linux:** `pidfd_open` first, then verify through `/proc/<pid>/exe` (strip a trailing ` (deleted)` left by an upgrade) and the lock held through one of the process's descriptors (for every caller, root or not; and the lock file's owner when root acts for a user), then send `SIGKILL` through the pidfd.
    - **macOS:** verify with `libproc` (exe and start time), then `kill(SIGKILL)`. No lock question can be asked. When root acts for a user, the process's real uid must be that user's, so a root-run daemon is refused (`UnverifiedPid`). A small reuse race remains (no pidfd).

### Shutdown (daemon side)

- **`Shutdown<R>`**: a `CancellationToken` where the first recorded reason wins. `reason()` returns `Option<R>`.
- **OS signals**: a helper requests shutdown with an app-given reason, through `tokio::signal`:
  - Unix: Ctrl+C and SIGTERM.
  - Windows: Ctrl+C, and console close, logoff and shutdown.
- **`stop_plan!`**, with PCPanel-rs's stop as the example:

```rust
let stop = stop_plan! {
    limit: SHUTDOWN_LIMIT;
    ipc   (1500 ms)                        => server,
    hid   (500 ms, after ipc)              => hid_off,
    audio (300 ms, after ipc)              => audio_off,
    store (2 s, after ipc, hid, audio)     => store.save(),
};
let report = stop.run().await;
```

The syntax is the builder's. Its semantics:

- **Each stage has:**
  - a name and a max time
  - `after`: soft ordering. Run once those stages have ended in any way.
  - `needs`: hard ordering. Run only if those stages succeeded; otherwise this stage is skipped and logged.
  - a future returning `()` or `Result<(), E: Display>`.
- **A stage fails** if it returns `Err`, panics, or runs past its max. Past the max its future is dropped and a warning logged. A panic does not stop the other stages.
- **Stages with no ordering between them run concurrently.**
- **Compile-time checks.** Each fails `cargo build` with a message naming the problem:
  - The worst case, the longest chain of max times, is within `limit` and within `LOGOFF_LIMIT` (4.5 s, the same on every OS, so all three builds agree). The message gives both numbers and the chain.
  - No cycles: the message names a stage in the cycle.
  - No duplicate names.
  - An unknown name in `after` or `needs` is reported by rustc at the typo, because the macro turns stage names into Rust names.
  - Durations and `limit` must be constant expressions.
- **`limit`** is a constant from the app: usually its stop timeout minus the runtime's own teardown.
- **`run`** returns a report of what each stage did (ok, failed, timed out, skipped).

## Change to beals-files

A root daemon saving config through beals-files writes a temp file and renames it into place, so today the result would be owned by root and the user's client could no longer edit it. As a task in this design's plan, run after beals-files is merged:

- `RealFs` gets an optional owner (uid and gid), on Unix only.
- On replace, the temp file takes the old file's owner before the rename: the owner counterpart of the existing "keep the old mode" rule.
- A new file or folder gets the given owner.
- Ownership is only changed when running as root. Otherwise it is skipped, since a normal user can't change it.
- beals-files stays independent of beals-instance. The app passes the acting user's uid and gid from beals-instance into `RealFs`.
- Windows needs nothing: an elevated process is the same user, and files take the user's access from their folder.
- Tests: the Linux root test below also saves a config file through `RealFs` and checks its owner.

## Libraries

Chosen after two comparisons by Sonnet subagents (2026-12-15; facts not verified by compiling).

- **Kept:**
  - `directories` 6 (the only crate with the Roaming/Local split and per-app subfolders; moved to Codeberg, last release 2025-01)
  - std file locks
  - `windows` 0.62
  - `tokio`, `tokio-util` (`CancellationToken`) and `tracing`
- **Added:**
  - `rustix` (Unix: uid, effective uid, `setsid`, pidfd, kill, chown, looking up a uid's home folder and group). If `rustix` lacks the user lookup, the builder may read `getpwuid_r` through `libc` in a platform file.
  - `libproc` (macOS: exe path and start time)
- **Not adopted:**
  - Lock crates (`fs4`, `fd-lock`, `fslock`, `named-lock`, `single-instance`): none has both a PID and a probe that doesn't take the lock.
  - `sysinfo`: slow to compile, and start times only in whole seconds. Linux needs no crate (`/proc`).
  - `process-wrap`, `daemonize`, `fork`: none handles leaving a Windows job.
  - `tokio-graceful-shutdown`, `tokio-graceful`, `async-shutdown`: no per-stage deadlines or ordering.
  - Task-graph runners (`dagrs`, `dagx`, `dag-flow`): no soft ordering and no per-stage deadlines. Not needed for the graph either: sorting the stages and finding the longest chain is about 30 lines.
  - `ctrlc`, `signal-hook`: narrower than `tokio::signal`.
  - `etcetera`, `dirs`: no per-app layout matching the apps' folders today, and neither gives the chosen macOS layouts.

## Constraints

- Layout follows `crates/beals` and beals-files: workspace lints, edition, `mise run test` and `mise run lint`. `unsafe_code` is denied workspace-wide and allowed only in per-OS platform files.
- The build starts after beals-files is merged, so the shared `Cargo.lock`, `mise.toml` and root config are not edited by two sessions at once.
- Light process: port the apps' tests and add only what the new parts need.

## Testing and CI

- **Ported unit tests:**
  - instance names
  - the config-folder guard, including symlinks and `..`
  - the lock tests (8 plus lghub-rs's 2)
  - `find_exe`, exit descriptions, `is_daemon_process`
- **End-to-end, on all three OSes, with a small test daemon binary in the crate.** It takes the lock, writes its PID, and answers the daemon interface in some trivial way (the builder's choice). Covered:
  - `connect_or_start`
  - exit code 3 after losing a start race
  - `stop_daemon`, `wait_stopped`
  - `force_stop` refusing an unverified PID and killing a verified one
- **Folder layouts:** every layout (Windows, XDG, macOS native) is checked on every OS, by passing the home folder and environment in.
- **Lock-file access, Windows:** the lock file's permission list gives the user's own SID read and write access, not only Administrators. CI runners are elevated, so this checks exactly the condition a normal client needs. The permission-reading code is borrowed from beals-files.
- **Root daemon, Linux:** under passwordless `sudo` in CI:
  - the test daemon runs as root in "act for user" mode
  - the normal user probes it, finds it and stops it
  - the lock, PID and a config file saved through `RealFs` end up owned by the user
  - macOS too if its runners have passwordless `sudo`; otherwise Linux only
- **Plan at runtime:**
  - a soft stage runs after a failed one
  - a hard stage is skipped
  - a stage over its max is abandoned
  - unordered stages overlap
  - the total stays within the worst case
- **Plan at compile time:** compile-fail tests for over-limit, cycle, duplicate and unknown name. The tool is the builder's (`trybuild` checks the message; a `compile_fail` doctest needs no dependency).
- **CI:** the same workflow as beals-files.

## Done when

- Both crates build, and their tests pass on Windows, Linux and macOS in CI.
- A test using lghub-rs's parameters, and another using PCPanel-rs's, produce the instance folders, config folder, lock and PID file names, and endpoint names that the apps' own tests expect.
- PCPanel-rs's 5-stage stop, written as a plan, compiles in a test. Raising the ipc stage to 3 s fails the build with the numbers in the message.
- Each crate has a short README showing how an app passes its parameters.

## Known limits

- macOS `force_stop` keeps a small PID-reuse race, and macOS is tested only by CI.
- macOS `force_stop` can't end a root-run daemon while acting for a user (the proof there is the start time and the real uid, not the lock).
- Folder comparison ignores case on every OS. On Linux it refuses a folder that differs from a real one only by case, which errs on the safe side.
- `LOGOFF_LIMIT` bounds plans on Linux and macOS too.
- Plan durations can't come from a config file (constants only).
- On Unix, endpoint names are only strings until #6. #6 must also let the acting user connect to a root daemon's socket.
- "Act for the invoking user" trusts `SUDO_UID` and `PKEXEC_UID`. This is safe only because the mode applies at effective uid 0, where whoever set the environment was already root.
- Files the app creates outside this crate and beals-files stay root-owned, unless it writes them through `RealFs::with_owner`.

## Left to the builder

- module layout and error types
- the exact parameter types and names
- the user lookup on Unix (`rustix` or `libc`)
- the daemon interface's shape
- the macro's exact syntax and the report's shape
- how a panic in a stage is caught
- `setsid` or a process group
- how the test daemon answers
- the compile-fail test tool
- the README text
