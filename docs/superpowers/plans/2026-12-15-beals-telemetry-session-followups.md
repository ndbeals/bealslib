# beals-telemetry: session follow-ups

Things the build session for candidate #7 deferred, skipped or decided on its own. The crate's own list
(known minors, planned work, items kept as designed) is in
[2026-12-15-beals-telemetry-followups.md](2026-12-15-beals-telemetry-followups.md); this file does not repeat it.

## Not verified (do these first)

- **Nothing was built or run on Linux or macOS.** WSL has Rust but no cached crates, so a run there needs network.
  Code behind `cfg(unix)` was only read: the 0o600 file mode and folder fsync in `delivery/spool.rs` and
  `delivery/install.rs`, and the Unix tests. Push `main` and read the CI result before relying on it.
- **Two tests pass on Windows with or without their fix.** `purge_under_a_file_is_ok` (Windows reports "not
  found", not "not a directory") and `install_id_fails_when_the_file_cannot_be_read` (the error probably comes
  from creating the file, before the re-read branch). They only discriminate on Unix.
- **`mise run check-paths` was not run after the merge**, and the merge commit was not path-guard checked beyond
  the hooks. Run it once before pushing.
- **The last fix commit (`install_id` loop, `target_prefix` doc, flush comment) had no second review.** Its
  tests and `mise run test` pass, but no one re-read the diff after the Opus review that found the issues.
- **No real HTTPS delivery has been exercised.** Tests use a plain-HTTP server on 127.0.0.1 and a fake sender.
  The first real check is an app's first release against a collector with a certificate.
- **Tasks 2, 4, 5, 6 and 10 got no per-task review**, as you asked; Tasks 2, 3, 4, 7 and 9 were written with their
  tests in one step, so there is no failing-first run for them. The whole-branch review and the minors review
  covered them afterwards.
- **`graphify update .` was skipped** (no `graphify-out/` in the worktree). Run `mise run graph` on `main`.

## Traps for the next person

- **`mise run fmt` rewrites `crates/beals-otlp-file/src/{logs,metrics,trace}.rs`.** The copy must stay
  byte-identical to upstream, so after every fmt run `git checkout -- crates/beals-otlp-file/src`. A
  `cargo fmt --check` in CI would fail on that crate. Needs a real fix (an excluded path or per-file skip).
- **`beals-otlp-file` has `[lib] doctest = false`, and `mise run test` passes `--exclude beals-otlp-file` to the
  doc-test step.** Upstream's doc tests import `opentelemetry_otlp_file`, which doesn't exist here. Delete both
  when the crate is replaced by upstream's published one.
- **Several tests need nextest's one-process-per-test isolation** (they use process-wide state: `PROVIDERS`,
  `GUARDS`, `KEEP_ALIVE`, `RUST_LOG`, the start lock). Each has a comment. Plain `cargo test` can fail them.
  `mise run test` runs nextest, so it is fine there.
- **Because of `KEEP_ALIVE`, a drain thread lives until the process exits.** `flush` no longer stops it, on
  purpose (a caught panic calls `flush`, and a daemon must keep draining). A second `start` in one process
  does not get its own drain.
- **The telemetry pipeline stops recording after the first panic**, even a caught one, because the panic hook
  calls `flush`. Documented on `install_panic_hook`, but an app that catches panics will lose telemetry from then on.

## Places the build departs from the plan (the plan text is not updated)

- `in_memory(service, target_prefix, private_targets)` takes the prefix and private targets; the plan has
  `in_memory(service)`.
- A spool that can't be opened, or an install-id read that fails, warns and continues with local files only; the
  plan used `install_id(...)?`, which would make `start` fail.
- `ours` also accepts the exact target `beals_telemetry::panic` at ERROR, so panics reach OTLP; and
  `file_own_only` also keeps `beals_telemetry` targets in the readable file.
- `flush` returns `NotStarted` but still drops the log-writer guards (so off-thread lines aren't lost when
  telemetry is off), and drops the guards before `meters.shutdown()`, not after.
- `private_targets` also covers children (`app::console::x`); `target_prefix` stays a raw prefix.
- `start_with` holds a static mutex for its whole call.
- The Windows `os.build` attribute comes from `windows-registry` 0.101 (a new workspace dependency).
- The root `Cargo.toml` now has `serde` with the `derive` feature for the whole workspace (it was plain
  `serde = "1"` after `beals-ipc` merged); `beals-ipc` still builds and tests pass.
- The plan file still says all of the above the old way. If you want it to match, edit it; I left the approved plan alone.

## Decisions I made without asking

- **Network:** I allowed ordinary cargo downloads from crates.io (public crates only, nothing of yours sent) and
  did not ask first, because the plan can't be built without them. No GitHub fetch happened. Say so if you meant
  "no network at all".
- **Merge:** I merged to local `main` as you asked, resolving conflicts in the root `Cargo.toml`, `mise.toml` and
  `Cargo.lock` (kept both sides; `Cargo.lock` was regenerated from `main`'s copy). I removed the
  `beals-telemetry` worktree and branch. Nothing was pushed.
- **Models:** Sonnet for most implementers and reviewers, Opus for Tasks 5 and 8 and the minors review, and the
  most capable model for the whole-branch review.
- **The session's scratch ledger and per-task reports were deleted** after the final review (they were
  git-ignored). The decisions above are the record.

## Not started

- Nothing in alt-tab, PCPanel-rs or tavo was changed; no app has adopted the crate. Each app's switch is listed in
  the crate's follow-ups file.
