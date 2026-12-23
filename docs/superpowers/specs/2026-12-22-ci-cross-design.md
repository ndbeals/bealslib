# Cross-compiled CI tests: design

Linux builds the test binaries for every OS; the Windows runner only runs them. macOS is built and linted, but no
longer tested: its runners were too often unavailable (decided 2026-12-23). Release builds stay
native (`release.yml`). Background and the trial: `../plans/2026-12-22-ci-cross-and-gix-session-followups.md`.

## Jobs

- `test.yml`, job `linux`: what the Linux job did before (`mise run test` with the doc tests and the
  compile-fail tests, the root daemon test, clippy).
- `test.yml`, job `cross`: calls `cross-test.yml` once per OS. A called workflow, so that Windows' tests
  wait for Windows' build only; with a plain matrix, `needs` waits for every OS.
- `cross-test.yml`, job `build` (Linux): the `features` checks, two `cargo nextest archive`s, clippy with
  warnings as errors, all for the target. Uploads the archives.
- `cross-test.yml`, job `run`: on the OS's own runner, checks out the source, downloads the archives and runs
  them. No Rust build, no sccache, no `target` cache. An OS called without a `runner` (macOS) skips it; giving
  it one brings the tests back.

## Building for another OS

`.github/cross/env.sh`, sourced with `TARGET` set, exports what plain `cargo` needs, `CARGO_BUILD_TARGET`
included. So the `mise` tasks (`features`, `lint`) run unchanged for another target, in CI and on a Linux PC.

- **Windows:** `cargo xwin env` prints it (clang-cl, lld-link, Microsoft's CRT and SDK). The runner image has
  clang, ninja and cmake; `llvm-ar` is Rust's `llvm-tools`. The SDK took 10 to 15 minutes to download, so it is cached
  under cargo-xwin's version and the architecture. Using it accepts Microsoft's SDK licence.
- **macOS:** cargo-zigbuild has no `nextest` or `env` command, so two small scripts call its `zig` wrapper as
  linker, C compiler and archiver. The two frameworks `notify` links are stubs in `.github/cross/frameworks`.

cargo-zigbuild, zig and cargo-xwin are pinned in `mise.toml`, for Linux only.

## Tests

- Paths come from `CARGO_BIN_EXE_*` and `CARGO_MANIFEST_DIR` at run time. nextest sets both, and points them
  at the new place when it runs an archive; cargo sets both too since Rust 1.94.
- `compile_fail` and `plan_fail` need the compiler, so they aren't put in the archives. They still run in a
  local `mise run test` on any OS.
- `listed_crates_build` compiles a project, so the `run` job leaves it out.
- Tests of a proc-macro crate are built for the host, so they aren't archived either: Linux runs them.
- Two archives, because `beals` is built apart (see `mise.toml`, `test`).

## Not in this change

The `rust-ci` template keeps the native workflow until this one has proved itself, so the test that compares the
two workflows goes for now.
