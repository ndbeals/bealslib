# beals-telemetry

Traces, metrics and logs as OTLP JSON files in the app's log folder, a readable log next to them,
and (with the `delivery` feature) a durable spool that one process per PC sends to a collector.
What the owner's apps share.

Start it once, early, then set up logging with the result. `flush` on the way out writes what is
pending and stops recording.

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

## Good to know

- Delivery is off unless the endpoint starts with `https://`. The local files don't depend on it.
- `<ENV_PREFIX>_TELEMETRY=off` (any case) turns all telemetry off for the run, delivery included,
  and deletes what is waiting in the spool, as turning delivery off does.
- Turning delivery off (no `Options::delivery`, or an endpoint that isn't `https://`) deletes what
  is waiting in the spool.
- The `delivery` feature is off by default; the examples above need it (`--all-features`).
