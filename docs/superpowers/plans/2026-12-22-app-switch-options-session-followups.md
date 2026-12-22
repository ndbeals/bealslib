# Options for switching an app: session follow-ups

What was left on 2026-12-22, after the work in [the plan](2026-12-22-app-switch-options.md) was merged and pushed
(`dc36526`, no tag). Each crate's own limits are in its `2026-12-15-*-followups.md`; this file has the rest.

## Needs the owner

- **Tag a release.** alt-tab needs a tag that contains `dc36526`. Four public structs have new fields, so a full
  struct literal stops compiling ([the upgrade notes](2026-12-17-upgrade-notes.md)).
- **Look at CI for `dc36526`.** Nobody has. It is the first run of the new Windows code and tests. The macOS job
  of the commit before (`672feb3`) failed only because GitHub gave it no runner.

## Not verified

- **Nothing new ran on Windows or macOS.** Windows was type-checked and linted with the `gnullvm` target, except
  `beals-telemetry`'s `delivery` feature, which wasn't even type-checked there. macOS was not compiled.
- **No Explorer restart was tried.** The list of errors in `beals-platform`'s `kept::server_gone` is a judgement
  from their names and documentation.
- **alt-tab was only read, never built against this.** The settings in the upgrade notes come from its source at
  `bcb8c42`.

## Cut corners

- **Tests were not always seen to fail first**, which the request asked for. Only `beals-instance`'s were run
  before the code (they didn't compile). In the other crates, tests and code were written together.
- **No review.** Nobody but the author read the diff, the new COM lifetime in `FactsReader` (`list.rs`) included.
  An unsafe review of that file is worth doing before the tag.
- Three `use` lines in existing test modules changed (`list.rs`, `readable.rs`). No existing test did.

## Small limits not written down elsewhere

- `Files::PerRun`: a log message with line breaks that is written at midnight can be split over two days' files,
  because `Daily` picks the day per line.
- `Files::PerRun`: if the readable file can't be opened, the warning says "could not create the log directory"
  (`LogError::Dir` is reused, so that no public variant was added).
- `Files::PerRun`: if the folder of a running process is deleted (by hand, or by another process because this one
  logged nothing for longer than `keep_days`), the files in it are lost, and so are lines written to a file that
  is still open. The next file it opens, at the latest on the next day it logs, makes the folder again.
- `watch_files` reads the listed folders again after each wake-up. Nobody measured that with a very large folder.
