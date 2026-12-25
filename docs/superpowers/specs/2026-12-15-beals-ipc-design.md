# beals-ipc: design

2026-12-15. Status: approved 2026-12-15. Candidate #6 in [candidates.md](../../candidates.md).

## Intent

PCPanel-rs and lghub-rs each talk to their daemon over JSON-RPC on a per-user named pipe, using the same ~750 lines of transport code: binding the pipe so only this user can reach it, a jsonrpsee server loop, a client, and line framing. alt-tab has its own ~220 lines: a secured pipe with rkyv messages and no tokio.

The copies drift: lghub-rs copied PCPanel-rs on 2026-12-03 (`34cc962`) and has not changed it since; PCPanel-rs has fixed two bugs since then. None of the three works on Linux or macOS.

`beals-ipc` is one crate in bealslib that holds one copy, in two layers: a small **endpoint layer** (name, bind so only this user gets in, connect with a timeout; no tokio, no message format), and a **JSON-RPC layer** on top (jsonrpsee and tokio, behind a feature). It plugs into beals-daemon's `Daemon` trait, which reaches IPC only through an interface the app implements. The apps switch to it later, as a separate request.

## Goals

- One crate, `crates/beals-ipc`, depending on `beals-instance` (for endpoint names, folders, the user's SID and the acting user), and with `rpc` on `beals-daemon` (for the ready `Daemon` impl).
- **Always on:** the endpoint layer, blocking.
- **Features** (none on by default):
  - `tokio`: the endpoint layer, async.
  - `rpc` (turns on `tokio`): the JSON-RPC server and client, and a ready `beals_daemon::Daemon` impl.
  - `schema`: the OpenRPC and JSON Schema generator, fed by the app's method table.
  - `testing`: helpers for the apps' tests (see Testing).
- Builds and passes its tests on Windows, Linux and macOS.
- Secure on every OS: only the endpoint's user (and SYSTEM or root) can connect, and no other user can take the name first.
- The crate holds no app names. Each app passes in its own (see Parameters).
- MIT, used through a git tag, not published to crates.io (as for beals-files).

## Non-goals

- The apps' method tables and error-code tables (PCPanel-rs `schema.rs` `methods()`, `types.rs` `ErrorCode`), their schema files, and the README check that lists every error code. They are app data. A macro that builds an error-code table is a follow-up.
- The protocol version check: `ensure_compatible` and `protocol_compatible` are already in beals-daemon.
- alt-tab's message format (16-byte header, rkyv) and its length-prefixed framing: they stay in alt-tab, which can use the endpoint layer alone.
- State sync (snapshots, revisions, reply ordering; research P14), the helper-process stdio protocol (P17).
- Remote clients, authentication beyond the OS user, encryption.
- Changing PCPanel-rs, lghub-rs or alt-tab, and anything of candidate #8.

## Anti-goals

- **A switch-over that breaks talking.** On Windows, given the same app parameters, the crate must use exactly today's pipe name (`\\.\pipe\<prefix>-<SID>-<instance>`, lghub-rs's window pipe with `-gui` added), the same access rule, the same framing and the same line limits. A new client must reach a daemon an old build started, and the reverse.
- **An endpoint another user can reach or squat.** Copying today's code to Unix would do both: interprocess's `GenericNamespaced` is an abstract socket on Linux (no permission check at all) and a `/tmp` path on macOS (anyone can take the name first).

## Approaches

### Message format

| | Shape | Why / why not |
|---|---|---|
| **A (chosen by the user)** | Endpoint layer with no format and no tokio; jsonrpsee + tokio on top behind a feature | The secured endpoint is the part worth getting right once, and alt-tab can use it without tokio. About half a day more than B. |
| B | jsonrpsee + tokio only | Smallest; alt-tab keeps all of its own code. |
| C | alt-tab's rkyv, no tokio, for everyone | Rejected: both bigger apps rely on JSON-RPC subscriptions, batches and a schema, and already run tokio. |

### Where the socket lives on Unix

| | Shape | Why / why not |
|---|---|---|
| **A (chosen by the user)** | A socket file in a folder only the user can open; the daemon also checks each caller's uid | One mechanism on Linux and macOS, with room for a root daemon acting for a user later (refused in this build, below). A file left by a crash needs removing (below). |
| B | Linux abstract socket plus the uid check; a file on macOS | No leftover files on Linux, but anyone can connect (the uid check is the only guard) or take the name first, and macOS still needs A. |

**Within A (chosen by the user, after weighing `$XDG_RUNTIME_DIR`):** the folder is always the instance's data folder (`Paths::instance_dir`), not `$XDG_RUNTIME_DIR` on Linux. The client and the daemon must compute the same path, and a process run through `sudo` or systemd sees a different environment from the user's own (often no `XDG_RUNTIME_DIR`, or root's). beals-instance already makes the instance folder the same for both. Cost: the socket sits in the home folder rather than on tmpfs, so a crash leaves a file behind (handled by the lock, below), and paths are longer.

### Packaging

| | Shape | Why / why not |
|---|---|---|
| **1 (my call)** | One crate with features, as beals-files | One dependency; alt-tab builds only the endpoint layer. |
| 2 | Two crates (`beals-endpoint`, `beals-rpc`) | The split #4 made was for tray/GUI without tokio; a feature gives the same here. |

## Where the code comes from

Read-only sources: `<app>-ipc/src/transport/{server,client,framing,listener,mod}.rs` and `test_util.rs` in PCPanel-rs and lghub-rs; `alt-tab-windows/src/rpc.rs`.

| File | Lines only in PCPanel-rs / lghub-rs (names normalised) | Difference | Resolution |
|---|---|---|---|
| `server.rs` | most of 362 / 45 | PCPanel-rs: up to 16 calls per connection run at once (`7aac7e5`); `ipc.request` spans with `traceparent` and client kind; connection gauge and request metrics through `pcpanel_telemetry`. lghub-rs: `Peer` (connection id and a "closed" token) in each call's extensions; answers lines one at a time | PCPanel-rs's loop, plus `Peer`. Telemetry becomes hooks (below) |
| `client.rs` | 255 / 20 | PCPanel-rs: `Traced` middleware adds `traceparent` and `client` members; `client_over` for test transports; connect errors `NotRunning` / `AccessDenied` / `Busy` | PCPanel-rs's, with the members coming from a hook |
| `framing.rs` | 17 / 2 | PCPanel-rs: the client reads lines of any length (`771835d`: a large snapshot dropped the client) | PCPanel-rs's |
| `listener.rs` | 0 / 45 | lghub-rs: `bind_gui` / `connect_gui`, a blocking second pipe with `-gui` added, used to raise the open window | Becomes the endpoint layer with a role (below) |
| `schema.rs` | 365 lines in all | The generic part is identical apart from the document title; the method tables differ | Generic part here, tables stay in the apps |
| `api.rs`, `types.rs` | — | Both have `daemon.info` and `daemon.shutdown`; both `DaemonInfo` have `protocol_version` | The ready `Daemon` impl |
| alt-tab `rpc.rs` | — | Same access rule, its own SID lookup, a pipe per Windows session, a thread per client, a helper thread for the client timeout | Not ported; alt-tab can later use the endpoint layer |

Both apps are on jsonrpsee 0.26.2 and interprocess 2.4.9 / 2.4.11; those are the latest releases (checked 2026-12-15).

## Parameters the app supplies

- The beals-instance `Home` and `Instance` (endpoint prefix, user, folders, acting user all come from there).
- A role for a second endpoint of the same instance (lghub-rs: `gui`), or none.
- Server: the `RpcModule`, a cancellation token, and optionally the hooks.
- Client: the connect timeout (default 3 s), and optionally the members hook.

Exact types are the builder's to design.

## Endpoint layer (always on)

- **Address of an endpoint**, from `Home`, `Instance` and an optional role:
  - **Windows:** `\\.\pipe\<endpoint_name>`, or `\\.\pipe\<endpoint_name>-<role>`. Exactly today's names.
  - **Unix:** `<instance_dir>/ipc.sock`, or `<instance_dir>/<role>.sock`. A short fixed file name, because the folder already belongs to one user and one instance, and a name built from `endpoint_name` would pass the limit for long instance names.
  - A raw form takes a pipe name (Windows) or a socket path (Unix) for apps outside the instance model, such as alt-tab's per-session pipe.
  - On Unix a path longer than the OS limit (104 bytes on macOS, 108 on Linux) is an error that names the path and the limit, never a truncated name.
- **Bind** (blocking; async with `tokio`):
  - **Windows:** as today. DACL `D:P(A;;GA;;;<user SID>)(A;;GA;;;SY)` with the SID from `beals_instance::user_sid` (not `OW`: an elevated owner is Administrators). The first pipe instance is created exclusively, so a second daemon or a squatter fails to bind. Remote clients are rejected.
  - **Unix:**
    - The socket file gets mode 0600, set before `bind`/`listen` where the OS allows (interprocess's `mode` works on Linux, not macOS; on macOS it is set right after bind, and until then the uid check on accept keeps other users out).
    - **A root daemon acting for a user is refused** (chosen by the user): binding fails with an error saying that IPC does not support acting for a user yet. Root would be working on paths inside a folder the user controls, and beals-instance's rule is that root never follows a symlink the user could plant there. On Linux that can be met by working relative to the open folder and binding through `/proc/self/fd/<fd>/`; macOS has no way to bind relative to an open folder. No app runs on Linux or macOS today, so nothing loses a feature. Recorded as a follow-up. Clients acting for a user (`sudo app status`) are not affected: they only connect.
    - Every accepted connection's peer uid is checked: the endpoint's user (`Home`'s acting user, else the effective uid) and root are let in; anyone else is closed at once and logged at debug level without the uid.
    - **Leftover file:** binding takes proof that the caller holds the instance's lock (`&InstanceLock`). With it, an existing socket file is removed before binding, since no live daemon can own it. Without it (the raw form), an existing file is an error, never removed.
    - The file is removed when the listener is dropped.
- **Connect** (blocking; async with `tokio`), with a timeout:
  - Unix: after the connect, before anything is sent, the peer uid of the connection is read and checked as `accept` does (the endpoint's user, or root). Another user's server gives `Io` with `PermissionDenied`, an unreadable uid gives that error; never `NotRunning` (it would start a second daemon) or `AccessDenied` (that is about us).
  - Errors: `NotRunning` (Windows: no pipe; Unix: no file, or connection refused, which is a leftover file), `AccessDenied`, `Busy` (the pipe exists but no instance came free within the timeout), and other I/O errors.
  - **Windows:** the named-pipe type directly, because interprocess's local-socket connect ignores the wait mode on Windows and can wait forever. The builder checks whether 2.4.11 fixed this.
  - Error texts are generic ("no daemon is running for this instance"). App hints such as "`pcpanel daemon stop --force` ends it" are the app's.

## JSON-RPC layer (feature `rpc`)

Wire format unchanged: one compact JSON-RPC 2.0 message per `\n`-terminated line; the server accepts lines up to 1 MiB and answers a longer one with error -32007 and a null id; the client reads any length.

- **Server, `serve(listener, module, shutdown)`**, ported from PCPanel-rs:
  - Takes an `RpcModule<()>` (callers merge their `into_rpc()` into one).
  - Per connection: up to 16 calls answered at once; responses carry their ids; each call's subscription notifications are forwarded to the same writer (256 queued per connection and per subscription).
  - Batches; notifications from clients are ignored; a malformed message gets the error jsonrpsee's own server would send (parse error, or invalid request keeping the id).
  - Each call's extensions carry a `Peer` (from lghub-rs): a connection id unique within the server, and a token cancelled when the connection closes.
  - Shutdown: stop accepting, give running calls and subscriptions' final notifications 250 ms, then the writer another 250 ms, then return once every connection task has ended. Callers still bound the wait.
  - A failed accept is retried after 100 ms.
- **Server hooks** (optional), so PCPanel-rs keeps its spans and metrics without the crate depending on its telemetry:
  - per call, before: the method name (from the module's own list, else `unknown`) and the string members the app named (PCPanel-rs: `traceparent`, `client`); returns the `tracing::Span` the call runs in. Default: an `ipc.request` span with the method name.
  - per call, after: the outcome (`ok`, the error code, or `none` for a message owed no response) and the duration.
  - per connection: opened and closed (for a connection gauge).
  - Nothing from params or results is passed to hooks.
- **Client, `connect(endpoint, timeout)`**, ported from PCPanel-rs:
  - A jsonrpsee `Client` over the line transport, built with tokio; typed calls come from the app's `#[rpc]` trait.
  - Optional members hook: called in the caller's context for each request (so the caller's span is current), returning members to add to that request's line. PCPanel-rs uses it for `traceparent` and `client`. This is PCPanel-rs's `Traced` middleware, made generic.
  - `client_over(sender, receiver)` builds a client over another transport (tests, stand-in daemons).
  - jsonrpsee's request logger stays, truncated at 1024 bytes. The README warns that jsonrpsee's TRACE level prints params, secrets included.

## Ready `Daemon` impl (feature `rpc`)

Both apps name their methods `daemon.info` and `daemon.shutdown`, and both `DaemonInfo` structs carry `protocol_version` (lghub-rs adds `elevated`). So the glue each app would write for beals-daemon is the same, and lives here (chosen by the user).

- Built from the `Home`, the connect timeout and, optionally, the members hook.
- `connect`: this crate's `connect`; `NotRunning` maps to `beals_daemon::Connect::NotRunning`, every other error to `Failed`.
- `protocol`: calls `daemon.info` with no params and reads only `protocol_version` from the result (other members are ignored, so both apps' structs work).
- `shutdown`: calls `daemon.shutdown` with no params.
- The two method names are public constants. An app with other names writes its own impl.

## Schema generator (feature `schema`)

Ported from PCPanel-rs `schema.rs`. The generic part is identical in both apps apart from the document title (checked with app names normalised); only the method tables differ (chosen by the user).

- **In the crate:** the table types (`MethodDoc`, `ParamDoc`, `NotificationDoc`, with `param` and `edit_method`-style helpers), `method_names`, `openrpc_document` (OpenRPC 1.4.1, schemas under `/components/schemas`, errors under `/components/errors`), `json_schema_bundle` (draft-07), and the error references.
- **The app passes:** its method table, the document title (`PCPanel daemon`, `G HUB replacement daemon`), the bundle title, `PROTOCOL_VERSION`, its error codes as (name, code, description) entries, and the notification extension key (`x-pcpanel-notification`, `x-lghub-notification`).
- Given the same table, the output is byte-identical to the app's today, so an app's committed schema files do not change when it switches.
- **Stays in the app:** the table itself, the freshness test that compares or rewrites the committed files (`<PREFIX>_UPDATE_SCHEMA`; candidate #2 is the shared golden-file helper), the check that the table matches the served methods (a one-line comparison against `RpcModule::method_names`), and the README error-code check.
- Dependencies: schemars 1 and serde_json with `preserve_order`, which the apps pin so the output is the same under `-p` and workspace builds.

## What belongs here and what belongs to #8

- **Here:** everything an endpoint needs: the pipe's access rule, the Unix socket mode and owner, the peer uid check.
- **Already in beals-instance (from #4):** `user_sid` and `is_elevated`. This crate uses them; #8 does not move them.
- **#8:** process and window listing, the foreground hook, priority and MMCSS, session events, console attach. `run_elevated` is #10.
- beals-files' own SID copy is a #4 follow-up, unchanged here.

## Testing

- Port the transport tests of both apps (PCPanel-rs 30, lghub-rs's `Peer` and window-pipe tests), against a small stub module instead of the apps' APIs. They run on all three OSes.
- **Golden:** with PCPanel-rs's and lghub-rs's parameters on Windows, the pipe paths and the DACL string equal what the apps produce today.
- **Unix:**
  - the socket file's mode
  - binding while acting for a user is refused (through the same test hook beals-instance's tests use, without real root)
  - the peer check, through a function that takes the peer uid, so the refusal is tested without a second user
  - a leftover file: removed with the lock, an error without it; connecting to it gives `NotRunning`
  - a path over the limit is an error naming it
- **Feature `testing`** (exported, as beals-files' `testing`): a unique test instance, `serve_for_test(module)`, and the raw line client (`send`, `send_partial`, `recv_line`, `recv_json`, `request`, `recv_eof`). The apps' own `StubServer`s stay in the apps.
- **Daemon impl:** against a stub module serving `daemon.info` and `daemon.shutdown`: `protocol` returns the version from a result with extra members; `shutdown` calls the method; no daemon gives `Connect::NotRunning`. One test drives `beals_daemon::stop_daemon` through it.
- **Schema:** PCPanel-rs's generic tests on a small test table: the document shape, no `#/definitions/` left, notification extension and error references, error entries, the subscription id documented as a JS-safe integer. A golden test pins one generated document, so a change in output shows up here before it reaches an app.
- The feature check (`mise run features`) gains `beals-ipc`'s features, each building alone.
- CI: the same workflow as beals-files and beals-instance.

## Done when

- The crate builds, and its tests pass on Windows, Linux and macOS in CI.
- With each app's parameters, the Windows pipe names and DACL match the apps' (golden test).
- PCPanel-rs's raw-line transport tests pass unchanged in meaning against the ported server.
- A README shows: a daemon binding and serving, a client connecting, the ready `Daemon` impl with beals-daemon, generating the schema from a table, and the endpoint layer alone (as alt-tab would use it).

## Known limits

- On Unix the socket is in the home folder. A home folder on NFS or similar may not support sockets.
- On macOS the socket mode cannot be set before bind. Until it is set, the uid check on accept keeps other users out.
- On Windows a client checks who owns the pipe (since v0.4.1): the endpoint's user, SYSTEM or the Administrators group. On Unix it checks the server's user (above), so a socket put in a folder that others can write to (umask 002 or 000) is refused; they can still delete the files there. Root or SYSTEM can always impersonate.
- The connect timeout is only a "busy" timeout on Windows. A Unix connect to a live socket does not wait.
- The hooks see member strings the client sent; the app must treat them as untrusted (PCPanel-rs keeps only known client kinds).
- A root daemon acting for a user cannot bind on Unix (above).
- A long instance name can still pass the macOS 104-byte limit with a deep home folder; binding then fails with the path and the limit.

## Calls made after the review

- **A client may create the instance folder** while working out the socket path (`Home::paths` creates it), as the lock probe already does.
- **The lock proof is a guard against mistakes, not a check.** `InstanceLock` does not say which instance or role it belongs to, so binding cannot verify it matches the endpoint. Documented on the bind function.
- **lghub-rs moves from one call at a time to 16 at once** per connection. Its GUI waits for each call and `Peer` holds no per-connection order, so this is safe. The 16 stays a constant, not a parameter.

## Left to the builder

- module layout, types and names, error types
- how the lock proof is passed, and the raw form's shape
- the hooks' exact shape
- whether interprocess 2.4.11's `peer_creds` serves the uid check, or `rustix`/`libc` do
- the macOS socket mode (folder mode or chmod after bind)
- the stub module for tests
- the README text
