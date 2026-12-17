# beals-ipc follow-ups

Found while building `crates/beals-ipc` (plan: `2026-12-15-beals-ipc.md`). Check this file before changing the crate. The final review's findings are fixed (commit "fix(beals-ipc): final review findings"): `Hooks::finished` now gets the span and members, the `rpc` feature owns the tokio features, and the docs and tests it named are corrected.

## Not done (out of scope per the spec)

- **A root daemon acting for a user (Unix).** Binding is refused while `Home::owner()` is `Some`; connecting works. To allow it:
  - Linux: open the user's instance folder as a handle (no symlinks followed), then bind through `/proc/self/fd/<n>/<name>`, so root never follows a path the user can swap.
  - macOS: there is no bind relative to a folder handle, so it needs another way, or stays refused.
- **An error-code table macro.** Each app lists its JSON-RPC error codes by hand and again as `schema::ErrorDoc`. A macro could declare each code once and emit the constants, the `ErrorDoc` list and the `ErrorObject` builders.
- **The apps' schema freshness test**, once candidate #2 (`docs/candidates.md`) exists: each app compares `Api::openrpc_document()` and `json_schema_bundle()` with its checked-in files, with `beals-golden` doing the compare and the rewrite. `json_schema_bundle` has no golden test of its own here (PCPanel-rs checks both of its schema files).
- **Switching the apps to the crate.** None uses it yet; each switch is a separate request:
  - PCPanel-rs: `pcpanel-ipc`'s transport (listener, client, server, framing), its schema generator and its test helpers.
  - lghub-rs: `lghub-ipc`'s transport, including the `-gui` role endpoint, and its `Peer`.
  - alt-tab: the endpoint layer alone (`Endpoint::raw`, sync `bind` and `connect`).

## Found while building it (2026-12-16)

- `bind.rs`: on macOS/BSD the `chmod` after bind follows symlinks. Low risk: someone must be able to write to the instance folder, and the mode of one of the user's files becomes 0600. `fchmod` on the listener's descriptor is no fix: on macOS it does not change a socket file's mode (interprocess refuses it for that reason). Use `lchmod`/`fchmodat` with `AT_SYMLINK_NOFOLLOW`, or leave it to the instance folder.
- macOS sets the socket's mode after the bind, so there is a short window before it is 0600. Until then the uid check on accept keeps other users out (documented in the README). Untested outside CI.
- The instance folder is created with the umask, so with 002 or 000 others can write to it and put a socket of their own at the address; `connect` does not check who serves it. Found by reading, not tried.
- The refused-peer branch of `accept` has no test (it needs a second user). The rule it asks, `peer_allowed(uid, user)`, is factored out and tested.
- Client members are added to requests and batches only, not to notifications or jsonrpsee's own unsubscribe lines (PCPanel-rs's global `CLIENT_KIND` reached every line). `client_over` ignores members, as PCPanel-rs does. Members are added to requests and batches only, so a switch of PCPanel-rs must note that the client member is missing on jsonrpsee's unsubscribe lines.
- On Windows, `Listener::accept` returns a `local_socket::Stream` but `connect` returns a `DuplexPipeStream<Bytes>`: two types for the two ends.
- `json_schema_bundle` has no golden test of its own.
- The Unix-only tests of tasks 1 to 7 ran only in WSL (Linux). macOS runs only in CI.
