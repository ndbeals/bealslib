# beals-golden follow-ups

Found while building and reviewing `crates/beals-golden` (plan: `2026-12-15-beals-golden.md`). Check this file before changing the crate.

## Deferred minors from the final review

None of these block use. Fix them before the apps adopt the crate if you want the sharper messages.

1. **Empty markers corrupt the file.** An empty `start` or `end` (or an empty `end` right after `start`) makes a zero-width region, so with the env var set every run inserts `fresh` again. Fix: `assert!(!start.is_empty() && !end.is_empty())` at the top of `check_region_with`.
2. **Missing file in `check_region` reports a missing marker.** A wrong path sends you looking for markers. Fix: panic with "file not found" when the read is `NotFound`. `missing_file_region_panics` only checks the path, so it still passes.
3. **`#[track_caller]` stops early.** Panics from the `missing` closure, `read_lf` and `write` point into `lib.rs`, not the caller's test. Only the stale-file panic points at the caller. Fix: make `missing` a `#[track_caller]` fn and add the attribute to `read_lf` and `write`.
4. **The public functions never run in a test.** `check` and `check_region` have `no_run` doc examples only, so the `var_os(var).is_some()` wiring is untested. Fix: call each once with a never-set variable name on a current and a stale file. That sets no env var, so nothing races.
5. **A region rewrite turns every CRLF in the file into LF**, not only the region (the whole file is normalised before the rewrite). Under `core.autocrlf` or `text=auto` this makes no git diff. Fix: say so in the `check_region` docs. Optionally add a CRLF region test.
6. **Whitespace-only differences look identical.** The panic prints two lines that differ only in trailing spaces or tabs. Optional: print them with `{:?}` when they match after `trim_end()`.

## Rulings and shortcuts

- **`fresh`, `start` and `end` are normalised from CRLF to LF** (fix `33b85c0`). The spec says the file is "written exactly as `fresh`"; a `fresh` with CRLF is now written as LF. This avoids rewriting the file on every run when `fresh` came from `include_str!` on an autocrlf checkout. Cost if wrong: a golden file that must hold CRLF can't be written.
- **An empty env var counts as set** (`var_os(..).is_some()`), as the plan pins. `APP_UPDATE=` with an empty value rewrites.
- **Writes are not atomic** (`fs::write`). Fine for repo files git can restore.
- **A BOM or non-UTF-8 golden file** panics with "cannot read {path}". Not handled further.
- `first_difference` ends with an unreachable `"no difference"` fallback. Harmless.

## Not done (out of scope per the spec)

- **No app uses the crate yet.** Switching the six hand-copied tests is a separate request:
  - lghub-rs: `schema_files_are_current`
  - PCPanel-rs: the schema file and the name lists
  - alt-tab: `docs_list_every_setting` (the `check_region` shape)
- **beals-config Task 7** (`schema_is_current`, `BEALS_CONFIG_UPDATE_SCHEMA`) is the first bealslib user. Its plan's owner switches it when that task is built (`2026-12-15-beals-config.md`).
- **`docs/candidates.md` still lists #2 without a "built" mark.** The file is shared between sessions, so I left it.
- **Not run:** the full workspace `mise run test`, `lint` and `build`; the crate on Linux or macOS (CI covers all three); and any test on `main` after the merge. Only `-p beals-golden` ran, on Windows, on the branch before the merge: 15/15 tests, 2/2 doc tests, clippy and fmt clean.
