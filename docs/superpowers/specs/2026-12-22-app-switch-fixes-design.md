# Fixes found by the first switch: design

Fourteen problems found while moving an app onto the crates (`v0.1.15`), still there in `v0.1.16`. The request was
the approved design; this says what was decided where it left room. Plan:
[2026-12-22-app-switch-fixes.md](../plans/2026-12-22-app-switch-fixes.md).

An app that changes nothing sees no difference, except where the
[upgrade notes](../plans/2026-12-17-upgrade-notes.md) say so. Constructors keep their signatures.

## `beals-telemetry`

1. **`off` and `keep_unsent`.** `<PREFIX>_TELEMETRY=off` turns off one run. With a `Delivery` that has `keep_unsent`,
   it leaves the spool alone, usable endpoint or not. `delivery: None` is how a user opts out, and purges.
2. **Empty `data_dir`.** Nothing is purged, no spool is opened, no install ID is written (`install_id` fails with
   `InvalidInput`). Delivery then counts as unusable, with a warning.
3. **Opening the spool** only makes its folders. The `.tmp` sweep and the first count happen in the first `put`, on an
   export thread, under the lock that the cap is checked under. Until then `spool.bytes` reports nothing. Purging for a
   user who opted out stays on the caller's thread: it must be done when `start` returns, and it happens once.
4. **Room for new batches.** When a batch doesn't fit, the oldest refused files (by the time they were refused) go until
   it does. If deleting all of them wouldn't be enough, none goes, and the batch is turned away.
5. **Counters** `spool.rejected` and `spool.auth_failures`, registered by the process that sends.
6. **Half full** is one warning per process. Turning batches away already warns.
7. **Panic locations** keep the crate's folder for a registry, git or `crates/<name>/src` path. The last marker counts,
   and for `crates/<name>/src` that `src` must be the last one, so that nothing before the shortest safe part is kept.
8. **An unusable log folder** loses the local files only, if there is a spool to send from.
   `Telemetry::lost_files() -> Option<&io::Error>`. "Unusable" includes a folder whose files can't be opened.
9. **Log filter.** Valid directives count, invalid ones are named once on stderr. `Readable::level_adds`.
10. `spool.bytes` has the unit `By`; an ignored `live_server_accepts_a_batch`.

## `beals-config`

11. **`#[file(edit_variants)]` and `#[file(match_by = "key")]`** on a list field (`match_by` turns the first on).
    `Shape::List` gets `variants: Option<VariantMatch>`. Items with the same `match_by` value are the same item, whatever
    their kind, if the value is there once on each side. What is left between two matched neighbours pairs by position
    only when it is exactly one old and one new item.
12. **`#[file(blocks)]`** on a list field is `Layout::Blocks`: a new list is written as `[[name]]` blocks, also when its
    items are tagged.

## `beals-instance` and `beals-ipc`

13. What a normal process gets for a lock of an elevated one, and what an app does with an error it can't read past.
14. `beals_ipc::ask` and `beals_ipc::answer`: one length-prefixed message each way, with one time limit and a maximum
    size, without tokio and without a thread.
