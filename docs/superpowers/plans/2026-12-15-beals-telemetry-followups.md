# beals-telemetry: follow-ups

Possible later work, not part of the first build. Design: [../specs/2026-12-15-beals-telemetry-design.md](../specs/2026-12-15-beals-telemetry-design.md).

## Planned work

- **Move alt-tab's `server/` to its own repo.** It waits for the apps to switch to this crate first, so the collector's wire format stays testable against a real client.
- **Process gauges on Linux and macOS.** Only Windows has them; the other two need their own process APIs and a machine to check against.
- **Remove personal data from spans** (a PCPanel-rs follow-up). It needs a look at what each app puts in span fields, which belongs with that app's switch.
- **Delete `beals-otlp-file` once upstream publishes it.** The copy must stay byte-identical until then, so it can be swapped for the crate without a diff.
- **Shared pacing across apps on one PC.** Each daemon paces its own requests; a shared limit needs a lock or a service between processes, which one app on a PC doesn't justify yet.
- **PCPanel-rs trims its stop plan to fit the flush stage.** Its chain is over the budget once a 1 s telemetry stage is added; that is a change in its repo, made when it adopts the tag.
- **alt-tab drops its `local-telemetry` feature** once it runs on this crate. Its old run folders are pruned by `Files::PerRun` (2026-12-22), as the names are the same.
- **Root in a folder another user can change: done 2026-12-22**, by refusing such a folder (`folder.rs`). Root then has no telemetry files there; an owner setting is possible later work, for an app that acts for a user. Never run as a real root process, and the macOS ACL code only runs in CI. What it was: beals-instance and beals-files can act for a user; this crate opens its log and data folders by plain path, so root follows symlinks the user planted. Fix it before an app first uses `ActFor::Invoker`; until then `Options::log_dir` warns about it. The same holds for an app started with `sudo` while `HOME` is kept; which systems keep it wasn't checked. Nor was an elevated Windows daemon with junctions in the user's folder. Found by reading, not tried:
    - A planted file name: both log writers append to any file, `mark_notice_seen` empties one, and the drain sends one to the collector.
    - A planted folder: since `bd751b6`, `prune_rejected` and `purge` (also when telemetry is off) delete only files with the spool's own names there, such as another user's unsent batches.
    - `O_NOFOLLOW` on each file isn't enough: the folder can be the link, and tracing-appender opens the readable log itself.
    - The plan: [2026-12-17-telemetry-root.md](2026-12-17-telemetry-root.md). It is the smallest fix that covers all of it, with no new option: when the process is root, refuse `log_dir` and `data_dir` unless every folder on the way is root's and nobody else can write to it. Check before `purge_spool` and `prune`, and in `init_logging`, `install_id` and `mark_notice_seen`. The cost: root then has no logs in a user's folder.

## Found while building it (2026-12-15)

Minors from the implementation and its reviews. The rest were fixed in the minors wave; these were
looked at and left as they are.

- **Decided: kept as designed. `Options::target_prefix` is a raw string prefix.** `app` also matches `apple`; the spec says "starts with", and matching on a `::` boundary would break apps that pass `app_`. The field's doc says so.
- **Decided: kept as designed. A body the server keeps failing is re-posted every round, with no backoff of its own.** Retry is the spec's rule for 5xx and 401, and `Reject` takes the answers that never change; good files beside it still go out. The `Drainer` doc says so.
- **Decided: kept as designed. `LogError::Dir` and `LogError::File` are never returned.** A lost log folder keeps stderr on purpose (the spec says so); the variants are planned public API, and their docs say what happens instead.
- **Decided: kept as designed. A 3xx answer is classified `Reject`.** The agent doesn't follow redirects (`max_redirects(0)`, so the token can't go elsewhere), so a redirect won't change on a retry; `classify` says so.
- **Real TLS delivery is tested by hand only.** The other tests use a plain-HTTP local server. `live_server_accepts_a_batch` (ignored; past v0.2.0) posts to a real server that the owner names in `BEALS_LIVE_OTLP_ENDPOINT` and `BEALS_LIVE_OTLP_TOKEN`: `cargo nextest run -p beals-telemetry --features delivery --run-ignored only live_server`. Nobody has run it yet.
- **`install_id` can still replace a valid id in one race.** A process that stalls between its last read of a stuck file and the removal can delete an id another process wrote in that gap; plain files can't close it, and it needs a file stuck for 200 ms and a stalled reader at once.
- **A test is still named after an app:** `put_names_match_alt_tab` in `delivery/spool.rs`. The
  2026-12-17 renames covered only beals-config's tests; give it a neutral name in a later pass.

## Run folders and the other options (2026-12-22)

- Tested on Linux. On Windows the crate was type-checked without `delivery` (its TLS library needs a C compiler
  for Windows), and not run. How junctions are treated there was read in std's docs, not tried.
- With `keep_days: None`, nothing limits how much the log folder grows.
- After `start` fails, an app that goes on with `Telemetry::off` logs as `Files::Daily` does, in `log_dir`.
- The tests start a file at local midnight with a made-up clock; no run was left going past a real one.
- Done (past v0.2.0): an invalid value in the level's variable was ignored silently. Its valid directives count now,
  and stderr names the others.

## After a panic (2026-12-22)

- The off-thread log is drained with a marked line that the writer answers. That relies on `tracing-appender` (0.2.6)
  giving its writer each queued line whole; `everything_is_still_recorded_after_a_caught_panic` fails if that changes.
- With a full queue the mark is dropped, and counted in `log.dropped` like a line.
- A panic on an SDK export thread ends that thread, so its signal isn't exported again in this process. The SDK can't
  restart it.
- Without a thread to spare, the hook only gets the readable log written, and the pending records wait for the
  next batch.
- The hook writes the metrics at most every 10 s, and never while an earlier write of them is stuck.
- Not tested: a real process that ends by a panic, and more than 16 panics at once on a healthy pipeline (the ones past
  that aren't waited for).

## Log files, delivery and flush (past v0.4.2)

From the [second architecture review](2026-12-24-architecture-review-2.md).

- An empty `target_prefix` still takes the OpenTelemetry SDK's own events, which can loop. No app has one.
- A process with metrics off deletes the old metrics files only at its next start, not when the day changes.
- `LogError::File` is no longer made. It can go at the next breaking release, and the text of `Dir` can then cover both.
- An endpoint with an invalid port isn't warned about: `ureq` accepts it.
- `flush` without a thread to spare has no test.
