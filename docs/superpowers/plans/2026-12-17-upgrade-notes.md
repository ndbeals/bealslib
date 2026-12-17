# Moving an app to these crates, or past v0.1.9

What an app notices, collected at the end of the debt cleanup of 2026-12-17. The API breaks, so the next
release is 0.2.0. Most of this comes from reading the code; no app was built against it.

## Every app

Windows and sessions (`beals-platform`):

- **Each thread needs COM of its own** for app ids and desktops in `app_windows` and `facts`. Borrowing
  another thread's multithreaded apartment no longer works.
- **A focus callback can't start single-threaded COM** on its thread.
- **`Woke` comes once per wake.** Look for code that counted on the repeats.
- **A watch ends when its callback panics**, and only `Watch::is_running()` tells.
- **Dropping a watch waits for its callback**, so the callback must return.

Daemon and IPC:

- `StartOptions::new` takes only the `ExeSpec`.
- `Daemon` has `type Info`, `info` and `protocol_of` instead of `protocol`, and `ensure_compatible` gives
  back the daemon's whole info.
- `RpcDaemon::shutdown` succeeds when the daemon hangs up before it answers.
- `Hooks::connections` runs under a lock: it must not block or panic.
- The members closure of a client also runs for notifications and unsubscribe lines, on jsonrpsee's task.
- Unix: `connect` refuses a server that is neither the endpoint's user nor root.
- `force_stop` refuses when the program's path changed between the check and the kill. On macOS it
  refuses a daemon that runs as root.

Files and settings:

- A missing final newline in a TOML file stays missing.
- Root acting for a user refuses a lock file that isn't theirs, and a config file that isn't theirs
  unless everybody may read it. Before an app uses `ActFor::Invoker`, fix the two open limits in
  [the instance and daemon follow-ups](2026-12-15-beals-instance-daemon-followups.md).
- The `FileType` derive refuses attributes that had no effect or only failed at run time: `rename_all`
  on a newtype, `default` on a struct's `flatten` field, and list, map or choice options on a field
  that is none of these.
- A committed JSON Schema can change: a map with `exactly_one` has `minProperties` and `maxProperties`,
  and a second type of the same name is `Name_2`.

Telemetry: process gauges have gaps instead of zeros when a read fails. Look at dashboards and alerts.

The `rust` template denies undocumented `unsafe` blocks and more than one operation per block. alt-tab,
PCPanel-rs and lghub-rs have about 460 `unsafe` blocks, and nobody counted how many break that. Plan it
with the move, or start with the lints at `warn`.

## alt-tab

Its folders (`%APPDATA%\alt-tab`, `%LOCALAPPDATA%\alt-tab`) are not laid out as `beals-instance` does it
(`...\alt-tab\config`, `...\data`). The owner's choice: alt-tab moves its files once when it switches; the
crate gets no folder override.

## tavo

Read against its `main` at `713ebaf`. Telemetry, the CLI, Unix-only code and `Cargo.lock` were not looked
at.

Stops compiling, both in `crates/tavo-ipc/src/lifecycle.rs`:

1. `impl Daemon for Tavod` (about line 75): replace `async fn protocol` with

   ```rust,ignore
   type Info = DaemonInfo;
   async fn info(&self, client: &Client) -> Result<DaemonInfo, LinkError> {
       Ok(client.daemon_info().await?)
   }
   fn protocol_of(info: &DaemonInfo) -> &str {
       &info.protocol_version
   }
   ```

2. `StartOptions::new` (line 109): drop `, lock::DAEMON`.

One test fails: `crates/tavo-config/tests/patching.rs:251-255` expects a final newline to be added. Delete
the `if !expected.ends_with('\n')` block and its comment. The daemon's own saves still add one.

Can go or be used afterwards:

- its own `ensure_compatible` (line 122 of `lifecycle.rs`): `beals_daemon::ensure_compatible` does the same
- `name_the_product` (`files/mod.rs:19-28`): `const PROGRAM` on both files
- the fixed 2.5 s of the `rest` stage (`tavo-daemon/src/main.rs:332`): `rest_of_limit`
- its own `stopped` token: `request_holding` and `finished`
- the four hand-kept lists of `ErrorCode` (`tavo-ipc/src/types.rs`): `beals_ipc::error_codes!` makes the enum,
  `ALL`, `code`, `name` and `description` from one line per code, and `DOCS` for the OpenRPC document. Needs the
  tag that has the macro. Move `ErrorCode` into the macro and drop its own `#[derive(...)]` line (the macro derives
  `Debug, Clone, Copy, PartialEq, Eq, Hash`); keep `error(message)` in an `impl` of its own. In `schema.rs`,
  `with_api` passes `errors: ErrorCode::DOCS` instead of building a `Vec<ErrorDoc>`. `ALL` is a slice now, not
  `[ErrorCode; 9]`; every use iterates, so none changes.
- `State::load` and `save` (`tavo-daemon/src/state.rs`, about 40 lines): `beals_files::serde_file::load` and
  `save` do the same. Add the `serde-file` feature to its `beals-files` line (`tavo-daemon/Cargo.toml:25`) and drop
  its own `toml_edit` with the `serde` feature (line 33; `state.rs` is its only user there). `load::<Data>(&fs, &path)`
  returns the value and a `problem` to log (`%problem`); `save(&fs, path, data, HEADER)` keeps tavo's header. The
  five tests of `state.rs` should pass as they are. One change in behaviour: a `state.toml` that isn't UTF-8 is now
  moved to `state.toml.bad` as invalid; today it is logged as unreadable and left in place. Needs the tag that has
  `serde_file`.
- `string_type!` for `ProfileId`, and `Watch::is_running`

Seen in tavo on the way, the same with v0.1.9:

- A save by the daemon turns a config file with CRLF into LF, because it patches the normalised text
  (`config/transaction.rs:179`).
- The list of running apps leaves out windows on another virtual desktop: `rpc.rs:356` calls
  `app_windows` on a thread without COM.
