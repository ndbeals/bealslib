# beals-telemetry Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Two crates. `crates/beals-otlp-file` is a copy of upstream's unpublished OTLP file exporter. `crates/beals-telemetry` holds the readable logs, OTLP pipeline, daily OTLP files, trace propagation, a time-limited flush, and (feature `delivery`) the spool, drain and HTTPS sender that alt-tab, PCPanel-rs and tavo each carry today.

**Architecture:**
- **Base:** port PCPanel-rs's `pcpanel-telemetry` (pipeline, daily files, propagation), with every app name made a parameter. Add tavo's and alt-tab's readable-log options.
- **Delivery:** port alt-tab's spool and drain, with the fixes the spec lists.
- **One exporter per signal:** each writes through a `Tee` that sends each line to the daily file, the spool, or both.
- **`flush(limit)`:** runs the SDK shutdowns on a helper thread and stops waiting at the deadline.

**Tech Stack:**
- Rust (toolchain from `rust-toolchain.toml`)
- `tracing`, `tracing-subscriber` 0.3, `tracing-appender` 0.2
- `tracing-opentelemetry` 0.34; `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-appender-tracing`, `opentelemetry-proto` 0.33.1
- `serde`, `serde_json`, `thiserror` 2, `jiff`
- `ureq` 3 (rustls) and `uuid` (v4), under `delivery`
- `windows` 0.101 and `windows-registry` (Windows only)
- dev: `tempfile`, `temp-env`, `futures-executor`
- tests run with nextest

**Spec:** `docs/superpowers/specs/2026-12-15-beals-telemetry-design.md`

**Before starting (gate, not a task):**
- **Work in a worktree** (`superpowers:using-git-worktrees`). Other sessions use the main checkout.
- **Read-only sources:**
  - **P/** = `../PCPanel-rs/crates/pcpanel-telemetry/src/`
  - **PD/** = `../PCPanel-rs/crates/pcpanel-daemon/src/logging.rs`
  - **A/** = `../alt-tab/crates/alt-tab/src/`
  - **T/** = `../tavo/crates/tavo-daemon/src/logging.rs`
  - **U/** = upstream `opentelemetry-otlp-file` at rev `070a73f40a42bbfd0c916bb37537d862ca69f731`. Copy it from the local cargo git checkout: `~/.cargo/git/checkouts/opentelemetry-rust-*/070a73f/opentelemetry-otlp-file/` (alt-tab's build fetched it). If that folder is missing, ask the user before fetching it from GitHub.
- **Linux runs** use WSL, as in the earlier plans: `wsl -d Ubuntu-26.04 -- bash -lc "CARGO_TARGET_DIR=~/beals-target cargo nextest run -p <crate>"`. If WSL has no Rust, run in CI and say so. **macOS runs only in CI.**

## Global Constraints

- **Platforms:** builds and passes tests on Windows, Linux and macOS (the existing CI matrix).
- **Licenses:** `beals-telemetry` is MIT (`license.workspace = true`). `beals-otlp-file` is `license = "Apache-2.0"`. Both have `publish = false`.
- **No git dependency and no `[patch]`:** every OTel crate comes from crates.io. `cargo tree -d -p beals-telemetry` lists no `opentelemetry*` crate twice.
- **No app names, endpoints or tokens** in either crate. The crate never reads environment variables for the endpoint or token.
- **File names must match the apps today**, given the same parameters:
  - readable: `<prefix>.<YYYY-MM-DD>` (tracing-appender `Rotation::DAILY`)
  - OTLP: `<service>-<signal>-<YYYY-MM-DD>.jsonl`, `<signal>` ∈ `traces`, `metrics`, `logs`, dated by local date
  - spool: `<data>/spool/<unix ms>-<pid>-<n>.<signal>.json`, temp `.tmp`, `<data>/spool/rejected/`
  - `<data>/install-id`, `<data>/telemetry-notice-seen`
- **Values from the spec:**
  - export every 2 s, batch max 256, metrics collected every 60 s and cumulative, 1,024 events per span
  - keep 14 days (`KEEP_DAYS = 14`), `rejected/` files older than 14 days deleted
  - pace default 1.5 requests a second (667 ms apart), backoff 1 s to 300 s, cap default 1 GiB (`1 << 30`)
  - `spool.bytes` recomputed at most once a minute, stale `.tmp` after 10 minutes, panic-hook flush default 2 s
- **Telemetry takes** only targets starting with `target_prefix`, at `info` and above, minus `private_targets` and the `METRICS` target's readable use. The env off-switch `<env_prefix>_TELEMETRY=off` (case-insensitive) turns OTLP and delivery off; readable logs stay.
- **Delivery:**
  - only to `https://` endpoints, header `Authorization: Bearer <token>`, `Content-Type: application/json`, no redirects, 10 s timeout
  - paths `/v1/traces`, `/v1/metrics`, `/v1/logs`
  - hand-written `Debug` that never prints the endpoint or the token
- **`unsafe_code` is denied.** Only `src/parent.rs` (removing `TRACEPARENT`) and `src/process_win.rs` may opt in, each with `#![allow(unsafe_code)]` and a `// SAFETY:` comment per block.
- **Workspace rules:** each crate has `[lints] workspace = true` and `*.workspace = true` dependencies. New shared dependencies go in the root `[workspace.dependencies]` (allowed in the worktree; not during planning).
- **Tests:** no network (fake `Sender`; any HTTP test listens on 127.0.0.1 only), temp folders only, no app's real folders.
- **Commands:** one cargo command at a time. While working: `mise exec -- cargo nextest run -p beals-telemetry --features delivery,testing <filter>`. `mise run lint`, `test` and `build` once at the end.

## Review Focus

1. **Log or data folder can't be written** (read-only, or a file where the folder should be). The app keeps running: `start` returns `Err` or an off `Telemetry`, and the readable log still reaches stderr. Tests in Tasks 3 and 4.
2. **Two processes on the same day's files and spool** (daemon and tray). Lines never interleave and spool names never collide. Tests in Tasks 2 and 7.
3. **Day rollover while running.** The next line goes to the new day's file, and `prune` never deletes today's. Test in Task 2.
4. **Token revoked for days.** The drain backs off up to 300 s, never loops tightly, and keeps every file. Test in Task 8.
5. **Telemetry turned off while another process is draining.** `purge` deletes a file the drain is about to read. The drain treats the missing file as gone, with no error loop and no crash. Test in Task 8.

---

## File structure

```
crates/beals-otlp-file/
  Cargo.toml, README.md, LICENSE (Apache-2.0 text, from upstream's repo root at the rev)
  src/{error,lib,logs,metrics,output,trace}.rs     unmodified copies of U/src
crates/beals-telemetry/
  Cargo.toml, README.md
  src/lib.rs            re-exports, crate docs
  src/options.rs        Options
  src/daily.rs          Daily, prune, KEEP_DAYS                         (P/daily.rs)
  src/tee.rs            Tee: one exporter's lines to file and/or spool  (new)
  src/pipeline.rs       start, Telemetry, layer, meter, METRICS, not_metrics, in_memory  (P/providers.rs)
  src/readable.rs       Readable, Stderr, init_logging, SetLevel, LogError  (P/client_log.rs, T/, A/log.rs)
  src/flush.rs          flush, FlushReport                               (new)
  src/panic.rs          install_panic_hook, PanicMessages                (P/client_log.rs, PD/)
  src/parent.rs         Parent, TRACEPARENT, take_traceparent, main!     (P/parent.rs)
  src/propagate.rs      current_traceparent, set_parent, pass_trace, span_event  (P/propagate.rs)
  src/process_win.rs    process gauges, Windows                          (P/process_win.rs)
  src/delivery/mod.rs   Delivery, purge                                  (A/delivery.rs)
  src/delivery/spool.rs Signal, Entry, Spool, PutError                   (A/spool.rs)
  src/delivery/drain.rs Outcome, classify, Sender, HttpSender, Drainer, Drain  (A/deliver.rs)
  src/delivery/install.rs install_id, notice_pending, mark_notice_seen   (A/install.rs)
  tests/take_traceparent.rs  (harness = false, from PCPanel-rs)
docs/superpowers/plans/2026-12-15-beals-telemetry-followups.md
```

---

### Task 1: `beals-otlp-file`, the copied exporter

**Files:**
- Create: `crates/beals-otlp-file/{Cargo.toml,README.md,LICENSE}`, `crates/beals-otlp-file/src/*.rs` (copied)
- Modify: root `Cargo.toml` (`[workspace.dependencies]`)

**Interfaces:**
- Produces: `beals_otlp_file::{SpanExporter, LogExporter, MetricExporter, ExporterBuildError}`. Each has `::builder()`, `.with_writer(impl Write + Send + 'static)` and `.build() -> Result<_, ExporterBuildError>`; `MetricExporterBuilder::with_temporality`. Features `trace`, `metrics`, `logs` (default: all three) and `internal-logs` (off).

- [ ] **Step 1: Copy U/src/*.rs unchanged** into `crates/beals-otlp-file/src/`. Check with `diff -r` against U/src: no output.
- [ ] **Step 2: Write `Cargo.toml`**
  - `name = "beals-otlp-file"`, `license = "Apache-2.0"`, `publish = false`, other package keys from the workspace.
  - Dependencies: `opentelemetry`, `opentelemetry_sdk` (both `default-features = false`); `opentelemetry-proto` (`default-features = false`, `gen-tonic-messages`, `with-serde`); `serde`; `serde_json`; `thiserror`.
  - Features: the same four as upstream, mapped the same way, with `default = ["trace", "metrics", "logs"]`.
  - Dev-dependencies: `futures-executor`, `opentelemetry-appender-tracing`, `tempfile`, `temp-env`, `tracing` (`std`), `tracing-subscriber` (`registry`, `std`).
  - Add to root `[workspace.dependencies]`:
    - `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-appender-tracing`, `opentelemetry-proto`: `"0.33.1"`, `default-features = false`
    - `tracing-opentelemetry = { version = "0.34", default-features = false }`
    - `tracing-subscriber = { version = "0.3", default-features = false }`, `tracing-appender = "0.2"`
    - `serde = { version = "1", features = ["derive"] }`, `serde_json = "1"`, `thiserror = "2"`
    - `futures-executor = "0.3"`, `temp-env = "0.3"`
- [ ] **Step 3: Write `README.md`:**
  - the source: opentelemetry-rust `opentelemetry-otlp-file`, rev `070a73f40a42bbfd0c916bb37537d862ca69f731`, Apache-2.0
  - "Unmodified. Delete this crate and depend on `opentelemetry-otlp-file` from crates.io once it is published; check at every OTel upgrade."
  - Add `LICENSE` from the same rev's repo root (the checkout's `LICENSE`).
- [ ] **Step 4: Run upstream's tests.** `mise exec -- cargo nextest run -p beals-otlp-file --all-features`. Expected: all pass. Lints: if clippy warns in the copied code, add `#![allow(clippy::<name>)]` lines at the top of `lib.rs`, under a comment `// Upstream code, kept unmodified apart from these allows.`, and nothing else.
- [ ] **Step 5: Check for one copy of each OTel crate.** `mise exec -- cargo tree -d -p beals-otlp-file`. Expected: no `opentelemetry*` line, and no `git+` source in `Cargo.lock` for any `opentelemetry` crate.
- [ ] **Step 6: Commit** `feat(beals-otlp-file): copy upstream's OTLP file exporter, built on crates.io 0.33.1`.

### Task 2: `beals-telemetry` crate, `Options` and daily files

**Files:**
- Create: `crates/beals-telemetry/Cargo.toml`, `src/lib.rs`, `src/options.rs`, `src/daily.rs`

**Interfaces:**
- Produces:
  - `Options::new(service: &'static str, target_prefix: &'static str, env_prefix: &'static str, version: &'static str, log_dir: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> Options`
  - public fields as named, plus `attributes: Vec<opentelemetry::KeyValue>` (empty), `private_targets: Vec<&'static str>` (empty), `metrics: bool` (true), `process_gauges: bool` (false), `local_files: bool` (true), and `#[cfg(feature = "delivery")] delivery: Option<Delivery>` (None; the type comes in Task 7, so add the field there)
  - `pub(crate) struct Daily` with `Daily::new(dir: &Path, stem: String) -> io::Result<Daily>` and `Daily::with_clock(dir, stem, Clock)`; it implements `Write` and appends whole lines
  - `pub(crate) fn prune(dir: &Path, service: &str, today: jiff::civil::Date, keep_days: i32)`
  - `pub const KEEP_DAYS: i32 = 14`

- [ ] **Step 1: Write `Cargo.toml`**
  - Features: `delivery = ["dep:ureq", "dep:uuid"]`, `testing = ["opentelemetry_sdk/testing"]`, `default = []`.
  - Dependencies: `beals-otlp-file = { path = "../beals-otlp-file" }`, `jiff`, `thiserror`, `tracing`, `tracing-appender`, `opentelemetry` and `opentelemetry_sdk` (`trace`, `metrics`, `logs`), `opentelemetry-appender-tracing`, `tracing-opentelemetry` (`metrics`), `tracing-subscriber` (`registry`, `fmt`, `env-filter`, `std`).
  - Add to the root: `ureq = { version = "3", default-features = false, features = ["rustls"] }`, `uuid = { version = "1", features = ["v4"] }`, `windows-registry` (the release that matches `windows` 0.101).
- [ ] **Step 2: Port P/daily.rs's tests** into `src/daily.rs` with `pcpanel` replaced by `x`. Add `file_names_match_the_apps`: for services `pcpaneld`, `tavod` and `alt-tab`, signal `traces` and day 2026-12-15, the created file is `<service>-traces-2026-12-15.jsonl`. Add `two_writers_never_interleave`: two `Daily`s on one folder in two threads write 500 lines of 2,000 bytes each; every line of the file parses as one whole line.
- [ ] **Step 3: Run them.** `mise exec -- cargo nextest run -p beals-telemetry daily`. Expected: FAIL (no `Daily`).
- [ ] **Step 4: Port P/daily.rs** (`Daily`, `prune`, `KEEP_DAYS`) and write `options.rs`.
- [ ] **Step 5: Run them.** Same command. Expected: PASS, including the rollover and prune tests from P.
- [ ] **Step 6: Commit** `feat(beals-telemetry): crate, Options and daily OTLP files`.

### Task 3: Pipeline: `start`, `Telemetry`, `Tee` (files only)

**Files:**
- Create: `src/pipeline.rs`, `src/tee.rs`

**Interfaces:**
- Consumes: `Options`, `Daily`, `prune` (Task 2), `beals_otlp_file` (Task 1).
- Produces:
  - `pub fn start(options: Options) -> Result<Telemetry, TelemetryError>`
  - `pub(crate) fn start_with(options: Options, env: impl Fn(&str) -> Option<String>) -> Result<Telemetry, TelemetryError>`
  - `pub struct Telemetry` with `Telemetry::off(log_dir: PathBuf, target_prefix: &'static str, private_targets: Vec<&'static str>) -> Telemetry`, `is_on(&self) -> bool`, `layer<S>(&self) -> impl Layer<S>`, and `pub(crate)` getters `log_dir()`, `target_prefix()`, `private_targets()` (Task 4 reads them)
  - `pub enum TelemetryError { Dir(io::Error), Exporter(beals_otlp_file::ExporterBuildError) }`
  - `pub const METRICS: &str = "metrics"`, `pub fn not_metrics(&Metadata) -> bool`, `pub fn meter() -> opentelemetry::metrics::Meter`
  - `pub(crate) static PROVIDERS: OnceLock<Providers>`, with fields `tracer`, `meters`, `logger` (Task 5 shuts them down)
  - `pub(crate) struct Tee`, `Tee::new(file: Option<Daily>) -> Tee`, implementing `Write`. It buffers to `\n` and passes each whole line to every sink. Task 9 adds a spool sink.
  - `#[cfg(any(test, feature = "testing"))] pub fn in_memory(service: &'static str) -> (Telemetry, Recorded)`, ported from P

- [ ] **Step 1: Port P/providers.rs's tests**, renamed to the generic prefix `app`. Add:
  - `off_switch_is_read_from_the_env_prefix`: `start_with` with env `APP_TELEMETRY=OFF` gives `!is_on()` and writes no `.jsonl` file. `APP_TELEMETRY=on` is ignored.
  - `only_the_prefix_reaches_telemetry`: through `in_memory`, events with targets `app::x`, `other` and `app::console` (listed in `private_targets`). Only `app::x` is recorded.
  - `version_and_attributes_are_on_the_resource`: `service.version` equals the given `version`, and `attributes` are present.
  - `local_files_off_writes_no_file`: `local_files = false` leaves `log_dir` with no `.jsonl` after a flush.
  - `an_unwritable_log_dir_is_an_error_not_a_panic` (Review Focus 1): `log_dir` is an existing file, and `start` returns `Err(TelemetryError::Dir(_))`.
- [ ] **Step 2: Run them.** `mise exec -- cargo nextest run -p beals-telemetry --features testing pipeline`. Expected: FAIL.
- [ ] **Step 3: Port P/providers.rs** with the spec's parameters. `ours` becomes: target starts with `target_prefix`, isn't in `private_targets`, and level ≤ `INFO`. Each exporter's writer is a `Tee` holding a `Daily` when `local_files`, else none. The resource gets `service.name`, `service.version` = `options.version` and `attributes`. Port PCPanel-rs's OS-build resource attribute behind `cfg(windows)`.
- [ ] **Step 4: Run them.** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `feat(beals-telemetry): OTLP pipeline with app-supplied names`.

### Task 4: Readable log

**Files:**
- Create: `src/readable.rs`

**Interfaces:**
- Consumes: `Telemetry` and its getters, `not_metrics` (Task 3).
- Produces:
  - `pub struct Readable { pub file_prefix: String, pub level: Option<String>, pub default_level: &'static str, pub file_own_only: bool, pub stderr: Stderr, pub off_thread: bool, pub hide: Option<fn(&tracing::Metadata<'_>) -> bool> }`
  - `Readable::new(file_prefix: impl Into<String>) -> Readable`, defaults: `level: None`, `default_level: "info"`, `file_own_only: false`, `stderr: Stderr::Off`, `off_thread: false`, `hide: None`
  - `pub enum Stderr { Off, SameAsFile, Directives(String) }`
  - `pub type SetLevel = Box<dyn Fn(&str) + Send + Sync>`
  - `pub fn init_logging(telemetry: &Telemetry, readable: Readable) -> Result<Option<SetLevel>, LogError>`
  - `pub enum LogError { Filter(ParseError), Dir { dir: PathBuf, source: io::Error }, File(InitError), Init(TryInitError) }`
  - `pub(crate) static GUARDS: Mutex<Vec<tracing_appender::non_blocking::WorkerGuard>>` (Task 5 drops them)
- **Behaviour:**
  - the level is `level`, else `RUST_LOG`, else `default_level`
  - `SetLevel` is returned only when neither `level` nor `RUST_LOG` was given (tavo); it reloads the file's filter and a `SameAsFile` stderr
  - the file never gets `METRICS` or `private_targets`; with `file_own_only` it gets only `target_prefix` targets
  - `private_targets` reach stderr only (when not `Off`)
  - `hide` drops an event everywhere, telemetry included
  - `off_thread` wraps the file and stderr writers in `tracing_appender::non_blocking` (lossy) and keeps the guards in `GUARDS`; the writers' `error_counter()` totals are reported as the observable counter `log.dropped` on `meter()`
  - a folder that can't be created loses the file but keeps stderr and telemetry (P/client_log.rs behaviour), and `init_logging` still returns `Ok`

- [ ] **Step 1: Write the tests.** Use `tracing::subscriber::with_default` on the subscriber that a `pub(crate) fn subscriber(...)` builds, so they don't touch the global one.
  - `readable_file_name_matches_tavo_and_pcpanel`: prefixes `tavod.log` and `pcpaneld.log` create `<prefix>.<today>`.
  - `metrics_and_private_targets_never_reach_the_file`: `metrics`, `app::console` and `app::x` events go out; only `app::x` is in the file.
  - `private_target_reaches_stderr`: the same event through `Stderr::Directives("warn")` with a test writer shows `app::console`.
  - `file_own_only_drops_other_crates`.
  - `hidden_events_reach_nothing`: `hide = |m| m.target().starts_with("jsonrpsee") && *m.level() == Level::TRACE`.
  - `set_level_only_without_explicit_level`: `Some` when `level: None` and no `RUST_LOG` (use `temp_env`), `None` with `level: Some("debug")`. After `set_level("debug")`, a `debug!` line reaches the file.
  - `unwritable_log_dir_keeps_stderr` (Review Focus 1).
  - `off_thread_lines_reach_the_file_after_flush`: with `off_thread`, 100 lines, then dropping `GUARDS`: all 100 are in the file.
- [ ] **Step 2: Run them.** `mise exec -- cargo nextest run -p beals-telemetry --features testing readable`. Expected: FAIL.
- [ ] **Step 3: Implement** `readable.rs` as described. Port the subscriber assembly from P/client_log.rs and the reload handle from T/.
- [ ] **Step 4: Run them.** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `feat(beals-telemetry): readable log with per-output filters and private targets`.

### Task 5: `flush` and the panic hook

**Files:**
- Create: `src/flush.rs`, `src/panic.rs`

**Interfaces:**
- Consumes: `PROVIDERS` (Task 3), `GUARDS` (Task 4).
- Produces:
  - `pub enum FlushReport { Flushed, TimedOut, NotStarted, AlreadyFlushed }`
  - `pub fn flush(limit: Duration) -> FlushReport`
  - `pub enum PanicMessages { Full, LocationOnly }`
  - `pub fn install_panic_hook(messages: PanicMessages, flush_limit: Duration)`
- **Algorithm:**
  - A static `AtomicBool` makes a second call return `AlreadyFlushed` at once. Before `start` it returns `NotStarted`.
  - Otherwise compute `deadline = now + limit` and spawn a helper thread (named `telemetry-flush`). It calls, in order:
    - `tracer.shutdown_with_timeout(remaining)`
    - `logger.shutdown_with_timeout(remaining)`
    - `meters.shutdown()`, which ignores timeouts in 0.33.1
    - then drops `GUARDS`
  - The caller waits on an `mpsc` channel with `recv_timeout(remaining)`. It returns `Flushed` on a message and `TimedOut` on timeout, leaving the thread running.
  - If the thread can't be spawned, run the shutdowns inline with `remaining`.

- [ ] **Step 1: Write the tests.** `flush` uses process-wide state, so each test runs in its own process. nextest does that by default; say so in a comment.
  - `flush_returns_within_its_limit_when_metrics_block`: `start_with` a test-only meter reader whose exporter sleeps 10 s in `export` and `shutdown` (`#[cfg(test)]` hook in `start_with`). `flush(Duration::from_millis(500))` returns `TimedOut` in under 1 s.
  - `second_flush_returns_at_once`: `AlreadyFlushed`, in under 10 ms.
  - `flush_before_start_is_not_started`.
  - `flush_writes_pending_spans`: a span, then `flush(2 s)` gives `Flushed`, and the traces file holds the span.
  - `location_only_panic_hides_the_message`: a panic with message `secret-123` under `LocationOnly`. The readable file has the location and not `secret-123`.
- [ ] **Step 2: Run them.** `mise exec -- cargo nextest run -p beals-telemetry --features testing flush panic`. Expected: FAIL.
- [ ] **Step 3: Implement** `flush.rs` and `panic.rs`. The hook logs (P/client_log.rs `log_panics`; `LocationOnly` as PD/ `quiet_panics`), then calls `flush(flush_limit)`.
- [ ] **Step 4: Run them.** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `feat(beals-telemetry): flush with one deadline; panic hook`.

### Task 6: Trace propagation and process gauges

**Files:**
- Create: `src/parent.rs`, `src/propagate.rs`, `src/process_win.rs`, `tests/take_traceparent.rs`

**Interfaces:**
- Produces, as in P:
  - `Parent`, `TRACEPARENT`, `take_traceparent() -> Option<String>`, `#[doc(hidden)] __take_parent`, `main!`
  - `current_traceparent() -> Option<String>`, `set_parent(&Span, &str) -> bool`, `pass_trace(&mut Command)`, `span_event`
  - `pub(crate) fn register(meter: &Meter)` (Windows), called from `start_with` when `process_gauges`

- [ ] **Step 1: Port P's tests** for both files and `tests/take_traceparent.rs` (`[[test]] name = "take_traceparent", harness = false`). Change `traceparent_round_trips`'s expected flags from `-03` to `-01`: crates.io 0.33.1 lacks upstream `07e323c`. Port P's process-gauge test under `cfg(windows)`.
- [ ] **Step 2: Run them.** `mise exec -- cargo nextest run -p beals-telemetry --features testing traceparent propagate process`. Expected: FAIL.
- [ ] **Step 3: Port the three files.** The `windows` features from P/../Cargo.toml go on 0.101; fix API drift from 0.62 as the compiler shows. `unsafe` only as the Global Constraints allow.
- [ ] **Step 4: Run them.** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `feat(beals-telemetry): trace propagation and Windows process gauges`.

### Task 7: Spool (`delivery`)

**Files:**
- Create: `src/delivery/mod.rs`, `src/delivery/spool.rs`, `src/delivery/install.rs`
- Modify: `src/options.rs` (add the `delivery` field)

**Interfaces:**
- Produces:
  - `pub struct Delivery { pub endpoint: String, pub token: String, pub drain: bool, pub pace: Duration, pub max_bytes: u64, pub install_id_key: Option<&'static str> }`, with a hand-written `Debug` that shows `drain` only
  - `Delivery::new(endpoint: &str, token: &str, drain: bool) -> Delivery`, defaults: `pace` 667 ms, `max_bytes` `1 << 30`, `install_id_key: None`
  - `pub(crate) enum Signal { Traces, Metrics, Logs }` with `name()`, `path()`
  - `pub(crate) struct Entry { path: PathBuf, signal: Signal }`
  - `pub(crate) struct Spool` with:
    - `open(dir: PathBuf, max_bytes: u64) -> io::Result<Spool>`
    - `put(&self, Signal, &[u8]) -> Result<(), PutError>`
    - `pending(&self) -> io::Result<Vec<Entry>>` (oldest first)
    - `read(&self, &Entry) -> io::Result<Vec<u8>>`
    - `done(&self, &Entry) -> io::Result<()>`, `reject(&self, &Entry) -> io::Result<()>`
    - `bytes(&self) -> u64`, `refused(&self) -> u64`
    - `prune_rejected(&self, now: SystemTime)`
  - `pub(crate) enum PutError { Full, Io(io::Error) }`
  - `pub(crate) fn purge(data_dir: &Path) -> io::Result<()>`: deletes `spool/*.json`, `spool/*.tmp` and `spool/rejected/`, and leaves `install-id`. A missing folder is `Ok`.
  - `pub fn install_id(data_dir: &Path) -> io::Result<String>`, `pub fn notice_pending(data_dir: &Path) -> bool`, `pub fn mark_notice_seen(data_dir: &Path) -> io::Result<()>`

- [ ] **Step 1: Port A/spool.rs's and A/install.rs's tests**, then add:
  - `put_names_match_alt_tab`: the name matches `^\d+-\d+-\d+\.traces\.json$`.
  - `two_spools_never_collide` (Review Focus 2): two `Spool`s on one folder in two threads, 500 `put`s each, give 1,000 files.
  - `full_spool_refuses_and_counts`: `max_bytes` 1,000 and bodies of 400 bytes. The third `put` is `Err(PutError::Full)`, `refused() == 1`, and pending files count toward the cap.
  - `rejected_counts_toward_bytes`.
  - `old_rejected_files_are_pruned`: `prune_rejected(now + 15 days)` deletes a rejected file, and `now + 13 days` keeps it.
  - `purge_clears_pending_and_rejected_and_keeps_install_id`.
  - `install_id_racers_agree`: 8 threads call `install_id` on an empty folder and all return the same value.
  - `#[cfg(unix)] spool_files_are_private`: mode `0o600`.
- [ ] **Step 2: Run them.** `mise exec -- cargo nextest run -p beals-telemetry --features delivery spool install`. Expected: FAIL.
- [ ] **Step 3: Port A/spool.rs and A/install.rs with the spec's fixes:**
  - `put` writes the `.tmp`, calls `sync_all`, renames, and on Unix also syncs the folder.
  - `put` returns `Full` once `bytes() + body.len() > max_bytes`.
  - `bytes` is cached and recomputed when older than 60 s; it covers pending files and `rejected/`.
  - `install_id` uses `OpenOptions::create_new` and re-reads on `AlreadyExists` (retrying briefly while the file is still empty).
  - Unix files are created with mode `0o600` through `OpenOptionsExt`.
- [ ] **Step 4: Run them.** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `feat(beals-telemetry): durable spool with cap, purge and install id`.

### Task 8: Drain and HTTPS sender (`delivery`)

**Files:**
- Create: `src/delivery/drain.rs`

**Interfaces:**
- Consumes: `Spool`, `Entry`, `Signal` (Task 7).
- Produces:
  - `pub(crate) enum Outcome { Sent, Retry, Reject }`
  - `pub(crate) fn classify(status: u16) -> Outcome`: 2xx `Sent`; 401, 403, 408, 429 and 5xx `Retry`; any other status `Reject`
  - `pub(crate) trait Sender: Send + 'static { fn post(&self, signal: Signal, body: &[u8]) -> Outcome; }`
  - `pub(crate) struct HttpSender`, `HttpSender::new(endpoint: &str, token: &str) -> HttpSender`; hand-written `Debug`
  - `pub(crate) enum Round { Empty, Done, Backoff }`
  - `pub(crate) struct Drainer`, `Drainer::new(pace: Duration)`, `drain_once(&mut self, spool: &Spool, sender: &dyn Sender) -> Round`
  - `pub(crate) struct Drain`, `Drain::start(spool: Arc<Spool>, sender: impl Sender, wake: mpsc::Receiver<()>, pace: Duration) -> io::Result<Drain>`
- **Rules:**
  - Posts are `pace` apart, oldest first.
  - After a `Retry`, try the next file once. If that one also returns `Retry`, the round ends `Backoff`. Files that failed this round are tried after the rest.
  - `Sent` then `done`. If `done` fails, the `Drainer` keeps the path in a "sent" set, never posts it again, and retries the delete on later rounds.
  - `Reject` moves the file to `rejected/` and warns once.
  - 401 and 403 warn once ("the server refused the token") and retry.
  - A file that vanished (`NotFound` on read) counts as gone.
  - The `Drain` thread backs off from 1 s, doubling to 300 s, resets on success, wakes on `wake` or after 5 s idle, and calls `prune_rejected` once an hour.
  - Warnings go to stderr and to `tracing` under target `beals_telemetry`, which telemetry never takes.
  - `HttpSender` reads the response body to the end, so ureq can reuse the connection.

- [ ] **Step 1: Port A/deliver.rs's tests** to `Drainer`, then add:
  - `classify_table`: 200 `Sent`; 400 and 413 `Reject`; 401, 403, 408, 429, 500 and 503 `Retry`; 404 `Reject`.
  - `a_failing_body_goes_to_the_back`: a fake answers 500 for file 1 and 200 for the rest. After one round, files 2 and 3 are sent and file 1 is pending.
  - `two_retries_in_a_row_back_off`: all 500 gives `Round::Backoff` after exactly two posts.
  - `failed_done_is_not_resent`: the fake's first `done` fails (make the spool folder's file read-only, or use a `#[cfg(test)]` fault hook in `Spool`). Over two rounds, `post` is called once for that file.
  - `revoked_token_keeps_files_and_backs_off` (Review Focus 4): an always-401 fake gives `Backoff`, nothing is in `rejected/`, and the file is pending.
  - `vanished_file_is_skipped` (Review Focus 5): `purge` between `pending` and `read` (test hook) gives `Done` and no panic.
  - `debug_never_shows_the_token`: `format!("{:?}", HttpSender::new("https://e.example", "tok-123"))` and `Delivery::new(...)` contain neither `tok-123` nor `e.example`. Control: `format!("{:?}", "tok-123")` contains it.
- [ ] **Step 2: Run them.** `mise exec -- cargo nextest run -p beals-telemetry --features delivery drain`. Expected: FAIL.
- [ ] **Step 3: Implement** `drain.rs` as specified. The ureq agent: 10 s global timeout, `http_status_as_error(false)`, `max_redirects(0)`.
- [ ] **Step 4: Run them.** Same command. Expected: PASS.
- [ ] **Step 5: Commit** `feat(beals-telemetry): drain with fair retries and no resends`.

### Task 9: Wire delivery into `start`

**Files:**
- Modify: `src/pipeline.rs`, `src/tee.rs`, `src/delivery/mod.rs`

**Interfaces:**
- Consumes: everything from Tasks 3, 7 and 8.
- Produces:
  - `Tee::new(file: Option<Daily>, spool: Option<SpoolSink>)` (signature changes from Task 3)
  - `pub(crate) struct SpoolSink { spool: Arc<Spool>, signal: Signal, wake: mpsc::Sender<()>, reported: bool }`
- **Behaviour in `start_with`, delivery feature on:**
  - **Off:** `options.delivery` is `None`, the env off-switch is set, or the endpoint doesn't start with `https://`. Then `purge(data_dir)` runs, and no spool is opened.
  - **On:**
    - open `Spool` at `data_dir/spool` with `max_bytes`
    - if `install_id_key` is set, add `KeyValue(install_id_key, install_id(data_dir)?)` to the resource
    - each `Tee` gets a `SpoolSink`
    - with `drain`, start `Drain` with `HttpSender` and `pace`; a spawn failure is warned about, not fatal
  - **Metrics:** register the observable gauge `spool.bytes` (`Spool::bytes`) and the observable counter `spool.refused` (`Spool::refused`) on `meter()`.
  - **Tee writes:** a failing sink doesn't stop the other. `SpoolSink` warns once per stretch of failures and resets `reported` after a successful `put`. `write` returns `Ok` unless every sink failed.

- [ ] **Step 1: Write the tests** (`--features delivery,testing`):
  - `one_line_reaches_file_and_spool`: with `local_files` and delivery (`drain: false`), a span then `flush` leaves one traces line in the file and one `.traces.json` in the spool with the same bytes.
  - `end_to_end_through_a_fake_sender`: a span, a log and a metric, then flush and `Drainer::drain_once` with a fake. Three posts, each body parses as JSON and carries the install ID attribute, and the spool is empty.
  - `delivery_off_purges_the_spool`: a spool with two files, then `start` with `delivery: None`: no files left. Same for `APP_TELEMETRY=off` and for an `http://` endpoint.
  - `spool_failure_keeps_the_file`: the spool is full (`max_bytes` 1) and the daily file still gets the line.
  - `reported_resets_after_success`: two stretches of failures give two warnings (capture the stderr reporter through a `#[cfg(test)]` hook).
- [ ] **Step 2: Run them.** `mise exec -- cargo nextest run -p beals-telemetry --features delivery,testing tee delivery_off end_to_end`. Expected: FAIL.
- [ ] **Step 3: Implement** the wiring.
- [ ] **Step 4: Run them.** Same command, then the whole crate: `mise exec -- cargo nextest run -p beals-telemetry --all-features`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(beals-telemetry): deliver through the spool; purge when off`.

### Task 10: Docs, feature checks, follow-ups, final verification

**Files:**
- Create: `crates/beals-telemetry/README.md` (also the crate docs via `#![doc = include_str!("../README.md")]`), `docs/superpowers/plans/2026-12-15-beals-telemetry-followups.md`
- Modify: `mise.toml` (`features` task), `CLAUDE.md` ("What this is": add `beals-telemetry`)

- [ ] **Step 1: README with three examples**, as doc tests (`no_run`):
  - **A daemon:** `Options` plus `Delivery::new(option_env!("APP_TELEMETRY_ENDPOINT").unwrap_or(""), option_env!("APP_TELEMETRY_TOKEN").unwrap_or(""), true)`, `init_logging` with `Stderr::SameAsFile`, and a `beals_daemon::stop_plan!` whose last stage is `telemetry (1 s, after ipc, store) => tokio::task::spawn_blocking(|| beals_telemetry::flush(Duration::from_millis(900)))`. Add `beals-daemon` and `tokio` as dev-dependencies.
  - **A client** (tray or CLI): `drain: false`, `flush` on every way out.
  - **alt-tab's distributed build:** `local_files = false`, `off_thread = true`, `file_own_only = true`, `private_targets = vec!["app::console"]`, `Stderr::Directives("warn,app=info")`.
  - Also say: the stage's max time counts in `stop_plan!`'s chain; telemetry is off when the endpoint isn't `https://`; turning delivery off clears the spool.
- [ ] **Step 2: Add to the `features` task** in `mise.toml`:
  - `cargo check -p beals-otlp-file --lib`
  - `cargo check -p beals-telemetry --lib`
  - `cargo check -p beals-telemetry --no-default-features --features delivery --all-targets`
  - `cargo check -p beals-telemetry --no-default-features --features testing --all-targets`
- [ ] **Step 3: Write the follow-ups file.** Each line: the item, and why it waits.
  - move alt-tab's `server/` to its own repo
  - process gauges on Linux and macOS
  - removing personal data from spans (PCPanel-rs follow-up)
  - delete `beals-otlp-file` once upstream publishes
  - shared pacing across apps on one PC
  - each app's switch: PCPanel-rs trims its stop plan to fit the flush stage; alt-tab cleans up its old run folders and drops its `local-telemetry` feature
  - anything found while building
- [ ] **Step 4: Final checks**, one at a time:
  - `mise run fmt`
  - `mise run lint`: no new warnings outside the allows Task 1 allowed
  - `mise run test`: PASS
  - `mise exec -- cargo tree -d -p beals-telemetry --all-features`: no `opentelemetry*` line
  - Linux through WSL (see the gate). macOS comes from CI.
- [ ] **Step 5: Path guard.** `git grep -nIE '[A-Za-z]:[\\/][A-Za-z]|/mnt/|/home/|/Users/' -- . ':!CLAUDE.md'`: no new hits.
- [ ] **Step 6: Commit** `docs(beals-telemetry): README, follow-ups, feature checks`, then run `graphify update .` if `graphify-out/` exists.
