# beals-daemon

Finding, starting, stopping and shutting down a per-instance background daemon. It builds on
[beals-instance](https://github.com/ndbeals/bealslib/tree/main/crates/beals-instance) (instances, folders, the lock). The IPC itself stays in your
app: you tell this crate how to connect, ask the daemon for its info and request a shutdown.

## Describe your IPC: `Daemon`

```rust,no_run
use beals_daemon::{Connect, Daemon};
use beals_instance::Instance;

# struct MyClient;
# struct MyInfo { protocol_version: String }
# type MyError = std::io::Error;
struct MyDaemon { /* e.g. a Home, to find the endpoint */ }

impl Daemon for MyDaemon {
    type Client = MyClient;
    type Error = MyError; // std::error::Error + Send + Sync + 'static
    type Info = MyInfo;   // your daemon's info reply, with the protocol version in it

    async fn connect(&self, instance: &Instance) -> Result<MyClient, Connect<MyError>> {
        // Connect::NotRunning when nothing is listening, Connect::Failed(e) for anything else.
        todo!()
    }
    async fn info(&self, client: &MyClient) -> Result<MyInfo, MyError> { todo!() }
    fn protocol_of(info: &MyInfo) -> &str { &info.protocol_version }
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
#     type Info = String;
#     async fn info(&self, _: &()) -> std::io::Result<String> { todo!() }
#     fn protocol_of(info: &String) -> &str { info }
#     async fn shutdown(&self, _: &()) -> std::io::Result<()> { todo!() }
# }
# async fn run() -> Result<(), Box<dyn std::error::Error>> {
# let (my_daemon, home, instance) = (MyDaemon, beals_instance::Home::new(beals_instance::App::new("myapp", "myapp", "MYAPP"))?, Instance::default_instance());
use beals_daemon::{ExeSpec, StartOptions, Started, connect_or_start, spawn_detached};

const EXE: ExeSpec = ExeSpec { name: "mydaemon", env_var: "MYAPP_DAEMON_PATH" };

# let hook = |mut cmd: std::process::Command| spawn_detached(&mut cmd).map(Started::Child);
let mut opts = StartOptions::new(EXE);
opts.hook = Some(&hook);
let client = connect_or_start(&my_daemon, &home, &instance, &opts).await?;
# let _: () = client;
# Ok(())
# }
```

Without a hook the daemon is spawned detached. A hook gets the ready command line and returns
`Started::Child(child)` or `Started::Elsewhere` (something else started it).

lghub-rs: run the elevated [autostart entry](#start-at-sign-in-autostart) when there is one, else spawn.

```rust,no_run
# use beals_daemon::{Started, spawn_detached};
use std::io::ErrorKind::{NotFound, Unsupported};

let hook = |mut cmd: std::process::Command| match beals_daemon::Autostart::new("lghub-rs").start() {
    // No elevated entry, or an OS that has none.
    Err(e) if matches!(e.kind(), NotFound | Unsupported) => spawn_detached(&mut cmd).map(Started::Child),
    started => started,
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
to the current executable, then `PATH`. A variable that's set and not empty is the only place
looked in: if it doesn't name a file, that's an error ("MYAPP_DAEMON_PATH names …, which isn't a
file"; `StartError::Spawn` with kind `NotFound`), so a mistyped path never starts another daemon.
When elevated, the variable and `PATH` are ignored,
since a user can write both, so the daemon must sit next to an elevated client, or the app must
pass an explicit path (`StartOptions::explicit_exe`); there is no opt-out. `find_exe` looks
in the variable or next to the current executable only, and gives `None` instead of an error. After connecting,
`ensure_compatible(&daemon, &client, ours)` checks the protocol version (semver; a `0.x` minor
change breaks) and gives back the daemon's whole `Info`; `protocol_compatible` is the bare check.
`compatible_within` does the same with a limit: a daemon that takes the connection and then says nothing
is `CompatError::NotAnswering`.

## Start at sign-in: `Autostart`

```rust,no_run
# fn main() -> std::io::Result<()> {
use beals_daemon::Autostart;

let entry = Autostart::new("myapp");
let elevated = false; // true: with the user's full rights, without a prompt
entry.register(&std::env::current_exe()?, &["--instance", "default"], elevated)?;
assert!(entry.is_registered()?);
entry.unregister()?; // fine when there is none
# Ok(())
# }
```

The API is the same on every OS. A plain entry is a value of the user's `Run` registry key on
Windows, a launchd agent in `~/Library/LaunchAgents` on macOS, and elsewhere a file in the XDG
`autostart` folder, which only a desktop reads (not a server without one). Only Windows has elevated
entries, as Task Scheduler tasks; elsewhere asking for one fails with `Unsupported`. A name has one entry: registering either kind replaces the other, and
`is_registered` and `unregister` see both. Registering an elevated entry, and replacing or removing
one, takes an elevated process: it fails with `PermissionDenied` in any other, and never prompts.
**The program of an elevated entry must be where only administrators can write** (`Program Files`),
or any program of the user can replace it and run with full rights.

**Put the user in the name of an elevated entry**: `format!("myapp-{}", beals_platform::user_id()?)`. Task names are
the PC's, so under one name for all a second account that turns autostart on replaces the first one's entry.

An app that isn't elevated runs its own program with a command that registers the entry, after Windows' prompt:

```rust,no_run
# fn main() -> std::io::Result<()> {
// Blocks while the prompt is open. `PermissionDenied`: the user said no. As for the entry, the program must
// be where only administrators can write.
let code = beals_platform::run_elevated(&std::env::current_exe()?, &["autostart", "on"])?;
if code != 0 {
    // `myapp autostart on` calls `register(.., true)`, and says here that it failed.
}
# Ok(())
# }
```

`start` has the OS run an elevated entry now (`Started::Elsewhere`). `NotFound` means there is none;
a plain entry counts as none, since spawning the daemon does the same. Any other error is a failure.

## Stop it: `stop_daemon`

```rust,no_run
# use beals_daemon::{Connect, Daemon};
# use beals_instance::Instance;
# struct MyDaemon;
# impl Daemon for MyDaemon {
#     type Client = ();
#     type Error = std::io::Error;
#     async fn connect(&self, _: &Instance) -> Result<(), Connect<std::io::Error>> { todo!() }
#     type Info = String;
#     async fn info(&self, _: &()) -> std::io::Result<String> { todo!() }
#     fn protocol_of(info: &String) -> &str { info }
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

It asks the daemon to shut down, then waits until that daemon has gone: the lock is free, or a new daemon has
it already. What needs the lock or the daemon's file free, such as an update, then calls `wait_stopped`, which
waits for as long as anything holds the lock. The timeout (default 10 s) includes the time it took to reach
a daemon that was starting or stuck. The request ends after the same time, so a hung daemon holds a stop up
for twice the timeout at most. If the request fails, the error is given only when the daemon is still there at
the end of the timeout: it may have been on its way out. `force_stop(&paths, "mydaemon", &spec)` ends the process
named in the PID file, but only after checking that it is the daemon's executable and holds the
lock (Linux: the kernel says so) or started before the PID file was written (Windows, macOS). Any
other process gives `StopError::UnverifiedPid`, which names the file it expected ("not
mydaemon.exe, or started after the file was written"). When root acts for a user, macOS ends only
a daemon that runs as that user.

## Keep it running from a tray: `Supervisor`

It starts the daemon again after a crash, and gives up after three within 60 s. A start that fails counts as a
crash, however long it takes, and is tried again after a pause: 5 s if it was the only one lately, else 20 s. Each
step ends with a connection to a compatible daemon or with the reason there is none, so the app keeps its own
commands and events:

```rust,no_run
# use beals_daemon::{Connect, Daemon, Down, Ended, ExeSpec, StartOptions, Supervisor};
# use beals_instance::Instance;
# struct MyDaemon;
# impl Daemon for MyDaemon {
#     type Client = ();
#     type Error = std::io::Error;
#     async fn connect(&self, _: &Instance) -> Result<(), Connect<std::io::Error>> { todo!() }
#     type Info = String;
#     async fn info(&self, _: &()) -> std::io::Result<String> { todo!() }
#     fn protocol_of(info: &String) -> &str { info }
#     async fn shutdown(&self, _: &()) -> std::io::Result<()> { todo!() }
# }
# enum Command { Open, Quit }
# /// Follows the daemon's events until the connection ends. `None`: Quit was chosen.
# async fn follow(client: (), commands: &mut tokio::sync::mpsc::UnboundedReceiver<Command>) -> Option<Ended> { todo!() }
# fn show(tooltip: &str) {}
# async fn run(mut commands: tokio::sync::mpsc::UnboundedReceiver<Command>) -> Result<(), Box<dyn std::error::Error>> {
# const EXE: ExeSpec = ExeSpec { name: "mydaemon", env_var: "MYAPP_DAEMON_PATH" };
# let (my_daemon, home, instance) = (MyDaemon, beals_instance::Home::new(beals_instance::App::new("myapp", "myapp", "MYAPP"))?, Instance::default_instance());
let start = StartOptions::new(EXE);
let mut supervisor = Supervisor::new(&my_daemon, &home, &instance, "1.0.0", "mydaemon", start);
let mut next = supervisor.start().await;
loop {
    next = match next {
        Ok(client) => {
            show("running");
            match follow(client, &mut commands).await {
                Some(ended) => supervisor.ended(ended).await, // restarts it after a crash
                None => break,
            }
        }
        Err(down) => {
            show(match down {
                Down::Stopped => "stopped",
                Down::GaveUp => "stopped working: click to try again",
                Down::NeedsRestart => "needs a restart: click to restart it",
                Down::NotAnswering => "doesn't answer: click to restart it",
            });
            tokio::select! {
                next = supervisor.wait(down) => next, // someone else started one
                command = commands.recv() => match command {
                    Some(Command::Open) => supervisor.restart(down).await,
                    Some(Command::Quit) | None => break,
                },
            }
        }
    };
}
supervisor.stop().await?;
# Ok(())
# }
```

`restart` asks an incompatible or hung daemon to stop. A hung one that doesn't answer that within 10 s, nor a last
look after it, is killed, as by `force_stop`. One that answered is shutting down and is never killed. If the old
one stays, `restart` ends with `Down::NotAnswering` again, or `Down::GaveUp` if it takes no connections any more.
Every step can be dropped, to handle a click say. Called again, it goes on with the same start, wait or pause; after a
`restart` that is `start`, since `restart` begins anew. `stop` never kills: a hung daemon makes it fail after 20 s at most.

`Ended::Requested` is for a daemon that said it was asked to stop; the app's own events have to tell. At the end of
the user's session (`beals_platform::SessionEvent::Ending`) leave the loop, or it would start the daemon again.
The icon comes from the `tray-icon` crate, and the message loop it needs on Windows is
`beals_platform::windows::MessageLoop`.

A program that starts itself as a child, to come back after a crash, uses `run_restarting`, with the same limit:

```rust,no_run
# fn main() -> std::io::Result<()> {
let exe = std::env::current_exe()?;
let status = beals_daemon::run_restarting(|| {
    let mut child = std::process::Command::new(&exe);
    child.arg("--child");
    child
})?; // a crash (`is_crash`) means that it gave up
# let _ = status;
# Ok(())
# }
```

## Shut down in order: `stop_plan!`

The stages, their time limits and their order are checked when the app compiles: it fails if two
stages share a name, they form a cycle, a stage comes after a `rest_of_limit` one, or the longest chain
(or an `until`) is over `limit` or over `LOGOFF_LIMIT` (4.5 s, where Windows ends a process after logoff). PCPanel-rs:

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
- Stages that don't wait for each other run side by side.
- `rest_of_limit`, right after the time: the stage may run until `limit` has passed since the plan
  started, so it also gets what earlier stages left. Its own time is what it's sure to get. Any number
  of final stages can have it: `devices (ms(2500), rest_of_limit, after [ipc])` beside
  `store (ms(500), rest_of_limit, after [ipc])`. Nothing can come after one.
- `until t`, in the same place, is for stages that others come after: the stage may run until `t` has
  passed since the plan started, so stages in a row can share one point (below).
- A stage past its time limit is dropped (`TimedOut`); a failure or panic, also in that drop, is logged and
  does not stop the other stages.
- A stage returns `()` or `Result<(), E: Display>`. The limits are constant expressions.

Here `ipc` often ends at once. `devices`, `overlay` and `audio` then have nearly 2 s between them, and
500 ms when `ipc` takes all its time; `store` has 2 s either way:

```rust
use beals_daemon::plan::{ms, secs};

let stop = beals_daemon::stop_plan! {
    limit: secs(4);
    ipc     (ms(1500))                                => async { /* .. */ },
    devices (ms(500), until secs(2), after [ipc])     => async { /* .. */ },
    overlay (ms(0),   until secs(2), after [devices]) => async { /* .. */ },
    audio   (ms(0),   until secs(2), after [overlay]) => async { /* .. */ },
    store   (secs(2), rest_of_limit, after [audio])   => async { /* .. */ },
};
# drop(stop);
```

The first time is what a stage is sure to get, and its worst-case end is that time after the stages before
it, or its `until` if that's later. A stage with `ms(0)` may have nothing left. It's still polled once, so
work that's done already is `Ok`.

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

The signals are Ctrl+C, SIGTERM and SIGHUP (a closed terminal; not under `nohup`) on Unix, and Ctrl+C and console close on Windows.

## Log-off and shutdown on Windows: `request_holding`

`on_os_signals` can't be relied on for these. Per Microsoft's `SetConsoleCtrlHandler` page (which
covers Windows 7 to 10), Windows doesn't send their console events to a process that loads
`user32.dll` (any program with a window, and any that uses beals-platform's watches). By the
`HandlerRoutine` page it also ends other interactive programs before it sends them. Neither is
tested here: both claims come from those pages. Use
[beals-platform](https://github.com/ndbeals/bealslib/tree/main/crates/beals-platform)'s `SessionEvent::Ending`, whose hold makes Windows wait:

```rust,no_run
# mod beals_platform {
#     pub struct Hold;
#     pub enum SessionEvent { Ending(Hold), Woke }
#     pub fn watch_session(_: impl FnMut(SessionEvent) + Send + 'static) -> Result<(), String> { Ok(()) }
# }
use beals_daemon::{Shutdown, plan::secs, stop_plan};
use beals_platform::{SessionEvent, watch_session};

#[derive(Clone)]
enum Why { SessionEnding }

# async fn run() -> Result<(), String> {
let shutdown = Shutdown::<Why>::default();
let ending = shutdown.clone();
let session = watch_session(move |event| {
    if let SessionEvent::Ending(hold) = event {
        ending.request_holding(Why::SessionEnding, hold);
    }
})?;

shutdown.token().cancelled().await;
stop_plan! {
    limit: secs(4);
    devices (secs(4)) => async { /* ... */ },
}
.run()
.await;
shutdown.finished(); // drops the hold: Windows goes on
drop(session);       // after `finished`: dropping the watch waits for a hold that's still kept
# Ok(())
# }
```

Windows waits at most `ENDING_HOLD_LIMIT` (4.5 s, the same as `LOGOFF_LIMIT`). A hold that comes while
the daemon is already stopping is kept too, and one that comes after `finished` is dropped at once.

## Tests

The lifecycle tests use a real `beals-test-daemon` binary (feature `test-daemon`). One test,
`live_root_daemon_acts_for_the_user`, runs the daemon as root through `sudo -n`. It is ignored by
default and skips itself unless `BEALS_SUDO_TESTS=1` is set and `sudo -n true` works. It uses the
test app's real config folder and removes the file it makes there.

On Windows, `live_each_kind_of_entry_replaces_the_other` registers real autostart entries under a
name of its own and removes them. It is ignored by default and skips itself unless
`BEALS_LIVE_AUTOSTART=1` is set. Run it from an elevated prompt too: only there does it make the
scheduled task.
