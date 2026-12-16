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

## Found while building it (2026-12-15)

Minors from the implementation and its reviews. None of them block the crate.

- **`Options::target_prefix` is a raw string prefix.** `app` also matches `apple`; matching on a `::` boundary would change what existing apps' prefixes (`alt_tab`) take, so it waits for the apps' switch.
- **`private_targets` is an exact match.** `app::console::x` is not private when `app::console` is; apps list the targets they use today, so no one needs more yet.
- **`prune` runs before the off-switch check.** Old files are deleted even when telemetry is off for the run; that is harmless (they are past `KEEP_DAYS` anyway) and moving it costs a reorder in `start_with`.
- **Panic `LocationOnly` logs the source path as is.** A panic in a dependency shows an absolute path with the user name; alt-tab shortens such paths itself, and a shared fix needs a rule that works for all three apps.
- **`install_id`'s last `remove_file` can return `NotFound`.** It happens only when another process removes a stuck empty file at the same moment; the next start recovers.
- **Rejected spool files count their retention from the file's mtime.** A rename keeps the mtime, so a long-queued file can be pruned soon after it is rejected; a fix needs the rejection time kept somewhere.
- **`Round::Empty` after a backoff doesn't reset the delay.** The next failure starts from the old delay; it only matters for a collector that flaps.
- **A body the server keeps failing is re-posted every round, with no backoff of its own.** Good files beside it still go out; a per-file attempt count is more state than the spool keeps.
- **An `HTTPS://` endpoint (uppercase scheme) counts as off.** Real endpoints are lowercase and it fails safe (no telemetry); matching case-insensitively is one line, left for a first real report.
- **The spool opens before `create_dir_all(log_dir)` in `start_with`.** Harmless today, because the spool lives in `data_dir`; it matters only if the two ever overlap.
- **`LogError::Dir` and `LogError::File` are never returned.** A lost log folder keeps stderr on purpose (the spec says so); the variants stay until an app wants the error.
- **The readable file-name test uses the UTC date.** `tracing-appender` names files in UTC, so the test can fail in the second around UTC midnight; a clock hook is more than one flaky second is worth.
- **Readable log guards are dropped after `meters.shutdown()`.** A stalled metrics shutdown loses the queued readable lines; dropping the guards first is the fix, left until a stall is seen.
- **A 3xx answer is classified `Reject`.** `Retry` may be safer (a redirect can be a proxy hiccup); no collector redirects today.
- **An empty or invalid `RUST_LOG` counts as chosen,** so no `SetLevel` is returned. That matches how `EnvFilter` reads the variable; a user who sets it wrong gets no level switch.
- **Readable retention keeps 14 files including today, while the OTLP files keep 14 days besides today.** The one-day gap is harmless; unifying them changes what apps already see on disk.
- **Three readable tests depend on nextest's process-per-test isolation** (each now has a one-line comment); plain `cargo test` can fail them through shared globals.
- **`flush`'s under-10 ms assertion can flake on a slow runner.** It guards the fast path; loosening it needs a number from CI.
- **A duplicate test in `daily.rs` (about lines 190 and 309).** Harmless, and deleting one needs a check of which covers more.
- **PCPanel wording is left in `pipeline.rs` (line 44) and in doc comments in `options.rs` and `readable.rs` that name apps.** The comments are accurate for today's apps; a rewrite waits for the switch.
- **Concurrent first `start()` calls could start two drains.** Apps call `start` once, early, on one thread.
- **Purge under a data folder whose parent is a file warns on Unix.** A misconfigured folder only; the warning is correct, just noisy.
- **Real TLS delivery is untested.** Tests use a plain-HTTP local server; it needs a collector with a certificate, which only the apps' first release can give.
