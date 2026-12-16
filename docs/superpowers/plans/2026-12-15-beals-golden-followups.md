# beals-golden follow-ups

Found while building and reviewing `crates/beals-golden` (plan: `2026-12-15-beals-golden.md`). Check this file before changing the crate.

## Review minors: all six fixed

Fixed in the branch merged after `a5031ee`, each with a test: empty markers panic; a missing file in `check_region` says "file not found"; `#[track_caller]` reaches the marker panic (`read_lf` and `write` carry it too); the public `check` and `check_region` run in a test with a never-set variable; the CRLF-to-LF rewrite of the whole file is documented and tested; a whitespace-only difference prints both lines quoted.

## Test gaps left by the minors pass

- **`#[track_caller]` on `read_lf` and `write` has no test.** Only the marker panic is checked for pointing at the caller. A read or write error would have to be forced (an unreadable path), which isn't portable.
- **`marker_panic_points_at_the_caller` swaps the process-wide panic hook** for a moment, keyed to its own thread. Under nextest (one process per test) that is safe. Under plain `cargo test` a panic message from another test thread could be swallowed in that window. Test results are unaffected.
- **`region_with_crlf_file_passes_and_rewrite_normalises_the_whole_file` was not mutation-checked.** It passed before any code change, as it pins existing behaviour.
- **The file-exists check in `check_region` uses `Path::exists`**, so a path that exists but can't be read still reaches `read_lf`'s "cannot read" panic. That is the intended message; a broken symlink reads as "file not found".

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
