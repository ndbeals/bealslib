# beals-telemetry: follow-ups

Possible later work, not part of the first build. Design: [../specs/2026-12-15-beals-telemetry-design.md](../specs/2026-12-15-beals-telemetry-design.md).

## Planned work

- **Move alt-tab's `server/` to its own repo.** It waits for the apps to switch to this crate first, so the collector's wire format stays testable against a real client.
- **Process gauges on Linux and macOS.** Only Windows has them; the other two need their own process APIs and a machine to check against.
- **Remove personal data from spans** (a PCPanel-rs follow-up). It needs a look at what each app puts in span fields, which belongs with that app's switch.
- **Delete `beals-otlp-file` once upstream publishes it.** The copy must stay byte-identical until then, so it can be swapped for the crate without a diff.
- **Shared pacing across apps on one PC.** Each daemon paces its own requests; a shared limit needs a lock or a service between processes, which one app on a PC doesn't justify yet.
- **PCPanel-rs trims its stop plan to fit the flush stage.** Its chain is over the budget once a 1 s telemetry stage is added; that is a change in its repo, made when it adopts the tag.
- **alt-tab cleans up its old run folders and drops its `local-telemetry` feature.** Both only make sense once alt-tab runs on this crate.
- **An owner for the log and data folders, when root acts for a user.** beals-instance and beals-files can do that; this crate opens both folders by plain path, so a root process would follow the user's symlinks. Fix it before an app first uses `ActFor::Invoker`; until then `Options::log_dir` warns about it.

## Found while building it (2026-12-15)

Minors from the implementation and its reviews. The rest were fixed in the minors wave; these were
looked at and left as they are.

- **Decided: kept as designed. `Options::target_prefix` is a raw string prefix.** `app` also matches `apple`; the spec says "starts with", and matching on a `::` boundary would break apps that pass `app_`. The field's doc says so.
- **Decided: kept as designed. A body the server keeps failing is re-posted every round, with no backoff of its own.** Retry is the spec's rule for 5xx and 401, and `Reject` takes the answers that never change; good files beside it still go out. The `Drainer` doc says so.
- **Decided: kept as designed. `LogError::Dir` and `LogError::File` are never returned.** A lost log folder keeps stderr on purpose (the spec says so); the variants are planned public API, and their docs say what happens instead.
- **Decided: kept as designed. A 3xx answer is classified `Reject`.** The agent doesn't follow redirects (`max_redirects(0)`, so the token can't go elsewhere), so a redirect won't change on a retry; `classify` says so.
- **Decided: kept as designed. Real TLS delivery is untested.** Tests use a plain-HTTP local server; it needs a collector with a certificate, which only the apps' first release can give.
- **`install_id` can still replace a valid id in one race.** A process that stalls between its last read of a stuck file and the removal can delete an id another process wrote in that gap; plain files can't close it, and it needs a file stuck for 200 ms and a stalled reader at once.
