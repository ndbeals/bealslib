# beals-ipc follow-ups

Found while building `crates/beals-ipc` (plan: `2026-12-15-beals-ipc.md`). Check this file before changing the crate. The final review's findings are fixed (commit "fix(beals-ipc): final review findings"): `Hooks::finished` now gets the span and members, the `rpc` feature owns the tokio features, and the docs and tests it named are corrected.

## Not done (out of scope per the spec)

- **A root daemon acting for a user (Unix).** Binding is refused while `Home::owner()` is `Some`; connecting works. To allow it:
  - Linux: open the user's instance folder as a handle (no symlinks followed), then bind through `/proc/self/fd/<n>/<name>`, so root never follows a path the user can swap.
  - macOS: there is no bind relative to a folder handle, so it needs another way, or stays refused.
- **An error-code table macro** (tavo keeps its table by hand; a code left out of its list would be missing from the OpenRPC document unnoticed; waits for the owner's answer). Each app lists its JSON-RPC error codes by hand and again as `schema::ErrorDoc`. A macro could declare each code once and emit the constants, the `ErrorDoc` list and the `ErrorObject` builders.
- **The apps' schema freshness test**, once candidate #2 (`docs/candidates.md`) exists: each app compares `Api::openrpc_document()` and `json_schema_bundle()` with its checked-in files, with `beals-golden` doing the compare and the rewrite.
- **Switching the apps to the crate.** tavo uses it (tag `v0.1.9`); each other switch is a separate request:
  - PCPanel-rs: `pcpanel-ipc`'s transport (listener, client, server, framing), its schema generator and its test helpers.
  - lghub-rs: `lghub-ipc`'s transport, including the `-gui` role endpoint, and its `Peer`.
  - alt-tab: the endpoint layer alone (`Endpoint::raw`, sync `bind`, and `ask` and `answer` past v0.2.0).
- **`ask` and `answer` (2026-12-22):**
  - `platform/timed_windows.rs` was only type-checked, on Linux. Run `cargo nextest run -p beals-ipc --features tokio message`
    on Windows; the feature adds the test with a pipe from tokio.
  - Two fixes after an unsafe review, type-checked only as well. `answer` on a copy of a tokio pipe's handle sent its
    results to tokio's completion port too, where mio takes them for its own and calls a bad pointer: the low bit of the
    event handle now keeps them away. And a time limit over 49.7 days (one wait's most) ended early with OS error 995:
    it now waits again until the deadline. Without the first fix the new test should crash; nobody has seen it do so.
  - While tokio has a pipe open it reads ahead, so `answer` on a copy of that handle may never get the request. Close
    tokio's stream first, as the test does.
  - It declares five kernel32 functions by hand, because the job allowed no new dependencies. The `windows` crate is in
    this crate's tree already (through beals-platform): using it directly would drop the declarations.
  - Linux: while the listener's queue is full, `connect`, `connect_async` and `ask` try again every 5 ms, until their timeout.

## Found while building it (2026-12-16)

- `bind.rs`: on macOS/BSD the `chmod` after bind follows symlinks. Low risk: someone must be able to write to the instance folder, and the mode of one of the user's files becomes 0600. `fchmod` on the listener's descriptor is no fix: on macOS it does not change a socket file's mode (interprocess refuses it for that reason). Kept as it is: rustix refuses `AT_SYMLINK_NOFOLLOW` on Android, and whether macOS takes it for a socket file could not be checked.
- macOS sets the socket's mode after the bind, so there is a short window before it is 0600. Until then the uid check on accept keeps other users out (documented in the README). Untested outside CI.
- The instance folder is created with the umask, so with 002 or 000 others can write to it and put a socket of their own at the address. Done (`95921f3`; Unix only, never ran outside CI): `connect` refuses a server that is neither the endpoint's user nor root. Others can still delete files there. Since 2026-12-22 a new instance folder is `0700`; one from before keeps its mode.
- The refused-peer branch of `accept` has no test (it needs a second user). The rule it asks, `peer_allowed(uid, user)`, is factored out and tested.
- Done (`6d3feeb`): client members are added to notifications and jsonrpsee's own unsubscribe lines too. For those the app's closure runs on jsonrpsee's task, where the caller's span and task-locals are not set. `client_over` ignores members, as PCPanel-rs does.
- On Windows, `Listener::accept` returns a `local_socket::Stream` but `connect` returns a `DuplexPipeStream<Bytes>`: two types for the two ends.
- The Unix-only tests of tasks 1 to 7 ran only in WSL (Linux). macOS runs only in CI.

## One window, events and the link (2026-12-24)

Design of the link: [2026-12-24-beals-ipc-link-design.md](../specs/2026-12-24-beals-ipc-link-design.md). No app uses any of it yet.

- `claim_window`: that the foreground is passed on was checked by hand in the Windows VM, once with a normal first process and once with an
  elevated one, with a small program that isn't in the repo. Without `AllowSetForegroundWindow` the window stayed behind. No test repeats this.
- A window's later start speaks `ask`'s framing, tavo's own wrote bare bytes. A new `tavo-gui` beside an open old one gives up after 2 s.
- Wayland: the token that lets a window take the focus isn't passed on.
- `link`: the loop polls events before answers (`biased` in `drive.rs`), so what the daemon wrote first is told first. No test fails without it,
  because the daemon may write an event and an answer in either order.
- An event that can't be read is left out with a warning. For an app with revisions, an answer that waits for that very event comes with the next one.

## The end of a connection and hung daemons (past v0.4.2)

From the [second architecture review](2026-12-24-architecture-review-2.md).

- A subscription that panics or returns before `accept` or `reject` answers nothing and keeps its call slot until the connection ends
  (jsonrpsee-core 0.26.2, `inner_call`). Look again at the next jsonrpsee version.
- A client that leaves is noticed at once, except when over 1 MiB of its lines wait and every slot is taken: then when a call ends or an answer
  can't be written, and on Windows only when a call ends (seen in the VM: a write that waits doesn't fail there).
- A notification near 1 MiB with members over 4 KiB still costs the connection: the server refuses it with a null id, and our client
  ends the connection at such an answer (read in jsonrpsee-core 0.26.2, not tried). No app sends any.
- After a change was given up, a link takes a missing pong for `Lost`, also when that change has ended since. The attempt that follows sets it right.
- When changes that were given up fill every slot, later ones fail until the link has connected again, about 11 s after the last answer.
