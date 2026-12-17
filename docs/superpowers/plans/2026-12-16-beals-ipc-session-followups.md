# beals-ipc: session follow-ups

What the session that built `crates/beals-ipc` (plan `2026-12-15-beals-ipc.md`) left open, skipped or could not check. The crate's own list is [2026-12-15-beals-ipc-followups.md](2026-12-15-beals-ipc-followups.md) (design gaps, macOS chmod, schema bundle golden, switching the apps); this file does not repeat it. Written 2026-12-16, after the merge into `main`.

## Not verified

- [ ] **Nothing was re-run after the rebase onto the newer `main`** except `cargo check --workspace --all-targets --all-features` (passes, also on today's `main`). The last `mise run lint`, `mise run test` (204 tests) and WSL run (58 unit and 6 doc tests) were on the branch before the rebase. Run `mise run lint` and `mise run test` once on `main`.
- [ ] **macOS has never run.** CI is the only check: the 0600 chmod after bind, the 104-byte path limit and the peer uid through interprocess. Don't tag until that CI job passes.
- [ ] **No old-build interop test.** Windows wire compatibility rests on the port, the golden pipe-name and DACL-string tests, and reviewers reading the code. No old PCPanel-rs or lghub-rs daemon or client was run against the new crate (or the reverse). Do this when the first app switches.
- [ ] **`stop_daemon` is driven only through its not-running path**, and `connect_or_start` is never driven through `RpcDaemon`. The full stop path would create a real data folder; `beals-daemon`'s own lifecycle test covers the lock release.
- [ ] **Unix code of Tasks 4 to 7 first ran at the Task 8 WSL run.** It passed, so nothing was reworked.
- [ ] **WSL runs used `cargo test`, not nextest** (nextest is not installed there), so the `live_*` test group in `.config/nextest.toml` was not exercised on Linux.

## Process shortcuts

- **TDD:** Tasks 1, 3, 6 and 7 wrote tests and code together, so there is no behavioural red run for them (Task 6 used a mutation as a stand-in; Task 7's golden test failed first because the file did not exist).
- **Reviews were light by request:** each task got one pass on "interfaces match" and the named risk points, no style review. Style and structure were reviewed once, by the final whole-branch review (opus). Task reviews 1, 3, 5, 6 and 8 used sonnet; 2, 4, 7 and the final review used opus. No reviewer re-ran the tests.
- **One commit was never reviewed by a subagent:** "chore(beals-ipc): name the span log state type for clippy" (a type alias in test code, made by the controller after the fix wave's re-review).
- **The fix wave also took four cheap deferred items** (the `Peer.closed` doc, the tokio features moved into `rpc`, the async `NotRunning` test un-gated, the `CONNECT_TIMEOUT` wording).
- **The SDD workspace was deleted** (ledger, task reports, WSL helper script), as the skill says. The rulings are below; the rest is in git history.

## Docs and tooling to update

- [x] (`2dc1bd5`) **`CLAUDE.md` does not mention `beals-ipc`.** Add it to "What this is" and add the crate's feature checks to the `features` row of the Tasks table. Left alone because it is the shared source of truth.
- [ ] **The plan's Interfaces blocks are stale** (`2026-12-15-beals-ipc.md`): `Hooks::finished` now takes `(span, method, members, outcome, took)`; `Endpoint`'s fields are `pub(crate)`; `RpcDaemon` has a private `fixed` field and a test-only `at(home, endpoint)`. Plan history, so left as written.
- [ ] **The plan's WSL command does not work.** It runs `cargo nextest`, which WSL lacks; mise's `cargo` shim re-injects `RUSTC_WRAPPER=sccache`, which fails there with "Exec format error"; and from Git Bash the drive-mount path is mangled unless `MSYS_NO_PATHCONV=1` is set. The recipe that worked, from the repo root inside WSL:
  - `export CARGO_TARGET_DIR=~/beals-target RUSTC_WRAPPER=`
  - `export PATH=$HOME/.rustup/toolchains/<pinned version>-x86_64-unknown-linux-gnu/bin:$PATH` (the toolchain's own `cargo`, not the shim)
  - `cargo --config 'build.rustc-wrapper=""' test -p beals-ipc --all-features`
- [x] (`a81c095`) **`beals-ipc/README.md` links `../beals-daemon`** as a repo-relative path: fine on GitHub, dead on a docs site.
- [x] (refreshed 2026-12-17) **The graphify graph on `main` was not refreshed after the merge** (it was updated in the worktree, and `graphify-out/` is ignored). Run `mise run graph`.

## Test hygiene

- `unix_socket_is_in_the_instance_folder` (`endpoint.rs`) creates `beals-ipc-test/instances/ep-<pid>` in the real data folder on Linux and macOS and removes only that leaf. The empty `beals-ipc-test/instances` stays. Same family as the beals-daemon follow-up about tests that use `Home::new`.
- The `RpcDaemon` tests build a `Home` from the real user environment (they create nothing).

## Set aside by the final review (judged out of scope, not fixed)

- The `InstanceLock` is not tied to an instance or role, so `bind` cannot check it matches the endpoint (the spec calls it a guard against mistakes; the docs of `bind` say so).
- A leftover socket is checked and then removed in two steps; only the same user or a wrong-lock caller could race it.
- Done (`b8d0964`): the connections hook sees the counts in order, under a lock, so it must not block. jsonrpsee also puts `ConnectionId(0)` into the extensions beside `Peer`, as in both apps.
- Done (`1449ac8`, `3010311`): the BSDs and Apple's systems get the 104-byte socket path limit (left to CI), and `Endpoint::raw` takes the pipe prefix in any case.
- Done (`c47bb1a`): `RpcDaemon::shutdown` succeeds when the daemon closes the connection before it answers; `stop_daemon` still waits for the lock.
- The Unix path-length check runs after `for_instance` has created the instance folder.

## Rulings made during the build

1. Kept the plan's stream types: `Listener::accept` gives `local_socket::Stream`, Windows `connect` gives `DuplexPipeStream<Bytes>`. If wrong: asymmetric types, a follow-up.
2. `RpcDaemon` got a private `fixed: Option<Endpoint>` and a `#[cfg(test)]` `at(home, endpoint)`, because the plan's `at(endpoint)` had no `Home`. If wrong: a small test-only signature change.
3. Task 2 adds any rustix/libc features to the crate's own `Cargo.toml` only. It needed none.
4. Unix-only tests of Tasks 1, 4, 5 and 6 first ran at the Task 2, 3 and 8 WSL runs (your WSL schedule). If wrong: late rework; none was needed.
5. `Endpoint` fields are `pub(crate)` so `bind.rs` and its tests can use them. The public API is unchanged.
6. `Hooks::finished` takes the call's span and members. Without them PCPanel-rs cannot keep `outcome` on its `ipc.request` span or `client` on its counter. If wrong: the signature is bigger than the plan's; no app uses it yet.
7. `mise run lint` and `mise run test` ran once, after the final review, not in Task 8.
8. The fix wave took the cheap deferred items listed above. If wrong: none.

## Cleanup

- [x] `git worktree remove .claude/worktrees/beals-ipc` and `git branch -d beals-ipc` (merged into `main`; both are gone).
