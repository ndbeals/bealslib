# Tavo adoption improvements: follow-ups

What the session that built `2026-12-17-tavo-adoption-improvements.md` left open. All of it is merged
into `main` (merge `49d70f6`); lint, 784 tests and the build passed there at `5e4c913`.

## Needs the owner

- [ ] **Not released or pushed.** The `Daemon` trait changed (`protocol` became `Info`, `info` and
  `protocol_of`), so the next release is 0.2.0: `mise run release-minor`. It pushes everything
  unpushed on `main`, other sessions' commits included (27 when this was written).
- [ ] **Leftover worktree:** `.claude/worktrees/tavo-improvements` and branch `feat/tavo-improvements`
  are merged and can go.

## Not done

- Done in tavo (it pins `v0.1.9`): it holds `Ending` until its stop plan has run, and `Sleeping` until
  the lights are written; the fixed 500 ms wait is gone.
- **Two wishes in tavo's own notes were not in the list this session worked from:** a helper for
  machine-written serde files (atomic write, a bad file moved aside), and stable names on `KeyRule`
  and `StrCheck`, so tavo's round-trip test needn't match their message text.

## Not verified

- **No real log-off, shutdown or sleep.** The README example of `request_holding` compiles against a
  stand-in `beals_platform`. The real `Watch`, `Hold` and `Shutdown` now run together in a test
  (`0ffdf40`), but the end of the session there is a message the test sends to its own window.
- Done (`0ffdf40`): a test shows why to call `finished` before dropping the `Watch` (the drop waits for
  the hold, or for its limit).
- **That `on_os_signals` misses log-off** comes from Microsoft's `SetConsoleCtrlHandler` and
  `HandlerRoutine` pages, not a test. The `user32.dll` note there names Windows 7 to 10, not 11, and
  neither page covers a windowed process without a console.
- **Tavo was not built against the new code.**
- **Tests for new APIs were only seen failing to compile**, not failing on behaviour, and no mutation
  check was done. The final-newline tests did fail on behaviour first.
- Done (`851451d`): `string_type!` without `in Marker` has a test. Its doc example is still `ignore`.

## Shortcuts and limits

- **`rest_of_limit` can pass `limit` slightly.** A stage always gets its guaranteed time, so if earlier
  stages start late (a stalled runtime), it ends late too. Plain stages already behaved that way.
- **`rest_of_limit 'a` compiles** and means the same: the macro needs a variable to count the keyword.
- **`string_type!` describes only its `StrCheck`.** When the type's parser is stricter (tavo's ids refuse
  `con`), `check_field` and the shape still allow the value; reading the file refuses it. The macro's
  docs and the README say so since `763242f`.
- **`calls_per_connection` counts lines**, so a batch takes one slot. With 1, a slow call also holds up a
  `daemon.shutdown` sent after it on the same connection.
- Done (`3f1f7e4`): a test checks the `windows` versions that the `beals-platform` README names.
- Done (`dee324a`): `mise run build` warned that `beals-ipc` doesn't use `tracing`.

## Process

- No separate reviewer read the branch; I reread part of the source diff myself.
- Building started right after the plan was written, without a pause for the owner to read the plan.
