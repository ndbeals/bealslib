# beals-daemon

Finding, starting, stopping and shutting down a per-instance background daemon. It builds on
[beals-instance](../beals-instance) (instances, folders, the lock). The IPC itself stays in your
app: you tell this crate how to connect, ask the protocol version and request a shutdown.

## Describe your IPC: `Daemon`

```rust,no_run
use beals_daemon::{Connect, Daemon};
use beals_instance::Instance;

# struct MyClient;
# type MyError = std::io::Error;
struct MyDaemon { /* e.g. a Home, to find the endpoint */ }

impl Daemon for MyDaemon {
    type Client = MyClient;
    type Error = MyError; // std::error::Error + Send + Sync + 'static

    async fn connect(&self, instance: &Instance) -> Result<MyClient, Connect<MyError>> {
        // Connect::NotRunning when nothing is listening, Connect::Failed(e) for anything else.
        todo!()
    }
    async fn protocol(&self, client: &MyClient) -> Result<String, MyError> { todo!() }
    async fn shutdown(&self, client: &MyClient) -> Result<(), MyError> { todo!() }

    // Optional: how a protocol mismatch reads, "mydaemon speaks protocol 2.0.0, this client
    // expects 1.0.0; run `myapp daemon restart`". The defaults are "the daemon" and
    // "restart the daemon".
    fn name(&self) -> &str { "mydaemon" }
    fn restart_hint(&self) -> Option<String> { Some("run `myapp daemon restart`".into()) }
}
```

## Start it: `connect_or_start`

It connects, or starts the daemon and waits until it answers (default 5 s). A daemon that exits
early is reported with its exit code (`StartError::Exited`); `EXIT_ALREADY_RUNNING` (3) means it
lost the lock race, and the start keeps connecting to the winner. A start that outlasts the wait
is `StartError::Timeout` ("the daemon did not come up within 5 seconds; see the logs in …"). A
missing executable is `StartError::Spawn` with kind `NotFound` ("could not start the daemon:
daemon executable not found; tried …").

```rust,no_run
# use beals_daemon::{Connect, Daemon};
# use beals_instance::Instance;
# struct MyDaemon;
# impl Daemon for MyDaemon {
#     type Client = ();
#     type Error = std::io::Error;
#     async fn connect(&self, _: &Instance) -> Result<(), Connect<std::io::Error>> { todo!() }
#     async fn protocol(&self, _: &()) -> std::io::Result<String> { todo!() }
#     async fn shutdown(&self, _: &()) -> std::io::Result<()> { todo!() }
# }
# async fn run() -> Result<(), Box<dyn std::error::Error>> {
# let (my_daemon, home, instance) = (MyDaemon, beals_instance::Home::new(beals_instance::App::new("myapp", "myapp", "MYAPP"))?, Instance::default_instance());
use beals_daemon::{ExeSpec, StartOptions, Started, connect_or_start, spawn_detached};

const EXE: ExeSpec = ExeSpec { name: "mydaemon", env_var: "MYAPP_DAEMON_PATH" };

# let hook = |mut cmd: std::process::Command| spawn_detached(&mut cmd).map(Started::Child);
let mut opts = StartOptions::new(EXE, "mydaemon"); // the lock file stem
opts.hook = Some(&hook);
let client = connect_or_start(&my_daemon, &home, &instance, &opts).await?;
# let _: () = client;
# Ok(())
# }
```

Without a hook the daemon is spawned detached. A hook gets the ready command line and returns
`Started::Child(child)` or `Started::Elsewhere` (something else started it).

lghub-rs: run the scheduled task when it exists (Windows), else spawn.

```rust,no_run
# use beals_daemon::{Started, spawn_detached};
# fn task_exists(_: &str) -> bool { false }
let hook = |mut cmd: std::process::Command| {
    #[cfg(windows)]
    if task_exists("lghub-rs") {
        return beals_daemon::start_via_task("lghub-rs"); // schtasks /run, no console
    }
    spawn_detached(&mut cmd).map(Started::Child)
};
```

PCPanel-rs: add the trace, then spawn.

```rust,no_run
# use beals_daemon::{Started, spawn_detached};
let hook = |mut cmd: std::process::Command| {
    tracing::info!(command = ?cmd, "starting the daemon");
    spawn_detached(&mut cmd).map(Started::Child)
};
```

The executable is found by `daemon_exe(&spec, explicit)`: the explicit path, the `env_var`, next
to the current executable, then `PATH`. When elevated, the variable and `PATH` are ignored,
since a user can write both, so the daemon must sit next to an elevated client, or the app must
pass an explicit path (`StartOptions::explicit_exe`); there is no opt-out. `find_exe` is the same lookup without the error. After connecting,
`ensure_compatible(&daemon, &client, ours)` checks the protocol version (semver; a `0.x` minor
change breaks), and `protocol_compatible` is the bare check.

## Stop it: `stop_daemon`

```rust,no_run
# use beals_daemon::{Connect, Daemon};
# use beals_instance::Instance;
# struct MyDaemon;
# impl Daemon for MyDaemon {
#     type Client = ();
#     type Error = std::io::Error;
#     async fn connect(&self, _: &Instance) -> Result<(), Connect<std::io::Error>> { todo!() }
#     async fn protocol(&self, _: &()) -> std::io::Result<String> { todo!() }
#     async fn shutdown(&self, _: &()) -> std::io::Result<()> { todo!() }
# }
# async fn run() -> Result<(), Box<dyn std::error::Error>> {
# let (my_daemon, home, instance) = (MyDaemon, beals_instance::Home::new(beals_instance::App::new("myapp", "myapp", "MYAPP"))?, Instance::default_instance());
use beals_daemon::{StopOptions, StopOutcome, stop_daemon};

let mut stop = StopOptions::new("mydaemon");
stop.tray = Some(("mytray", beals_daemon::DEFAULT_TRAY_WAIT)); // optional: report a tray left open
match stop_daemon(&my_daemon, &home, &instance, &stop).await? {
    StopOutcome::Stopped => {}
    StopOutcome::StoppedTrayOpen => {}
    StopOutcome::NotRunning => {}
}
# Ok(())
# }
```

It asks the daemon to shut down, then waits (default 10 s) for the lock to be free
(`wait_stopped` does that wait alone). `force_stop(&paths, "mydaemon", &spec)` ends the process
named in the PID file, but only after checking that it is the daemon's executable; any other
process gives `StopError::UnverifiedPid`, which names the file it expected ("not mydaemon.exe, or
started after the file was written").

## Shut down in order: `stop_plan!`

The stages, their time limits and their order are checked when the app compiles: it fails if two
stages share a name, they form a cycle, or the longest chain is over `limit` or over
`LOGOFF_LIMIT` (4.5 s, where Windows ends a process after logoff). PCPanel-rs:

```rust,no_run
use beals_daemon::plan::{ms, secs};
use beals_daemon::stop_plan;

# struct Part;
# impl Part { async fn stop(&self) {} async fn release_devices(&self) {} async fn flush(&self) {} fn remove(&self) {} }
# async fn run() {
# let (ipc, hid, store, tray) = (Part, Part, Part, Part);
let stop = stop_plan! {
    limit: ms(4500);
    ipc   (ms(1500))                   => async { ipc.stop().await },
    hid   (ms(500),  after [ipc])      => async { hid.release_devices().await },
    store (secs(2),  after [ipc, hid]) => async { store.flush().await },
    tray  (ms(500),  needs [store])    => async { tray.remove() },
};
let report = stop.run().await; // report.stages: (name, Outcome) in the order they ended
# let _ = report;
# }
```

- `after [a]`: start once `a` has ended, however it ended.
- `needs [a]`: start only if `a` ended `Ok`, else the stage is `Skipped`.
- A stage past its time limit is dropped (`TimedOut`); a failure or panic is logged and does not
  stop the other stages.
- A stage returns `()` or `Result<(), E: Display>`. The limits are constant expressions.

## Signals: `Shutdown` and `on_os_signals`

```rust,no_run
use beals_daemon::{Shutdown, on_os_signals};

#[derive(Clone)]
enum Why { Requested, Signal }

# async fn run() {
let shutdown = Shutdown::<Why>::default();
on_os_signals(&shutdown, Why::Signal); // needs a Tokio runtime
// from the IPC "shutdown" handler: shutdown.request(Why::Requested);
shutdown.token().cancelled().await;    // the first reason wins
let why = shutdown.reason();
# let _ = why;
# }
```

The signals are Ctrl+C and SIGTERM on Unix, and Ctrl+C, console close, logoff and system
shutdown on Windows.

## Tests

The lifecycle tests use a real `beals-test-daemon` binary (feature `test-daemon`). One test,
`live_root_daemon_acts_for_the_user`, runs the daemon as root through `sudo -n`. It is ignored by
default and skips itself unless `BEALS_SUDO_TESTS=1` is set and `sudo -n true` works. It uses the
test app's real config folder and removes the file it makes there.
