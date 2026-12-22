# The CLI's TOML merge on beals-config: session follow-ups

What was left on 2026-12-22, after the merge moved to `beals-config` (`e0b205b` in v0.2.2, `86213ee` in v0.3.0). What it does differently now is in [the config follow-ups](2026-12-15-beals-config-followups.md)
("Follow-ups"); this file has the rest.

## Fixed bug

- Done (2026-12-22): **`ensure_writable` as root on Linux** (`crates/beals/src/engine.rs`). It opened the file for append,
  which root may do to a `0444` file, but `RealFs` then refuses it. So `execute` could stop after it wrote other files.
  It now asks `beals_files::refuse_read_only` first, the check `RealFs` itself makes, for `execute` and `DryRun`. Never
  run as root: the tests look at the reason given, which showed that only the OS had refused before.

## Known limits

- **Comments at the end of a line can go without a note.** `comments_lost` only looks at whole-line comments. It
  matters for a part that is written anew, and for a table that becomes a value.
- **On a first `apply` (no base), a template comment that doesn't come along isn't reported**: that note needs a
  base. No case was seen after the last fix.
- **On a tie of CRLF and LF lines the CLI now writes CRLF.** Done (2026-12-22): `mixed_line_endings_survive_update` pins it.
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
  tables whose sections are apart, and a NaN `Value` equals itself. Done (2026-12-22): it is in
  [the upgrade notes](2026-12-17-upgrade-notes.md). Building an app against it is still open.

## Cut corners

- Done (2026-12-22): **`patch_from_template`'s text merge is tested in `beals-config`**
  (`a_value_the_template_changed_is_merged_as_text` in `cli_rules.rs`), and the README describes it and `keep_endings`.
- **`patch_from_template` skips the check that `toml_edit` can write the file back unchanged.** The CLI reads the
  result back and compares its values, but not the text around them. Another caller has to read it back too; the README says so (2026-12-22).
- **No separate review:** only the author read the diff.

## Should CLI code become a crate?

Evaluated the same day: no, nothing has a second user in alt-tab or PCPanel-rs. lghub-rs and tavo weren't checked out,
so they weren't looked at, and either could change that.

- **`merge/` is the first candidate**, once an app has to update a text or JSON file that its user also edits.
- **`DryRun` belongs in `beals-files`** if an app needs it. It lacks `list`, `remove`, `write_new` and deleting.
- **alt-tab has its own line-ending code** (`../alt-tab/crates/alt-tab-core/src/config/document.rs`): one CRLF makes the
  whole file CRLF. `beals_config::keep_endings` could replace it.
- Done (2026-12-22): [the semver follow-ups](2026-12-17-beals-semver-followups.md) no longer say that `write_version` is
  not an atomic write.
