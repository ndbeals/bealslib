# Improvements from adopting bealslib in tavo

Status: approved 2026-12-17.

**Why:** tavo adopted bealslib at `v0.1.2` and had to work around some gaps, or lost behaviour it had
before. This closes those gaps, so tavo can delete its workarounds.

**Goals:** the items below, each with a test where it changes code. **Non-goals:** changing tavo,
or releasing (the owner runs `mise run release-minor`: the `Daemon` trait changes, so 0.2.0).

## Design

1. **`stop_plan!`: `rest_of_limit`.** `rest (ms(2500), rest_of_limit, after [ipc])` is guaranteed
   2.5 s, which the build checks as before, and may run until `limit` after the plan started. Any
   number of stages may have it, side by side. A stage after one (`after` or `needs`) is a compile
   error, since it could be left with no time. The deadline never passes `LOGOFF_LIMIT`.
2. **Holding the session end.** `Shutdown::request_holding(reason, hold)` requests the shutdown and
   keeps `hold` (any `Send` value) until `Shutdown::finished()`, which the app calls after its plan
   has run and before it drops the session `Watch`. A hold that comes after `finished` is dropped
   at once. The OS side of a `Hold` already stops waiting at `ENDING_HOLD_LIMIT`. `Sleeping(hold)`
   needs no API: the app moves the hold into its async task. The README shows both.
3. **Log-off.** Docs only: on Windows, `on_os_signals` can't be relied on for log-off and shutdown.
   Windows doesn't send those console events to a process that loads `user32.dll`, and ends
   interactive programs before it sends them. Apps need `SessionEvent::Ending`.
4. **Final newline.** A changed file that had no final newline still has none (`ConfigFile::patch`
   and the free `patch` and `patch_from`). New files (from `""`) still end with one.
5. **`ConfigFile::PROGRAM`**, default `"the program"`, names the program in the newer-version error.
6. **`string_type!(Type in Marker, rule, parse)`** implements `FileType` for a type with `Display` that
   parses itself from a string. `rule` is a `StrCheck`: it gives both the shape and the error text.
   `parse` takes `&str` and gives an `Option`.
7. **`ensure_compatible` returns the app's reply.** `Daemon` gets `type Info`, `info()` and
   `protocol_of(&Info)` in place of `protocol()`. Breaking.
8. **`Hooks::calls_per_connection()`**, default 16; 1 answers one call at a time, in order. The span
   is already settable: `Hooks::span` may return `Span::none()`.
9. **Tags.** Already done (`v0.1.9` and later match the workspace version; the release tasks push
   `main` with the tag). The READMEs' `tag = "v0.1.0"` examples are brought up to date.
10. **`windows` version** goes in the `beals-platform` README.

## Approaches considered

- **1:** a bare `(..)` has no guaranteed minimum for the build to check. Working out how much to keep
  back for later stages is more code for a case nobody has.
- **2:** a `watch_session` wrapper in `beals-daemon` would tie it directly to `beals-platform` and
  to one way of handling events.
- **7:** handing back the reply beside the version needs the same associated type.
- **8:** an options struct for `serve` would break every caller for one number.
