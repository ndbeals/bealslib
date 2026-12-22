# beals-telemetry: design

2026-12-15. Status: approved 2026-12-15. Candidate #7 in [candidates.md](../../candidates.md).

## Intent

alt-tab, PCPanel-rs and tavo (formerly lghub-rs) each set up logging their own way:

- **alt-tab:** about 1,150 lines. Readable logs, traces, metrics and logs as OTLP JSON files, and a spool that sends batches to the owner's telemetry server, where they are read in OpenObserve.
- **PCPanel-rs:** a 1,500-line library crate. Readable logs, daily OTLP files, and trace context passed between processes. Nothing is sent anywhere.
- **tavo:** 167 lines written three times. Readable daily logs only.

The owner uses the OTLP data that alt-tab sends to the server and wants the same from tavo and PCPanel-rs (user). The spool is required, so that an offline PC never loses a batch (user).

`beals-telemetry` is one crate in bealslib holding one copy: readable logs, the OTLP pipeline, local OTLP files, and delivery through an on-disk spool. The apps switch to it later, as separate requests.

## Goals

- **`crates/beals-telemetry`.** Features:
  - always on: readable logs, the OTLP pipeline (traces, metrics, logs), daily OTLP files, trace propagation between processes
  - `delivery`: the spool, the drain thread and the HTTPS sender
  - `testing`: the in-memory recorder for tests in other crates
- **`crates/beals-otlp-file`:** a copy of upstream's `opentelemetry-otlp-file` (see Approaches). Only `beals-telemetry` uses it.
- **No git dependency and no `[patch]`.** Every OTel crate comes from crates.io. An app adds `beals-telemetry` and nothing else.
- **Flushing fits a #4 shutdown.** `flush` never runs past the limit it is given, so it can be a `stop_plan!` stage counted in the compile-time budget.
- Builds and passes its tests on Windows, Linux and macOS.
- The crate holds no app names, endpoints or tokens (see Parameters).
- MIT for `beals-telemetry`; Apache-2.0 for the copied exporter crate. Used through a git tag, not published to crates.io (as for beals-files).

## Non-goals

- **`server/`** (alt-tab's collector, nginx and OpenObserve setup). It's deployment config, not library code. It stays in alt-tab; moving it to its own repo is a follow-up, since every app now sends to it (my call).
- **What each app records:** its spans, metrics and events. tavo gets the pipeline but no detailed spans yet (user).
- **Consent UI:** the first-run notice window and the app's `[telemetry] enabled` setting. The crate gives the helpers (see Delivery), and the app owns the UI and the config.
- **Analysis tools:** alt-tab's `report`, `sql` and `view` tasks, PCPanel-rs's DuckDB scripts, viewer import.
- **The problem-report zip with redaction** (PCPanel-rs P21), **the restart supervisor** (alt-tab 10a, see #11), and **console attach** (tavo `console_win.rs`, see #8).
- **Removing personal data** from spans (a PCPanel-rs follow-up, its own project).
- Process gauges on Linux and macOS (Windows only, as today).
- Changing alt-tab, PCPanel-rs or tavo. Publishing to crates.io. CI beyond tests.

## Anti-goals

- **A switch that moves files.** Given today's parameters, the crate writes the same file names the apps write today, so old files are still pruned and a spool left by an old build still drains:
  - readable logs: `<prefix>.<date>` (tracing-appender)
  - OTLP files: `<service>-<signal>-<day>.jsonl`
  - spool: `<data>/spool/<unix ms>-<pid>-<n>.<signal>.json` and `spool/rejected/`
  - `install-id` and `telemetry-notice-seen` in the data folder

  alt-tab's per-run folders are the exception: alt-tab moves to daily files when it switches (see Known limits). Changed on 2026-12-22: it keeps them with `Files::PerRun`.
- **Losing a batch silently.** Every loss is either bounded and documented (Known limits) or logged and counted.
- **Sending when the app says no:** delivery off, the env off-switch set, or the endpoint not `https://`. That includes batches recorded before the user turned it off.
- **A token in any output:** logs, `Debug`, error messages.
- **Slowing the app's own threads:** export, spool writes and sending happen on the SDK's threads and the drain thread.
- **A flush that runs past its limit.**

## Approaches

**Where the OTLP file exporter comes from**

| | Approach | Trade-off |
|---|---|---|
| **A (chosen, user)** | Copy upstream's 6 source files into `crates/beals-otlp-file` and build them against the published 0.33.1 crates | No git dependency, no `[patch]` anywhere. About 70 KB of copied code, deleted when upstream publishes. Checked 2026-12-15: it compiles against crates.io 0.33.1 unchanged. |
| B | The git dependency, as alt-tab and PCPanel-rs have it | No copied code, but bealslib and every app need the same `[patch.crates-io]` block, and every OTel upgrade moves all four together. |
| C | Our own small exporter (about 60 lines, as Arti has) | Rejected: upstream's official code already builds against the published crates. |

Why the apps have a `[patch]`: `opentelemetry-otlp-file` exists only on opentelemetry-rust `main` (one commit, `200dc7c`, 2026-11-09; issue 2602). Its `opentelemetry` dependency is a path inside that repo, while `tracing-opentelemetry` 0.34 uses `opentelemetry` from crates.io. Without the patch the tree has two copies of each OTel crate, and their types don't match. As of 2026-12-15 it is not on crates.io; the last OTel release was 0.33.1 (2026-10-09).

**Crate shape** (my call)

| | Shape | Why / why not |
|---|---|---|
| **A (chosen)** | `beals-telemetry` with a `delivery` feature, plus the copied exporter in its own crate | One dependency for the apps. A build without delivery skips ureq. The copied code keeps its own license and can be deleted in one step. |
| B | Separate crates for logging and delivery | Every app wants both (user), so the split only adds versioning. |
| C | The exporter as a module inside `beals-telemetry` | Mixes Apache-2.0 files into an MIT crate, and deleting it later touches the crate's internals. |

**Scope:** the spool and sender are in (user). `server/` is out (above).

## Where the code comes from

| Part | From | Notes |
|---|---|---|
| Pipeline: providers, `layer`, `flush`, `meter`, `METRICS` target, `not_metrics`, histogram buckets | PCPanel-rs `crates/pcpanel-telemetry/src/providers.rs` | Canonical. alt-tab's `log.rs` is the same design, built around run folders. |
| Daily OTLP files and pruning | PCPanel-rs `daily.rs` | Line-atomic across processes. Keeps 14 days. |
| Trace propagation, `TRACEPARENT`, `main!` | PCPanel-rs `parent.rs`, `propagate.rs` | Removing the env var is `unsafe` in edition 2024. That module opts in with `// SAFETY:` comments (CLAUDE.md). |
| Process gauges | PCPanel-rs `process_win.rs` | Windows only. |
| Readable logs | PCPanel-rs `client_log.rs`, tavo `crates/tavo-daemon/src/logging.rs`, alt-tab `log.rs` | One function for daemons and clients. From tavo: stderr on or off, and a reload handle when neither a level nor `RUST_LOG` was given. From alt-tab: off-thread writes, per-output filters, and private targets (see The readable log). |
| Panic hook | PCPanel-rs `log_panics`, `pcpanel-daemon/src/logging.rs` `quiet_panics`, alt-tab `log.rs` | The app picks full message or location only. |
| Spool, `SpoolWriter` | alt-tab `crates/alt-tab/src/spool.rs` | With the fixes under Delivery. |
| Drain, `Sender`, `HttpSender`, `classify` | alt-tab `deliver.rs` | Same |
| Decision to send, install ID, notice flag | alt-tab `delivery.rs`, `install.rs` | No config types: the app passes plain values. |
| The exporter | opentelemetry-rust `opentelemetry-otlp-file/src/*.rs` at `070a73f40a42bbfd0c916bb37537d862ca69f731` | Unmodified. Upstream's `Cargo.toml` is rewritten for crates.io 0.33.1. |

Each source's tests move with its code, with app names made generic.

## Parameters the app supplies

- **service:** `service.name`, and the start of the OTLP file names (`pcpaneld`, `tavod`, `alt-tab`).
- **target prefix:** whose events are recorded (`pcpanel`, `tavo`, `alt_tab`). Only those targets at `info` and above reach telemetry, so other crates' messages, which can contain paths, stay out.
- **env prefix:** `<PREFIX>_TELEMETRY=off` turns OTLP off; the readable logs stay.
- **version:** `service.version`. Each app passes its own `CARGO_PKG_VERSION`; PCPanel-rs today wrongly reports its telemetry crate's version.
- **extra resource attributes:** the instance name, `build.commit`, the install ID key (alt-tab: `alt_tab.install_id`), and so on.
- **log folder, data folder.**
- **readable log:** file prefix, level (explicit, else `RUST_LOG`, else a default), stderr on or off, a filter per output (file, stderr), and off-thread writes on or off.
- **private targets:** targets that never reach the file or telemetry, only stderr (alt-tab's `alt_tab::console`, which quotes the user's own rules and labels), and targets dropped everywhere (PCPanel-rs drops jsonrpsee `TRACE`, which prints whole requests).
- **switches:** metrics on or off, process gauges on or off, local OTLP files on or off. alt-tab's distributed build turns the files off at runtime; it no longer needs a Cargo feature to leave that code out (my call).
- **delivery** (`delivery` feature), or none:
  - endpoint and token. The app reads them with `option_env!` and passes them in; the crate never reads environment variables for them.
  - `drain`: whether this process sends. One process per app does: the daemon in tavo and PCPanel-rs, the switcher in alt-tab. The others only add to the spool.
- **panic messages:** full, or location only.

Exact types are the builder's.

## The readable log

- **One function for every process.** Output goes to a daily file through tracing-appender, and to stderr if asked.
- **A filter per output.** In alt-tab the file takes only alt-tab's own targets and the console also shows other crates' warnings. In PCPanel-rs the file takes every crate. The app picks.
- **The `METRICS` target** never reaches the readable outputs.
- **Private targets** reach stderr only, never the file or telemetry. Telemetry already takes only the app's target prefix at `info` and above, and private targets are taken out of that too. Without this, `alt_tab::console` would match the prefix and be sent to the server.
- **Off-thread writes**, for apps whose own threads must never block. On Windows, selecting text in a console blocks anything writing to it, and alt-tab's switcher logs during a switch. This uses tracing-appender's `non_blocking`, lossy: when its queue is full, lines are dropped and counted rather than blocking the caller (my call). alt-tab turns it on; tavo and PCPanel-rs keep writing on the calling thread, as today.
- **`flush`** also drains the off-thread writer, within the same deadline.

## The pipeline

As PCPanel-rs has it:
- spans and logs exported every 2 s, at most 256 per batch
- metrics collected every 60 s, cumulative
- 1,024 events per span
- metrics written as `tracing` events to the `METRICS` target (`monotonic_counter.`, `histogram.`, `gauge.`) or through `meter()`

One pipeline per process: a later `start` returns the first. Telemetry failing to start never stops the app.

**One exporter per signal, writing to every sink.** When local files and delivery are both on, each serialized line goes to the daily file and to the spool. Today alt-tab's dev build runs two metric readers, which split "slowest since last read" gauges between them (alt-tab follow-up). Writing one line to two sinks fixes that (my call).

## Delivery (`delivery` feature)

Kept from alt-tab:
- **Write-ahead:** each batch is one spool file (temp name, then rename) before anything is sent.
- **One drain thread** sends the oldest file first:
  - paced, by default, to 1.5 requests a second. The pace is an app parameter. The server allows 5 a second from one address, and alt-tab, PCPanel-rs and tavo can all be catching up at once from the same PC; alt-tab paces at 3 a second today (my call).
  - exponential backoff from 1 s to 300 s
  - deletes a file only after a 2xx
  - retries network errors, timeouts, 408, 429 and 5xx
- **400 and 413** (the body is bad) move the file to `rejected/`, with one warning. Files in `rejected/` older than 14 days are deleted (my call), but only ones the spool named itself. Nothing else is ever deleted unsent.
- **401 and 403** (the server refuses the token, for example after it was rotated) are retried with the usual backoff and warned about once, instead of being rejected as alt-tab does today (my call). A build with a revoked token then behaves like a PC that's offline for good: the spool grows to the cap.
- **Request:** `Authorization: Bearer <token>`, endpoint must be `https://`, no redirects, rustls.
- **No secrets in output:** `Debug` on the delivery settings and the sender is hand-written so it never shows the endpoint or the token.
- At-least-once: a lost acknowledgement can send a batch twice.

Fixes to alt-tab's known issues (alt-tab `docs/superpowers/plans/2026-12-07-telemetry-delivery-followups.md`):
- **Durability:** the spool file is fsynced before the rename. On Unix the folder is fsynced too.
- **Failed `done` or `reject`:** the drain remembers that file and never posts it again in this run. It keeps trying to delete it.
- **The spool writer's "reported" flag** resets after a successful write, so a second stretch of failures is reported too.
- **A body that always gets a 5xx** goes to the back of the queue instead of blocking every file behind it. The backoff applies only when the next file fails too (my call).
- **Connection reuse:** the response body is read, so ureq can reuse the TLS connection.
- **Size:** `spool.bytes` covers the pending files and `rejected/`, and is recomputed at most once a minute. A cap, an app parameter defaulting to 1 GiB, stops new batches from being added once reached. Each refused batch is counted (`spool.refused`) and warned about once per stretch (my call: a full disk hurts the whole PC more than lost telemetry does). Below the cap nothing is ever dropped.
- **`install-id`** is created with no-clobber (`create_new`) and re-read if it already exists, so two processes agree. It is written only when delivery is on.
- **Errors are reported:** a failed drain-thread spawn, and spool write failures, go to stderr and to the readable log through a target the telemetry layer ignores, so the event can't loop back into the exporters.
- **On Unix,** spool files are created with mode `0600`.

**Turning telemetry off clears the spool (user).** When `start` runs with delivery off (no delivery given, or `<PREFIX>_TELEMETRY=off`) and a spool folder exists in the data folder, it deletes the pending files and those in `rejected/` (only files the spool named itself: `<unix ms>-<pid>-<n>.<signal>.json` or `.tmp`; `rejected/` goes too if that leaves it empty). Batches recorded before the opt-out are never sent later. The `install-id` file stays. A process that only adds to the spool and finds delivery off does the same.

Helpers for the app's consent UI: `install_id(data)`, `notice_pending(data)`, `mark_notice_seen(data)`.

## Shutdown and flushing

**What happens today:**
- PCPanel-rs flushes after its stop budget, outside `STOP_TIMEOUT`, at up to 2 s per signal, one after another.
- alt-tab's panic hook can take about 8 s.
- In SDK 0.33.1, `SdkMeterProvider::shutdown_with_timeout` ignores its timeout (`meter_provider.rs` line 113, `_timeout`), and the SDK's own waits are a fixed 5 s. That is longer than #4's `LOGOFF_LIMIT` of 4.5 s.

**Design:**
- **`flush(limit) -> FlushReport`:** a blocking function with one shared deadline for all three signals. The provider shutdowns run on a helper thread. `flush` waits for it until the deadline, then returns `TimedOut` and leaves the thread behind.
- **What a timeout costs:** at most what hadn't been exported yet. Anything already exported is in the files or the spool.
- **Safe to call twice** (the second call returns at once), and does nothing before `start`.
- **The drain is never waited for at shutdown.** Leftovers send at the next start, so a shutdown never waits on the network.
- **The panic hook** logs the panic, then calls `flush` with its own limit (app parameter, default 2 s).
- **With beals-daemon,** the flush is the last stage, after all the others, so their spans are recorded:

  ```rust
  telemetry (1 s, after ipc, hid, audio, store) => spawn_blocking(|| flush(Duration::from_millis(900))),
  ```

  Its max time counts in `stop_plan!`'s worst-case chain, so a budget that's too tight fails `cargo build`. PCPanel-rs's example plan (ipc 1.5 s + store 2 s) plus 1 s is exactly 4.5 s, so that app has to shorten a stage or give the flush less time. That's decided when PCPanel-rs switches.
- **No dependency between the crates:** `beals-telemetry` doesn't depend on `beals-daemon`. The stage is an ordinary blocking call, and the crate's docs show the stage.
- **Processes without a stop plan** (CLI, tray, GUI) call `flush(limit)` on every way out.

## Libraries

From crates.io:
- `tracing`; `tracing-subscriber` 0.3 (`registry`, `fmt`, `env-filter`, `std`); `tracing-appender` 0.2
- `tracing-opentelemetry` 0.34 (`metrics`); `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-appender-tracing` 0.33 (`trace`, `metrics`, `logs`, without the SDK's `internal-logs`, which prints on every failed export)
- `opentelemetry-proto` 0.33 (`gen-tonic-messages`, `with-serde`), `serde`, `serde_json`, `thiserror`: for the copied exporter
- `jiff`
- `ureq` 3 (rustls) and `uuid` (v4), under `delivery`
- `windows`, Windows only

New workspace dependencies go in the root `Cargo.toml` during implementation, in a worktree.

## Constraints

- CLAUDE.md in full: relative paths only, `unsafe` only in modules that opt in, `[lints] workspace = true` in both crates.
- **The copied exporter** keeps upstream's license header and a README naming the source commit and saying to delete the crate once `opentelemetry-otlp-file` is on crates.io. Its code is unmodified. If workspace clippy lints fire in it, the allow goes in its `lib.rs` with a comment.
- **Tests never use the network.** Delivery tests use a fake `Sender`. An HTTP test, if any, uses a listener the test starts on 127.0.0.1.
- **Tests never touch the apps' real folders:** temp folders only.

## Testing and CI

- **The copied exporter:** upstream's unit tests run and pass against crates.io 0.33.1. This also checks the JSON output, since `main` has proto changes since 0.33.1 (`3faad26`, `07e323c`).
- **Trace flags:** crates.io 0.33.1 lacks `07e323c` (the W3C random trace ID flag), so a `traceparent` ends in `-01`, not `-03`. PCPanel-rs's `traceparent_round_trips` test changes when it is ported.
- **Ported tests:** PCPanel-rs's telemetry tests and alt-tab's spool, deliver, delivery and install tests.
- **New tests:**
  - `flush` returns within its limit when a fake metric exporter blocks for 10 s
  - one line reaches both the file and the spool
  - a failed `done` doesn't resend
  - the "reported" flag resets
  - a 5xx body moves to the back of the queue
  - the size cap refuses and counts
  - `start` with delivery off deletes the pending files and `rejected/`
  - two processes' threads racing `install_id` agree
- **Names:** with each app's parameters, readable log, OTLP file and spool names match today's.
- **End to end:** a span, a log and a metric go through the SDK pipeline into the spool, and a fake sender drains them.
- CI runs the tests on Windows, Linux and macOS.

## Done when

- Both crates build with `delivery` on and off, and all tests pass on the three OSes.
- `cargo tree -d -p beals-telemetry` shows one copy of each OTel crate, with no git source.
- The crate's docs show: a daemon with a `stop_plan!` flush stage, a client process, and alt-tab's distributed build (no local files, delivery on).
- A follow-ups file lists what was left out.

## Known limits

- **A crash** loses up to one export interval: 2 s of spans and logs, 60 s of metrics.
- **Windows logoff in GPUI apps:** GPUI exits the process at `WM_ENDSESSION` before any flush runs (alt-tab, PCPanel-rs GUI). That is #8 and #9's to fix.
- **Old alt-tab run folders** aren't pruned by the daily-file pruning. alt-tab cleans them up when it switches. Since 2026-12-22 `Files::PerRun` prunes them: the names are the same.
- **The copied exporter** is pinned to one upstream commit. Each OTel upgrade checks whether upstream has published and, if so, deletes the copy. `tracing-opentelemetry` 0.34 needs OTel 0.33.
- **Upstream status:** the exporter's configuration API is marked Development upstream. Its output (OTLP JSON) is stable.
- **Duplicates:** delivery is at-least-once, and a restart after a failed delete can resend a batch.
- **The size cap** drops new batches once reached.
- **Off-thread readable logs** drop lines when their queue is full.
- **Shared pacing:** each app paces itself; nothing coordinates them. Three apps catching up at once can still get some 429s, which back off.

## Estimate

3–4 days of agent work including review.

## Left to the builder

- Exact types and names; whether `Options` is a struct or a builder.
- Module layout inside `beals-telemetry`.
- How an app overrides the histogram buckets. The default is PCPanel-rs's two sets.
- How the spool size is tracked between recounts.
