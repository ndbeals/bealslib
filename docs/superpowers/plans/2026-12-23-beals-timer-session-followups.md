# beals-timer: session follow-ups

What was left on 2026-12-23, after `40ff400` moved the crate here from tavo and `0e1d087` fixed two bugs in its Windows
part. A release must have `0e1d087`: without it a leaked sleep can hang the next wait on Windows.

## Open

- [ ] **Switch tavo to it.** Needs a tag with `0e1d087` (v0.3.10 has no `beals-timer`). What changes in tavo is in
  [the upgrade notes](2026-12-17-upgrade-notes.md), "Past v0.3.10". tavo still has its own copy, whose macOS timer never
  works and whose Windows timer has the two bugs.
- [ ] **Run the tests on a real Windows PC:** `cargo nextest run -p beals-timer`. CI does so too, on a push to `main`.
- [ ] **Run the tests on a Mac.** They were only built and linked. That the timer failed there before, and works now, is
  read from the source of XNU and mio.
- [ ] **A wait may end slightly early on Windows.** Not seen and not ruled out: nothing compares the clock after the OS
  timer fires, and the tests allow it (4.5 ms for a wait of 5, 39 for 40). If a real PC shows it, wait again for what is
  left in `Timer::sleep`; that can add a short second wait.
- [ ] **`Timer::new` and `try_new` panic outside a Tokio runtime with I/O on Linux and macOS, but not on Windows.** It is
  in the docs, but an app written on Windows only finds out elsewhere.

## Not verified

- **The Windows part ran only under Wine** (Debian's, in a container that is gone), built for `windows-gnu`. For
  `windows-msvc` it was only linted. Wine says little about timing.
- **The threadpool rules come from memory, not from Microsoft's docs:** above all that the wait object may be closed while
  a callback that called `DisassociateCurrentThreadFromCallback` is still waking a task. The Wine test does that and
  passes.
- **`short_sleeps_beat_the_coarse_windows_tick` proves nothing while another program has raised the tick rate:** a
  plain Tokio sleep could pass then too.
- **No latency or CPU use was measured**, on any OS. `0e1d087` adds one more stop of the timer before each wait on Windows.
- **The whole workspace's lint and tests last ran on `40ff400`.** For `0e1d087` only this crate's did.
- **tavo with these crates was only type-checked for Windows**, at `40ff400`, without `tavo-gui`. Of its tests only
  `tavo-config`'s 43 ran.

## Decided

- macOS keeps `libc` for its events, as `rustix` can't set `NOTE_CRITICAL`. `NOTE_LEEWAY` went: with zero it does nothing.
- A wait is at most 100 years, then it ends.
- tavo's `HotpathRuntime` stays in tavo.
