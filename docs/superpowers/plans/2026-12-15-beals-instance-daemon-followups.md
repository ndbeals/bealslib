# beals-instance and beals-daemon: follow-ups

Possible later work, not part of the first build. Design: [../specs/2026-12-15-beals-instance-daemon-design.md](../specs/2026-12-15-beals-instance-daemon-design.md).

- **`#[derive(StopPlan)]` as an alternative to `stop_plan!`.** Stages become struct fields with `#[stage(max = "...", after(...))]`.
  - Gains: better editor support, a compile error for a stage left out, errors pointing at the stage for name mistakes and cycles.
  - Costs: a `beals-daemon-macros` crate (`syn`, `quote`), one generic per stage or boxed futures, about a day.
  - It can sit on top of the same compile-time check function, so nothing is thrown away.
- ~~**beals-files uses beals-instance's user SID**~~ Done: both use `beals-platform` (candidate #8).
- **alt-tab switches** from its `Local\\` mutexes to the file lock, with one stem per role: switcher and settings.
  - Its folders (`%APPDATA%\\alt-tab`, `%LOCALAPPDATA%\\alt-tab`) are not the `directories` layout (`...\\alt-tab\\config`, `...\\data`). It needs a folder override in `beals-instance`, or a one-time move.
  - It treats an admin-held mutex as running. Check that the file lock gives the same result.
- **Plan durations at runtime** (from config), if an app ever needs them. It would be a runtime-checked builder next to the macro.

## Found while building it (2026-12-16)

Open items from the implementation and its reviews. Both crates are merged (PRs 3 and 4); none of these block them.

### Security, root acting for a user

- **`force_stop` trusts a PID file the user owns.** In "act for user" mode the user owns the lock and PID files, so they can write any PID and set its modified time. A root `force_stop` then kills any process with the same exe name (for example another user's instance). Fix: decide from the lock holder, not from the user-controlled file. Existed before the symlink fix.
- **Root still reads some user paths by path** in `beals-daemon/src/force.rs`, `beals-files/src/watch.rs` and `beals-instance/src/config_dir.rs`. None of them can lead to a write. Check again if one starts to.
- **A user's own symlinked config folder is refused** while a root daemon acts for them (dotfile managers do this). It is documented in the beals-instance README. Decide whether to accept it or add an explicit allow-list.

### API

- **`StartOptions::lock_stem` is public but unused.** Kept on purpose, because it is in the plan's Interfaces block. Use it in `connect_or_start` or remove it before the apps adopt a tag; removing it later is a breaking change.

### Platform limits (documented in the code)

- **Linux:** the start time comes from whole-second `btime`, so it can be up to 1 s early. Kernels before 5.3 have no pidfd, so `force_stop` always refuses with `UnverifiedPid`.
- **macOS:** the PID can be reused between the check and the kill in `force_stop`.
- **Other Unix:** `Proof` is re-exported for every Unix but is only defined for Linux and macOS, so FreeBSD would not compile.
- **Windows lock-file test** accepts Authenticated Users, Users, Everyone or the `LA` alias for the built-in Administrator. It proves the user is not locked out, not that the user has an explicit access entry.

### Test gaps and clean-up

- The `MAX_LINKS` guard in the config-folder walk is untested: `canonicalize` reports a link loop first on Linux.
- `a_lost_start_race_still_connects` does not assert that the loser exited with code 3.
- The Windows `ctrl_close`, `ctrl_logoff` and `ctrl_shutdown` handlers are only compile-checked. A signal handler that fails to register is silently ignored.
- The lifecycle tests use `Home::new`, so they create (and remove) instance folders in the real data folder; an empty `beals-test-daemon/instances` folder stays. The live root test leaves an empty config folder.
- `spawn_detached` adds its `setsid` hook on every call: rebuild the `Command` with `daemon_command` rather than spawning one twice.
- `rust-toolchain.toml` has `components = ["rust-src"]` so the `trybuild` snapshots match on every OS. Their `.stderr` files quote lines of `beals-daemon/src/plan/check.rs`; if its panic calls move, regenerate them with `TRYBUILD=overwrite`.
- The first macOS CI run of PR 3 was cancelled after exactly 15 minutes for an unknown reason; the re-run passed in about 3.5 minutes. If it recurs, look at that job.

### Not in this plan, by design

- Switching PCPanel-rs and lghub-rs onto these crates.
- IPC (candidate #6) and autostart registration (candidate #10).
- Cutting the version tag.
