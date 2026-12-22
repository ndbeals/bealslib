# Fixes found by the first switch: session follow-ups

What was left on 2026-12-22, after the work in [the plan](2026-12-22-app-switch-fixes.md) was merged and pushed
(`c0f3b54`, after v0.2.0, no tag). Each crate's own limits are in its `2026-12-15-*-followups.md`; this file has the
rest, and points at the checks that wait for the owner.

## Needs the owner

- **Run it on Windows:** `mise run lint` and `mise run test`, above all `cargo nextest run -p beals-ipc message`.
- **The elevated lock check**, by hand on Windows: steps in
  [the instance follow-ups](2026-12-15-beals-instance-daemon-followups.md) ("To check by hand on Windows").
- **The real-server test** `live_server_accepts_a_batch`: command in
  [the telemetry follow-ups](2026-12-15-beals-telemetry-followups.md).
- **Tag a release** once those are fine. No tag has these fixes yet, and alt-tab needs one.
- **Allow `beals-ipc` to use the `windows` crate directly?** `platform/timed_windows.rs` declares five kernel32 functions
  by hand only because the job allowed no new dependencies.

## Not verified

- **None of it was run on Windows or macOS by this session.** Windows was type-checked from Linux, except
  `beals-telemetry` with `delivery` (it needs a C cross-compiler). macOS wasn't compiled.
- **CI's result wasn't looked at by this session.** Its macOS job did find a bug in `ask` and `answer` (a timeout of more
  than about 24 days failed), fixed afterwards in `c60b7f1`. The Windows job's result is not recorded here.
- **alt-tab was only read, never built against this.** The settings suggested for it in
  [the upgrade notes](2026-12-17-upgrade-notes.md) weren't tried in it.
- **That Windows sees an elevated process's lock as held** comes from reading, not from a run.

## Cut corners

- **No separate review** of the rest: only the author read the diff. The unsafe code in `platform/timed_windows.rs`
  (overlapped I/O, `CancelIoEx`) has had an unsafe review since (2026-12-22). Its two findings are fixed and the fixes
  reviewed: see [the ipc follow-ups](2026-12-15-beals-ipc-followups.md). The fixes have not been run on Windows.
- **Item 5's test** (`spool.rejected`, `spool.auth_failures`) was first seen to fail as a compile error, not as a wrong
  value.

## Small limits not written down elsewhere

- Two processes on one spool: while one still counts it, the size cap can be passed by what the other wrote.
- `answer` limits reading and writing, but not the time the app's `reply` takes. After `ask` times out, the server isn't
  told to stop, so the request may still take effect.

## This machine

- The disk quota ran out during the work, which stopped every command for about 10 minutes. The disk is still 96% full
  (5.4 GB free), so a full build may hit it again.
