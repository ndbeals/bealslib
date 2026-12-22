# The CLI's TOML merge on beals-config: session follow-ups

What was left on 2026-12-22, after the merge moved to `beals-config` (`e0b205b`, `86213ee`; in local `main`, no
tag). What it does differently now is in [the config follow-ups](2026-12-15-beals-config-followups.md)
("Follow-ups"); this file has the rest.

## Possible bug, not reproduced

- **`ensure_writable` as root on Linux** (`crates/beals/src/engine.rs`): it opens the file for append, which root may
  do to a `0444` file, but `RealFs` then refuses it (`refuse_read_only` in `crates/beals-files/src/fs.rs`). So
  `execute` could stop after it wrote other files, which its check is there to prevent. Older than this work, and
  found by reading. A fix would refuse a read-only file in `ensure_writable` too. Its test only shows the bug when
  run as root.

## Known limits

- **Comments at the end of a line can go without a note.** `comments_lost` only looks at whole-line comments. It
  matters for a part that is written anew, and for a table that becomes a value.
- **On a first `apply` (no base), a template comment that doesn't come along isn't reported**: that note needs a
  base. No case was seen after the last fix.
- **On a tie of CRLF and LF lines the CLI now writes CRLF.** No CLI test pins that.
- `Doc::new_comments` renders the whole file once for every key or section it copies. Fine for config files, slow
  for a very large one.

## Not verified

- **`beals update` was never run on a real project** with the new merge, only its tests and a comparison.
- **The comparison of the old and new merge isn't committed.** It took versions of `mise.toml`, `Cargo.toml` and other
  TOML files from this repo's, alt-tab's and PCPanel-rs's git history, in all roles. The last run covered 1 in 23
  combinations (about 13,400 merges): no errors, 959 with other values, 842 with other notes, and otherwise only
  another order of lines. The old merge is `crates/beals/src/merge/toml.rs` before `e0b205b`.
- **Those 959 weren't each explained.** All have a template with an inline table in it, and the samples read were
  inline tables merged by key, but nothing checked that this is the cause every time. Only samples of the 842 were
  read, from earlier runs.
- **Nothing was run on Windows or macOS.**
- **No app was built against it.** What an app can notice: `patch` and `patch_from` treat `Shape::Any` values
  differently (a changed form is replaced, a new `{ }` stays on one line), `patch_from` copies more comments and
  tables whose sections are apart, and a NaN `Value` equals itself. Not in
  [the upgrade notes](2026-12-17-upgrade-notes.md) yet.

## Cut corners

- **`patch_from_template` has no test of its text merge in `beals-config`**: `cli_rules.rs` passes a `merge_text` that
  always gives `None`. The CLI's `merge_toml.rs` tests cover it. The README doesn't mention the function, nor
  `keep_endings`.
- **`patch_from_template` skips the check that `toml_edit` can write the file back unchanged.** The CLI reads the
  result back and compares its values, but not the text around them. Another caller has to read it back too.
- **No separate review:** only the author read the diff.

## Should CLI code become a crate?

Evaluated the same day: no, nothing has a second user in alt-tab or PCPanel-rs. lghub-rs and tavo weren't checked out,
so they weren't looked at, and either could change that.

- **`merge/` is the first candidate**, once an app has to update a text or JSON file that its user also edits.
- **`DryRun` belongs in `beals-files`** if an app needs it. It lacks `list`, `remove`, `write_new` and deleting.
- **alt-tab has its own line-ending code** (`../alt-tab/crates/alt-tab-core/src/config/document.rs`): one CRLF makes the
  whole file CRLF. `beals_config::keep_endings` could replace it.
- **Out of date:** [the semver follow-ups](2026-12-17-beals-semver-followups.md) say `write_version` is not an atomic
  write. It goes through `Fs::replace` now, which is.
