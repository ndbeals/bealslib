# Session follow-ups: unsafe review, its fixes, and the rust-unsafe-review skill

Left over from the 2026-12-17 session that reviewed all the `unsafe` code three times, fixed what was
found (`19d05ac`, then `1c287f2` to `48e8d94`, and `2785f35`), and wrote
`.claude/skills/rust-unsafe-review`. What belongs to the crate for good is in
`2026-12-15-beals-platform-followups.md`; this file holds the rest.

## State

- Everything is merged into `main`. `02d8fac` passed `mise run lint` and `mise run test` on Windows
  (820 passed, 7 ignored).
- `v0.1.10` holds only `19d05ac`, which also removed the public (hidden) `take_traceparent` from
  beals-telemetry. The later fixes are on `main`, not pushed and not in a release.

## Never tried for real

- **Focus, lock, sleep, wake and flash.** Tests send fake messages to the watches' own windows, or call
  the code directly. No real event has gone through: the window event queue, one `Woke` per wake, the
  app id on focus events, the stop message. The ignored `live_*` tests were not run either.
- **The focus hook thread's COM.** That it starts, and ends only after the hook and the callback are
  gone, was checked by reading. Only the poll thread's order has a test.
- **The focus warm-up (`2785f35`).** Tested: it runs before the first message and doesn't delay the
  caller. Not tested: that `start_hook` does it, or what a real first event costs. It does nothing when
  no window is in front as the watch starts. The poll backend has no warm-up, so its first report
  carries the wait.
- **`force_stop` on a daemon we may not end** is tested only through `Process::can_end`.
- **macOS** was never compiled. Linux was only linted, at `6777301`; later changes were not.

## Possible hangs, reasoned and not reproduced

- **A hung Explorer can block the focus watch.** With `FocusFilter::AppWindows`, a focused window that
  the shell cloaked makes the focus thread ask Explorer for the desktop. `Watch::drop` joins that
  thread, so it would wait too.
- **`Watch::drop` on a window or focus watch.** Both stop with a thread `WM_QUIT`, which a modal loop
  loses. If the app's callback runs one as the watch is dropped, the thread may never end and the drop
  never return. Whether the loop inside a COM call (the `beals-windows` thread is an STA) loses it too
  is unknown. The session and flash watches post to their own window instead, which would fit here.

## Numbers to treat with care

- The first focus read was timed at 11 to 118 ms (median 40), later ones at 0.3 ms, with other builds
  using all of the CPU. On a quieter PC one first read took 7 ms. Nobody timed it on an idle one.
- The speedups of `app_windows` and of the thread gauge were not measured after the change. The costs
  before it came through PowerShell, which makes them look higher.

## When an app moves to these crates

- **The new lints will fail on existing code.** The `rust` template now denies undocumented `unsafe`
  blocks and more than one operation per block. alt-tab, PCPanel-rs and lghub-rs have about 460
  `unsafe` blocks between them, and nobody checked how many break the rules. Plan that work with the
  move, or start with the lints at `warn`.
- **Threads need COM of their own** for app ids and desktops in `app_windows` and `facts`. Borrowing
  another thread's multithreaded apartment used to work and no longer does.
- **A focus callback can't start single-threaded COM** on its thread any more.
- **`Woke` comes once per wake.** Look for code that counted on the repeats.
- **Process gauges have gaps** instead of zeros when a read fails. Look at dashboards and alerts.
- **Use `Watch::is_running()`.** A watch ends when its callback panics, and nothing else says so.

## The skill

- Its one real use was the `fixes` focus, by the agent that wrote it. The wording changed after that
  (`5e4c913`), and the new wording and the other focuses are untried.
- Claude Code shows the focus names as a hint but can't complete them with Tab
  (anthropics/claude-code#100446).
- It exists only in this repo. The `ai-coding` and `rust` templates don't carry it to the apps.

## Seen once

- `mise run lint` failed with E0786 and E0463 (unreadable metadata for `regex` and `beals`) while the
  PC was overloaded, and passed unchanged on the next run. The cause wasn't looked for. If it comes
  back, suspect sccache or low memory first.
