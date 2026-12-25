# beals-ipc

Per-instance local IPC: where an app's daemon listens, how it binds and how a client connects,
and JSON-RPC 2.0 over lines on top. It holds what the apps it was extracted from each used to copy. The
crate holds no app names: the app's `Home` and instance name decide every address.

- **An endpoint** (`Endpoint`): a named pipe on Windows (`\\.\pipe\<prefix>-<SID>-<instance>[-<role>]`,
  reachable by you and SYSTEM only), a socket file on Unix (`<instance folder>/ipc.sock` or
  `<role>.sock`, mode 0600, peers checked by user id).
- **Binding and connecting**, sync (`bind`, `connect`) and, with `tokio`, async (`bind_async`,
  `connect_async`).
- **One request and one answer** (`ask`, `answer`): a message each way within a time limit, without tokio.
- **One window per instance** (`claim_window`): a later start brings the open window to the front, without tokio.
- **JSON-RPC** (feature `rpc`): a server (`rpc::serve`) and a client (`rpc::connect`), one message
  per `\n`-terminated line.
- **`rpc::RpcDaemon`**: [beals-daemon](https://github.com/ndbeals/bealslib/tree/main/crates/beals-daemon)'s `Daemon` over that client, so
  `connect_or_start` works with no glue.
- **`link::Link`** (feature `rpc`): a window's connection to its daemon, which comes back after a loss.
- **An API table** (feature `schema`): one declaration that feeds the `OpenRPC` document and the JSON
  Schema bundle, and `error_codes!`, which declares the app's error codes once.
- **Test helpers** (feature `testing`): a fresh endpoint and server per test.

Works on Windows, Linux and macOS. Not on crates.io: use a git dependency with a tag.

```toml
[dependencies]
beals-ipc = { git = "https://github.com/ndbeals/bealslib", tag = "vX.Y.Z", features = ["rpc"] } # the newest tag
```

| feature | adds |
|---|---|
| `tokio` | `bind_async`, `connect_async` |
| `rpc` (implies `tokio`) | the `rpc` module, including `RpcDaemon`, and `link` |
| `schema` | the `schema` module and the `error_codes!` macro |
| `testing` (implies `rpc`) | the `testing` module |

The README below is checked as doc tests when `rpc`, `schema` and `testing` are all on
(`mise run test`).

## A daemon

Take the instance lock first: it is what lets `bind_async` remove a socket a crashed daemon left
behind (on Unix; on Windows the pipe vanishes with its process). Binding fails if a live daemon
already owns the endpoint.

```rust,no_run
use beals_instance::{App, Home, Instance, acquire};
use beals_ipc::rpc::{NoHooks, serve};
use beals_ipc::{Endpoint, bind_async};
use jsonrpsee::RpcModule;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let home = Home::new(App::new("myapp", "myapp", "MYAPP"))?;
let instance = Instance::default_instance();
let lock = acquire(&home.paths(&instance)?, "myappd")?;
let endpoint = Endpoint::for_instance(&home, &instance, None)?;
let listener = bind_async(&endpoint, Some(&lock))?;

let mut module = RpcModule::new(());
// `RpcDaemon` (below) reads `protocol_version` from this and calls the shutdown method.
module.register_method("daemon.info", |_, _, _| serde_json::json!({ "protocol_version": "1" }))?;
let shutdown = CancellationToken::new();
let stop = shutdown.clone();
module.register_method("daemon.shutdown", move |_, _, _| stop.cancel())?;

// Returns once `shutdown` fires and the connections have wound down.
serve(listener, module, shutdown, Arc::new(NoHooks)).await;
# Ok(())
# }
```

Implement `rpc::Hooks` instead of `NoHooks` for telemetry: it sees the method name, the string
members you name (a trace parent, say), the span it made (`finished` gets it back with the members,
so it can record the outcome on it), the outcome and the duration, never params or results.
A method declared `with_extensions` can read who is calling: `ext.get::<rpc::Peer>()`.

For no span, return `tracing::Span::none()` from `Hooks::span`.

The server takes lines up to 1 MiB (it answers a longer one with error -32007 and a null id, and the client refuses to send one), runs 16 calls at once per connection and queues 256 lines per
connection and per subscription. `Hooks::calls_per_connection` changes the 16: with 1, a connection's
calls are answered one at a time, in the order they were sent.

A connection is over when its client has left or sent a line that isn't UTF-8, or at the shutdown, whatever its calls are doing.
They may go on for 250 ms (not after a bad line), then they are aborted and `Peer::closed` fires. What is left to send has 30 s
more, or 250 ms at a shutdown. While the connection lives, a client may take as long as it likes to read.

To see a client leave while its calls take every slot, the server reads up to 1 MiB of lines that wait. One whose waiting lines
fill that may be noticed only when a call ends.

A method that panics is answered with code -32603, without the panic's message, and the connection lives on. **A subscription
method that panics or returns before `accept` or `reject` answers nothing and keeps its slot** (jsonrpsee-core 0.26.2): call
`pending.reject(error).await` where it can fail.

## Events: `rpc::send_events`

The body of a subscription method: a snapshot first, then each event. Subscribe to the source before you take the snapshot.

```rust
use beals_ipc::rpc::send_events;
use jsonrpsee::RpcModule;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

# fn run(events: broadcast::Sender<String>, shutdown: CancellationToken) -> Result<(), Box<dyn std::error::Error>> {
let mut module = RpcModule::new(());
module.register_subscription("subscribe", "event", "unsubscribe", move |_, pending, _, _| {
    let (live, shutdown) = (events.subscribe(), shutdown.clone());
    async move {
        let mut sink = pending.accept().await?;
        let snapshot = vec!["the state now".to_owned()];
        // `?` tells the client why it ended: an error object with a code.
        send_events(&mut sink, snapshot, live, &shutdown).await?;
        Ok(())
    }
})?;
# Ok(())
# }
```

- **A client that doesn't keep up is ended** with code -32002 (`rpc::codes::LAGGED`), when its buffer is full or the
  `broadcast` channel lagged: it subscribes again and gets a fresh snapshot. Only the snapshot waits for the client.
- **A shutdown ends it** with -32001 (`SHUTTING_DOWN`), also while the snapshot waits. For a last event of the app's own, match
  on `EventsEnded::ShuttingDown` and use `sink.try_send` before returning the error.
- For several sources, or events to leave out, implement `rpc::EventSource` on a struct of your own.

`rpc::codes` has the five codes that the apps share, -32001 to -32005, as constants for `error_codes!` (below).

## A client

```rust,no_run
use beals_instance::{App, Home, Instance};
use beals_ipc::rpc::connect;
use beals_ipc::{CONNECT_TIMEOUT, ConnectError, Endpoint};
use jsonrpsee::core::client::ClientT;
use jsonrpsee::core::rpc_params;

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let home = Home::new(App::new("myapp", "myapp", "MYAPP"))?;
let endpoint = Endpoint::for_instance(&home, &Instance::default_instance(), None)?;
match connect(&endpoint, CONNECT_TIMEOUT, None).await {
    Ok(client) => {
        let info: serde_json::Value = client.request("daemon.info", rpc_params![]).await?;
        println!("{info}");
    }
    // Nothing is listening: no daemon, or one that crashed and left its socket behind.
    Err(ConnectError::NotRunning) => println!("not running"),
    Err(e) => return Err(e.into()),
}
# Ok(())
# }
```

The third argument adds string members to each request and batch (a trace parent, say): pass a
closure in an `Arc`. It runs in the caller's future, so the caller's span is current. A
notification, and the line jsonrpsee sends by itself when a subscription is dropped, get the
members too, but the closure runs when the line is written, where the caller's span is not
current. So their length isn't known in time, and a notification is only checked with 4 KiB kept free for them: longer members can push
a notification near 1 MiB over the server's limit, and it is not received. The client takes lines of any length.

## Start the daemon when it isn't running: `RpcDaemon`

```rust,no_run
use beals_daemon::{ExeSpec, StartOptions, connect_or_start};
use beals_instance::{App, Home, Instance};
use beals_ipc::rpc::RpcDaemon;

const EXE: ExeSpec = ExeSpec { name: "myappd", env_var: "MYAPP_DAEMON_PATH" };

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let home = Home::new(App::new("myapp", "myapp", "MYAPP"))?;
let daemon = RpcDaemon::new(&home);
let opts = StartOptions::new(EXE);
let client = connect_or_start(&daemon, &home, &Instance::default_instance(), &opts).await?;
// `client` is an `rpc::Client`.
# let _ = client;
# Ok(())
# }
```

`RpcDaemon` asks for `daemon.info` and sends `daemon.shutdown`. Of the info it reads `protocol_version`, into `rpc::DaemonInfo`;
`with_info::<T>()` reads a type of your own instead, which implements `rpc::ProtocolInfo`. Set its `timeout` and `members` fields to change the defaults, and `name` and `restart_hint` for how a
protocol mismatch reads ("myappd speaks protocol 9.0.0, this client expects 1.0.0; run `myapp daemon restart`"). `connect_hint` ends the
text of a failed connection with what helps ("the endpoint is busy; if this persists, `myapp daemon stop --force` ends it").

## A connection that comes back: `link::Link`

For a window: it connects on a thread of its own, follows the daemon's events, sends calls, and connects again after a loss. No GPUI, and
any executor can await what it gives.

```rust,no_run
use beals_daemon::{Daemon, ExeSpec, StartOptions, StopOptions, connect_or_start, stop_daemon};
use beals_instance::{App, Home, Instance};
use beals_ipc::link::{CallError, Connector, Down, Link, Reach, Update, check};
use beals_ipc::rpc::{Client, RpcDaemon};
use jsonrpsee::core::ClientError;
use jsonrpsee::core::client::{ClientT, Subscription, SubscriptionClientT};
use jsonrpsee::core::rpc_params;

const EXE: ExeSpec = ExeSpec { name: "myappd", env_var: "MYAPP_DAEMON_PATH" };

struct MyApp { home: Home, instance: Instance }

impl Connector for MyApp {
    type Event = serde_json::Value;

    async fn connect(&mut self, reach: Reach) -> Result<Client, Down> {
        let daemon = RpcDaemon::new(&self.home);
        if reach == Reach::Restart {
            let stop = StopOptions::new("myappd");
            stop_daemon(&daemon, &self.home, &self.instance, &stop).await.map_err(Down::failed)?;
        }
        let client = if reach == Reach::Connect {
            daemon.connect(&self.instance).await?
        } else {
            let start = StartOptions::new(EXE);
            connect_or_start(&daemon, &self.home, &self.instance, &start).await.map_err(Down::failed)?
        };
        check(&daemon, client, "1.0.0").await
    }

    async fn subscribe(&self, client: &Client) -> Result<Subscription<Self::Event>, ClientError> {
        client.subscribe("subscribe", rpc_params![], "unsubscribe").await
    }
}

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let home = Home::new(App::new("myapp", "myapp", "MYAPP"))?;
let (link, mut updates) = Link::open(MyApp { home, instance: Instance::default_instance() })?;

// Another task than the loop below, which gives the calls their answers.
let calls = link.clone();
tokio::spawn(async move {
    let renamed = calls.change(async |client| client.request::<(), _>("rename", rpc_params!["new"]).await);
    match renamed.await {
        Ok(()) => println!("renamed"),
        Err(CallError::Offline) => println!("not sent: there is no connection"),
        Err(e) => println!("{e}"),
    }
});

while let Some(update) = updates.next().await {
    match update {
        Update::Connecting | Update::Connected => {}
        Update::Down(Down::Incompatible { .. }) => link.connect(Reach::Restart), // better: offer it
        Update::Down(why) => println!("{why:?}"),
        Update::Subscribed => {} // what is known is old: read it again, unless the daemon sends a snapshot
        Update::Event(event) => println!("{event}"),
    }
}
# Ok(())
# }
```

- **Only the first attempt starts the daemon**, and one that the user asks for with `link.connect(Reach::Start)`. After a loss it looks every second,
  and tells only what is news.
- **`change` goes in order, one at a time; `read` goes beside.** Without a connection both are refused (`CallError::Offline`) and nothing is kept.
  After `Lost` or `NoAnswer`, what was asked for may have been done.
- **An answer comes after the updates that came before it**, because `updates.next()` gives it. So never await a call in the
  loop around `updates.next()`: the answer wouldn't come. When the daemon numbers its states, `change_at_revision` also waits for the event
  that belongs to the change (needs `Connector::revision`).
- **A daemon that hangs is told from a slow one** by a ping after 5 s, which has 5 s for its answer: `Down::NotAnswering`. A link has up to ten
  calls under way (eight reads, a change and the ping), so a daemon whose `Hooks::calls_per_connection` is lower can look hung during a
  call of over 10 s.
- **`Connector::CHANGE_LIMIT` limits each change as well.** The daemon may still be at one that was given up. When a ping gets no answer
  after that, the link tells `Down::Lost` and connects anew, which ends such changes, and the new attempt says whether the daemon hangs.
- **At quit, await `link.close()`** (in GPUI, from `cx.on_app_quit`), so that the last changes are still made. It waits as long as they take: GPUI
  gives up by itself, elsewhere add a time limit.

A tray that keeps its daemon running uses `beals_daemon::Supervisor` for the connection instead, and `link::Events` for a subscription that is
made again when the daemon ends it. Connect again when `next` gives `None`: the connection has ended, or no new
subscription came within 5 s.

## Document the API: `schema::Api`

```rust
use beals_ipc::schema::{Api, method, param};

// One line per error code: the enum, `ALL`, `DOCS`, `code`, `name` and `description` come from it.
beals_ipc::error_codes! {
    /// The app's JSON-RPC errors.
    pub enum ErrorCode {
        /// A subscriber fell behind.
        Lagged = beals_ipc::rpc::codes::LAGGED => "The subscriber fell behind.",
        /// The profile is not there.
        NotFound = -32006 => "No such profile.",
    }
}

let api = Api {
    title: "My daemon",
    bundle_title: "My daemon IPC types",
    version: "1", // the protocol version
    notification_key: "x-myapp-notification",
    methods: vec![
        method("daemon.info", "The daemon's version.", vec![], |g| g.subschema_for::<String>()),
        method(
            "profile.get",
            "One profile by name.",
            vec![param("name", |g| g.subschema_for::<String>())],
            |g| g.subschema_for::<Vec<String>>(),
        ),
    ],
    errors: ErrorCode::DOCS,
};
let openrpc = api.openrpc_document();      // serve it as `rpc.discover`
let types = api.json_schema_bundle();      // for the typed clients
assert_eq!(api.method_names(), ["daemon.info", "profile.get"]);
assert_eq!((ErrorCode::Lagged.code(), ErrorCode::NotFound.code()), (-32002, -32006));
# let _ = (openrpc, types);
```

Add a test that writes both documents to a file and compares them with the one in the repo, so a
changed type fails the build until the file is regenerated. A method with a subscription takes a
`MethodDoc` with `notification: Some(NotificationDoc { .. })`.

## Only the endpoint layer: `Endpoint::raw`

No JSON-RPC, no tokio: bind, accept and connect, as an app with its own protocol would. `raw`
takes an exact address (a full `\\.\pipe\name` path on Windows, a socket path on Unix), so tests
and tools can pick their own.

```rust,no_run
use beals_ipc::{CONNECT_TIMEOUT, Endpoint, bind, connect};
use std::io::{BufRead, BufReader, Write};

# fn run() -> Result<(), Box<dyn std::error::Error>> {
# #[cfg(unix)]
let address = std::env::temp_dir().join("myapp-demo.sock");
# #[cfg(windows)]
# let address = std::path::PathBuf::from(r"\\.\pipe\myapp-demo");
let endpoint = Endpoint::raw(address)?;

// Without a lock, a socket file already at the address is an error (the owner may be alive).
let listener = bind(&endpoint, None)?;
let server = std::thread::spawn(move || -> std::io::Result<()> {
    let mut stream = BufReader::new(listener.accept()?);
    let mut line = String::new();
    stream.read_line(&mut line)?;
    stream.get_mut().write_all(line.as_bytes())
});

let mut stream = connect(&endpoint, CONNECT_TIMEOUT)?;
stream.write_all(b"hello\n")?;
let mut reply = String::new();
BufReader::new(stream).read_line(&mut reply)?;
server.join().unwrap()?;
# Ok(())
# }
```

## One request, one answer: `ask` and `answer`

For an app that needs no JSON-RPC: the request and the answer are each a `u32` length (little-endian) and that many
bytes. No tokio, and no thread of its own.

```rust,no_run
use beals_ipc::{AskError, ConnectError, Endpoint, answer, ask, bind};
use std::time::Duration;

# fn run(endpoint: Endpoint) -> Result<(), Box<dyn std::error::Error>> {
// The server: a thread per connection, so a client that stops talking holds up nobody else.
let listener = bind(&endpoint, None)?;
std::thread::spawn(move || {
    while let Ok(stream) = listener.accept() {
        std::thread::spawn(move || {
            // Requests up to 4 KiB, and a second each to read one and to send its answer.
            answer(stream, 4 << 10, Duration::from_secs(1), |request| Ok(request))
        });
    }
});

// The client: answers up to 64 MiB, and two seconds for all of it.
match ask(&endpoint, b"ping", 64 << 20, Duration::from_secs(2)) {
    Ok(answer) => println!("{} bytes", answer.len()),
    Err(AskError::Connect(ConnectError::NotRunning)) => println!("not running"),
    Err(e) => return Err(e.into()),
}
# Ok(())
# }
```

- **The limit is for the whole request**: connecting, writing and reading. A server that
  sends one byte at a time gets no more of it.
- **After a timeout the connection is closed**, and nothing is left behind. The server isn't told to stop: its write
  fails, but what the request asked for may still happen. `AskError::Connect` means that it never got the request.
- **A message over the limit is refused by its length**, before any memory is taken for it.
- For a request that brings a window of the server to the front, use `ask_to_front`: on Windows it passes on the
  client's right to take the foreground, or `SetForegroundWindow` would only flash the taskbar.
- `answer` doesn't limit the time its closure takes. If the closure gives an error, the connection is closed and the
  client gets `AskError::Io`. On Windows `answer` returns once the client has read the answer and closed its end.

## One window per instance: `claim_window`

The first process keeps the window; a later one has it brought to the front and exits. It needs a lock and an endpoint of its own
(a role), no tokio and no GPUI.

```rust,no_run
use beals_instance::{App, Home, Instance};
use beals_ipc::{Claim, Endpoint, Show, claim_window};

# fn run_the_gui(_: std::sync::mpsc::Receiver<Show>) {}
# fn run() -> Result<(), Box<dyn std::error::Error>> {
let home = Home::new(App::new("myapp", "myapp", "MYAPP"))?;
let instance = Instance::default_instance();
let endpoint = Endpoint::for_instance(&home, &instance, Some("gui"))?;
// Any channel will do; for GPUI, one whose receiver can be awaited.
let (shows, shown) = std::sync::mpsc::channel();
let on_show = move |show| drop(shows.send(show));
// Before anything of the GUI starts. An error says why the open window didn't come: log it and exit.
let window = match claim_window(&home.paths(&instance)?, "myapp-gui", &endpoint, on_show)? {
    Claim::First(window) => window,
    Claim::Shown => return Ok(()),
};
run_the_gui(shown); // for each `Show`: raise the window, then `show.raised()`
drop(window);
# Ok(())
# }
```

In GPUI, await the receiver in a task of the window: `window.update(cx, |_, window, _| window.activate_window())`, which also
restores a minimized one, and then `show.raised()`. When that `update` fails, the window has closed: drop the `Show`.

- **The later process waits 2 s at most** (`SHOW_TIMEOUT`). A window that doesn't answer by then is hung, or still opening:
  `ClaimError::NoAnswer`, with its process ID. `raised` has to come from the window's thread, or a hang goes unnoticed.
- **If the first process ends meanwhile**, the later one gets the window (`Claim::First`).
- **Windows: the later process passes on its right to the foreground**, or `SetForegroundWindow` would only flash the taskbar.
  It has that right when the user started it; one that a daemon starts in the background has none to pass on.
- **An elevated window counts too:** a normal start brings it to the front. An app that doesn't want that skips the claim
  when it is elevated.
- **Wayland** gives a window the focus only for a token of its compositor, which isn't passed on.

## Tests: `testing`

`unique_endpoint` gives a fresh endpoint (a temporary folder on Unix, a unique pipe name on
Windows), so tests leave nothing in the real data folder. `serve_for_test` binds one and serves a
module on it; `LineClient` sends and reads raw lines.

```rust
use beals_ipc::testing::{LineClient, serve_for_test};
use jsonrpsee::RpcModule;

# #[tokio::main(flavor = "current_thread")]
# async fn main() {
let mut module = RpcModule::new(());
module.register_method("ping", |_, _, _| "pong").unwrap();
let (server, shutdown) = serve_for_test(module);

let mut client = LineClient::connect(&server.endpoint).await;
let reply = client.request(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).await;
assert_eq!(reply["result"], "pong");
shutdown.cancel();
# }
```

## Limits and warnings

- **jsonrpsee logs params at TRACE.** At the TRACE level the client prints each request and
  response (target `jsonrpsee`, from the `rpc_logger` it keeps, cut at 1,024 characters) and each
  line it receives, whole (target `jsonrpsee-client`); the server's module prints requests and
  responses whole (targets `jsonrpsee_core` and `jsonrpsee-server`; the server has no
  `rpc_logger`), secrets included. Tests check all of these. A line `jsonrpsee-client` cannot
  parse is printed at DEBUG already. Never enable TRACE for `jsonrpsee`, `jsonrpsee-client`,
  `jsonrpsee_core` or `jsonrpsee-server` (nor DEBUG for `jsonrpsee-client`) in a build that
  handles tokens or passwords; a filter on the prefix `jsonrpsee` covers all four targets.
  `Hooks` never see params or results.
- **No root daemon acting for a user on Unix, yet.** When `Home::owner()` is `Some` (root acting
  for another user), `bind` and `bind_async` refuse with an error. Run the daemon as the user
  instead (a udev rule with `TAG+="uaccess"` gives the user the device). Connecting is allowed, but
  only safe when the instance folder exists: `Endpoint::for_instance` makes a missing one and gives
  it to the user, which has a
  [known gap](https://github.com/ndbeals/bealslib/blob/main/docs/superpowers/plans/2026-12-15-beals-instance-daemon-followups.md#security-root-acting-for-a-user).
- **The socket lives in the home folder on Unix**, in the instance folder. A long home path can
  push the socket path over the limit the OS puts on socket addresses (104 bytes on macOS, 108 on
  Linux); `Endpoint::for_instance` and `Endpoint::raw` then fail with an error that names the path
  and the limit. A short `XDG_*` base or a shorter instance name fixes it.
- **Windows: anyone may take a free pipe name.** So `connect` and `connect_async` check who made the
  pipe and refuse one that belongs to neither the endpoint's user, SYSTEM nor the Administrators group
  (an elevated daemon's pipe is that group's), with `ConnectError::Io` of kind `PermissionDenied`,
  never `NotRunning`. A squatter can still keep the real daemon from binding.
- **macOS: the socket's mode is set after bind**, so for a short window it is not yet 0600. Another
  user who connects then is still refused: every connection's user id is checked on accept.
- **Unix: the instance folder should not be writable by other users.** A new one is
  `0700`, but one from an older version has the umask of that time: 002 or 000 let a group or
  everyone put a socket of their own in its place. `connect` and `connect_async` now check who serves the
  endpoint and refuse a server that is neither the endpoint's user nor root (`ConnectError::Io`
  with `PermissionDenied`, never `NotRunning`, so nothing starts a second daemon). Others who can
  write there can still delete the socket or the lock file.
- **Unix: root that is not acting for a user is refused by a user's own daemon.** For example
  `sudo` with `HOME` kept: the endpoint's user is then root's, and the daemon is not. Such an
  app needs `ActFor::Invoker`, with the gap above in mind. On Linux a client that cannot see the
  server's process (in another container, say) gets no user id, and that connection is refused too,
  with another `Io` error.
- A socket file left by a crashed daemon is removed only when you pass the instance lock to
  `bind`; a file that is not a socket is never touched.
