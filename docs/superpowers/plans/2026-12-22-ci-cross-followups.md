# Cross-compiled CI tests: follow-ups

What the work in `2026-12-22-ci-cross.md` measured and left open. Draft pull request #9.

## Timings

Against v0.3.0 (run `51193085892`). New: run `51230027589`, with caches.

- **Windows:** 730 s before. Now 391 s from start to end: 284 s on Linux, then 99 s on the Windows runner.
- **Linux:** 321 s before, 315 s now.
- **macOS:** 1485 s before, without a build cache. Now 198 s to build and lint on Linux, and no tests.
- **`beals` tests on Windows** (the move to `gix`): 65.5 s for 328 tests before, 31.0 s for 378 now.
- **Without caches** the builds took 27 minutes for Windows, 10 of them the SDK download, and 14 for macOS.

One run each, so differences of a few seconds mean nothing.

## Open

- [ ] **The first run on `main` after the merge is slow:** a pull request's caches aren't visible to `main`, so it
  downloads the SDK and builds both targets from scratch.
- [ ] **`release.yml` still waits for a Mac,** and publishes nothing without one, which is what stopped v0.3.1.
  Options: publish without macOS when it gets no runner, drop it, or build it on Linux with cargo-zigbuild.
- [ ] **The cross-built macOS tests have never run on a Mac.** Three jobs got no runner. The root daemon test
  (`live_root`) no longer runs there either.
- [ ] **The `rust-ci` template** still has the native workflow. When it follows, bring back the comparison of the two
  workflows in `crates/beals/tests/rust_ci_template.rs`.
- [ ] **`upgrade-deps` doesn't know** the sccache version in `cross-test.yml` (a test fails when it differs from
  `test.yml`), nor cargo-zigbuild, zig and cargo-xwin in `mise.toml`.
- [ ] **Cache storage is over GitHub's 10 GB** (10.8 GB). The old Windows and macOS caches go unused after the merge.
- **The macOS framework stubs** in `.github/cross/frameworks` list only what `notify` uses now. A new `notify` can need
  more; the link error names the symbol.
