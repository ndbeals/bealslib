# beals-telemetry

Traces, metrics and logs as OTLP JSON files in the app's log folder, a readable log next to them,
and (with the `delivery` feature) a durable spool that one process per PC sends to a collector.
What the owner's apps share.

Start it once, early, then set up logging with the result. `flush` on the way out writes what is
pending and stops recording. `install_panic_hook` logs panics and writes what is pending, and goes on
recording ([below](#panics)).

## A daemon

```no_run
use std::time::Duration;

use beals_daemon::plan::secs;
use beals_telemetry::{Delivery, Options, Readable, Stderr, Telemetry, init_logging};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (log_dir, prefix) = (std::path::PathBuf::from("logs"), "app");
    let mut options = Options::new("appd", prefix, "APP", "1.0.0", log_dir.clone(), "data");
    // Empty when the build has no collector: delivery stays off.
    options.delivery = Some(Delivery::new(
        option_env!("APP_TELEMETRY_ENDPOINT").unwrap_or(""),
        option_env!("APP_TELEMETRY_TOKEN").unwrap_or(""),
        true, // the daemon sends the spool
    ));
    let telemetry = beals_telemetry::start(options).unwrap_or_else(|e| {
        // A telemetry failure must not stop the app.
        eprintln!("telemetry off: {e}");
        Telemetry::off(log_dir, prefix, Vec::new())
    });
    let readable = Readable { stderr: Stderr::SameAsFile, ..Readable::new("appd.log") };
    let _set_level = init_logging(&telemetry, readable)?;
    Ok(())
}

async fn stop() {
    let report = beals_daemon::stop_plan! {
        limit: secs(4);
        ipc (secs(1)) => async {},
        store (secs(2), after [ipc]) => async { Ok::<(), std::io::Error>(()) },
        telemetry (secs(1), after [ipc, store]) => tokio::task::spawn_blocking(|| {
            beals_telemetry::flush(Duration::from_millis(900));
        }),
    }
    .run()
    .await;
    let _ = report;
}
```

The flush stage's max time counts in `stop_plan!`'s longest chain, so the plan's other stages
must leave it room (here 1 s + 2 s + 1 s against a 4 s limit). Give `flush` a little less than the
stage's max.

## A client (tray or CLI)

A client only adds to the spool; the daemon sends it. Flush on every way out of `main`, early
returns and errors included.

```no_run
use std::time::Duration;

use beals_telemetry::{Delivery, Options, Readable, Telemetry, init_logging};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (log_dir, prefix) = (std::path::PathBuf::from("logs"), "app");
    let mut options = Options::new("app", prefix, "APP", "1.0.0", log_dir.clone(), "data");
    options.delivery = Some(Delivery::new(
        option_env!("APP_TELEMETRY_ENDPOINT").unwrap_or(""),
        option_env!("APP_TELEMETRY_TOKEN").unwrap_or(""),
        false, // the daemon sends the spool
    ));
    let telemetry = beals_telemetry::start(options).unwrap_or_else(|e| {
        // A telemetry failure must not stop the app.
        eprintln!("telemetry off: {e}");
        Telemetry::off(log_dir, prefix, Vec::new())
    });
    let _set_level = init_logging(&telemetry, Readable::new("app.log"))?;
    let result = run();
    beals_telemetry::flush(Duration::from_secs(1));
    result
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    Ok(())
}
```

## A distributed build with no local files

A build that ships to other people's PCs writes no OTLP files; delivery is the only telemetry
output. The readable log stays (it is how a user reports a problem), but it takes only the app's
own targets, because other crates' messages can carry paths, and `app::console` shows on stderr
only.

```no_run
use beals_telemetry::{Delivery, Options, Readable, Stderr, Telemetry, init_logging};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (log_dir, prefix) = (std::path::PathBuf::from("logs"), "app");
    let private = vec!["app::console"];
    let mut options = Options::new("app", prefix, "APP", "1.0.0", log_dir.clone(), "data");
    options.local_files = false;
    options.private_targets = private.clone();
    options.delivery = Some(Delivery::new(
        option_env!("APP_TELEMETRY_ENDPOINT").unwrap_or(""),
        option_env!("APP_TELEMETRY_TOKEN").unwrap_or(""),
        true,
    ));
    let telemetry = beals_telemetry::start(options).unwrap_or_else(|e| {
        // A telemetry failure must not stop the app.
        eprintln!("telemetry off: {e}");
        Telemetry::off(log_dir, prefix, private)
    });
    let readable = Readable {
        off_thread: true,
        file_own_only: true,
        stderr: Stderr::Directives("warn,app=info".into()),
        ..Readable::new("app.log")
    };
    let _set_level = init_logging(&telemetry, readable)?;
    Ok(())
}
```

## An app with a folder for each run

A desktop app whose runs are looked at one by one. Its distributed build writes no files at all: set
`local_files` and `Readable::file` to `false` there.

```no_run
use beals_telemetry::{Delivery, Files, Options, Readable, Stderr, init_logging};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = Options::new("app", "app", "APP", "1.0.0", "logs", "data");
    options.files = Files::PerRun; // logs/2026-12-02_14-15-17_49448/traces-2026-12-02.jsonl
    options.keep_days = Some(30); // `None` keeps every run
    let mut delivery = Delivery::new(
        option_env!("APP_TELEMETRY_ENDPOINT").unwrap_or(""),
        option_env!("APP_TELEMETRY_TOKEN").unwrap_or(""),
        true,
    );
    // A dev build with no server shares the data folder with a release build: leave its spool alone.
    delivery.keep_unsent = true;
    options.delivery = Some(delivery);
    let telemetry = beals_telemetry::start(options)?;
    let readable = Readable {
        level_var: "APP_LOG", // instead of `RUST_LOG`
        stderr: Stderr::SameAsFile,
        ..Readable::new("app.log") // app-2026-12-02.log in the run's folder
    };
    let _set_level = init_logging(&telemetry, readable)?;
    if let Some(run) = telemetry.run_dir() {
        eprintln!("logging to {}", run.display());
    }
    Ok(())
}
```

## Panics

`install_panic_hook` logs each panic and then writes what is pending, in at most the time it's given. It
shuts nothing down: a daemon that catches a panic keeps its telemetry and its readable log, and the
final `flush` works as ever.

```no_run
use std::time::Duration;

use beals_telemetry::{PanicMessages, install_panic_hook, withhold_panic_messages};

install_panic_hook(PanicMessages::Full, Duration::from_secs(1));

// This parser's panics could quote the file, which has passwords in it: only where they happened is
// logged, though the hook shows messages in full.
let settings = withhold_panic_messages(|| "volume = 3".to_owned());
# drop(settings);
```

- `withhold_panic_messages` covers its closure on the current thread. A thread or task started in it, or a
  future that it makes and something else polls, needs a call of its own.
- When the panic ends the process, what is recorded after the hook is lost: by `Drop`s during the
  unwinding, by other threads, and spans that are still open. A `flush` after a `catch_unwind` around
  `main`'s work keeps them.
- The hook writes the metrics at most every 10 s, since each write repeats all of them. Panics in a loop
  don't fill the files or the spool with them, and a panic that ends the process can lose the last 10 s.
- With `Readable::off_thread`, the hook also waits until the lines queued so far are in the file. A queue
  that is full (its lines are being dropped) or a disk that is slow can take longer than the hook waits.

## Reading the files

`beals apply telemetry` gives a project the tasks `view` and `view:import` (a viewer in the browser), `sql` (DuckDB with
the views `metrics`, `latest`, `spans` and `log_records`) and `report`. They read what `Files::Daily` and `Files::PerRun`
write.

## What the spool reports

With delivery on, these go out with the app's own metrics:

| metric | what it is |
|---|---|
| `spool.bytes` (`By`) | the size of the spool, `rejected/` included; no value until the first batch is written |
| `spool.refused` | batches **this PC turned away** because the spool was full: they are lost |
| `spool.rejected` | batches **the server refused** for good (a 400, say), now in `rejected/` |
| `spool.auth_failures` | requests answered with 401 or 403: the server refused the token, and the batches wait |

The last two come from the process that sends (`Delivery::drain`). They count from that process's start,
like every counter here. While the token is refused nothing gets through, `spool.auth_failures` included:
it reaches the server only once a token works again, in the batches that waited. Until then only the local
files, the readable log and stderr show it.

## Good to know

- Delivery is off unless the endpoint starts with `https://`. The local files don't depend on it, nor it
  on them: when the log folder can't be written to, `start` goes on without the files, says so once on
  stderr, and `Telemetry::lost_files` gives the error. It fails only when there is no way to send either.
- A root process on Linux or macOS writes nothing in a folder that someone else can change, such as the
  user's own under `sudo`: it would follow symlinks they planted. The log folder then counts as one that
  can't be written to, and nothing is sent from such a data folder. `Options::log_dir` has the rules.
- Telemetry takes only targets that start with `Options::target_prefix`. Add `"beals_"` to
  `Options::extra_targets` for the warnings of the other shared crates (a backup that failed, a shutdown stage
  that timed out); they can hold paths. Whatever these two say, this crate's own lines stay out, except the
  panic hook's.
- `<ENV_PREFIX>_TELEMETRY=off` (any case) turns all telemetry off for the run, delivery included.
- What a run that doesn't send does with the batches that wait in the spool:

  | | `keep_unsent: false` | `keep_unsent: true` |
  |---|---|---|
  | `Options::delivery` is `None` (the user opted out for good) | deleted | (no `Delivery`) |
  | `<ENV_PREFIX>_TELEMETRY=off` | deleted | left as it is |
  | the endpoint isn't `https://` | deleted | left as it is |

  "Left as it is" means nothing is sent, added or deleted. An empty `Options::data_dir` means that there is
  no spool: nothing is sent, and the current folder isn't touched.
- White space around the endpoint and the token is ignored. If no request can be made with them even so (no
  valid URL, or a line break inside the token), the process that sends warns once when it starts, and the
  batches wait in the spool, as with a token that the server refuses.
- Batches the server refused for good stay in `spool/rejected/` for `Delivery::keep_rejected` (14
  days; `None` is until the space is needed). When a new batch doesn't fit in `max_bytes`, the oldest
  of them are deleted to make room. Only batches that wait to be sent can fill the spool. A warning on
  stderr and in the readable log says when it passes half of `max_bytes` (once per process) and when it
  starts to turn batches away.
- With `Readable::off_thread`, `flush` also waits for the queued lines, as long as its limit allows. A console
  that hangs doesn't keep the last metrics from being written, nor the other way round. `TimedOut` means
  that something wasn't written in time.
- Files older than `Options::keep_days` (14, besides today's) are deleted at the start and at each new day,
  the readable log's too. The day in the name counts, and a file whose name isn't exactly one of the app's
  stays. With `Files::PerRun` a run's folder goes when its newest file is older than that (at least 1 day).
- `Files::Daily` names the readable log by UTC date and the OTLP files by local date;
  `Files::PerRun` uses the local date for all of them.
- In the level's variable (`RUST_LOG`, or `Readable::level_var`) the directives that are valid count, and the
  others are named once on stderr. `Readable::level_adds` adds them to `default_level`: `app=debug` then
  keeps `info` for everything else, and a bare `warn` still takes `info`'s place.
- `Telemetry::off` logs as `Files::Daily` does.
- The `delivery` feature is off by default; the examples above need it (`--all-features`).
