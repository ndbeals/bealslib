# beals-golden: design

2026-12-15. Status: draft, awaiting approval. Candidate #2 in [candidates.md](../../candidates.md).

## Intent

Each of the three apps hand-copies a test that checks a generated file is current and rewrites it when an environment variable is set. There are six copies in two shapes. `beals-golden` holds one copy, so a fix (CRLF handling, a clearer failure message) is made once.

## Goals

- A new crate, `crates/beals-golden`, that apps use as a dev-dependency. It has no dependencies and comes with workspace lints, MIT and `publish = false`.
- `check(path, fresh, var)` covers the whole-file shape: the lghub-rs and PCPanel-rs schema files and the three name lists.
- `check_region(path, start, end, fresh, var)` covers the region shape: alt-tab's `docs/config.md` tables between two markers.
- Each test names its own environment variable, so the apps keep `LGHUB_UPDATE_SCHEMA` and the others, along with the `mise run schema` tasks that set them.

## Non-goals

- Switching the apps or the beals-config plan to it (see Users).
- Snapshot features: inline snapshots, review tools, a diff library.

## Anti-goals

- A golden file that is rewritten silently in a normal test run. Without the variable, the check never writes.
- A failure that only says "not equal" with two 500-line JSON strings. It must point at the line.

## Approaches

| | Shape | Why / why not |
|---|---|---|
| **A (chosen)** | Our own ~40 lines | No dependency. A variable per test, as the apps do now. Covers both shapes. |
| B | `expect-test` (`expect_file!`) | One global `UPDATE_EXPECT` rewrites every expectation in the run. It has no region mode, and every app would have to rename its variable and its mise task. |

## Behaviour

Source: lghub-rs `schema_files_are_current` (`../lghub-rs/crates/lghub-ipc/src/schema.rs:418-435`, canonical) and alt-tab `docs_list_every_setting` (`../alt-tab/crates/alt-tab-core/src/config/options.rs:937-960`).

`check`:

- Reads `path` and turns CRLF into LF. A missing file reads as empty, so the first run fails with the rewrite hint.
- If it equals `fresh`, it passes without writing (the file's modified time stays).
- If it differs and `var` is set to any value, as the apps check it now, it writes `fresh` as given (LF) and passes.
- If it differs and `var` is unset, it panics. The message gives the path, the first differing line number with both versions of that line, and `run with {var}=1 to rewrite it`.

`check_region`:

- Same rules, but only the text between the first `start` and the first `end` after it changes. The markers and everything around them are kept.
- A missing marker always panics, even with `var` set, because it means the file was edited by hand.

`path` is `impl AsRef<Path>`. Callers pass `concat!(env!("CARGO_MANIFEST_DIR"), "/...")`, as the apps do now.

## Users

- **bealslib now:** none. `renders_both_ways` checks properties of the output and the `*_are_golden` tests in beals-instance compare inline strings, so neither reads a file.
- **beals-config:** its plan's Task 7 `schema_is_current` (`BEALS_CONFIG_UPDATE_SCHEMA`) is the first user. It isn't built yet, so the plan's owner switches it at that point. beals-config generates no docs.
- **Apps:** the six tests listed in Intent, as a separate request.

## Done when

- About 6 unit tests on temp files pass on Windows, Linux and macOS. They cover: equal; stale without the variable (panics, names the line); stale with it (rewritten, passes); a missing file; CRLF on disk counting as equal; a region rewrite that leaves the text outside it unchanged; a missing marker panicking even with the variable set.
- A `no_run` doc example on each function.

About 1 hour.

## Left to the builder

Exact panic wording, the helper names inside the crate, and whether the tests set the variable through a private flag argument (preferred, since setting process env vars races in parallel tests) or through `std::env`.
