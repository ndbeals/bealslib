# Cross-compiled CI tests: follow-ups

What the work in `2026-12-22-ci-cross.md` measured and left open. Pull request #9, merged on 2026-12-23. States are as
of 2026-12-23 04:56 UTC.

## Timings

Against v0.3.0 (run `51193085892`). New: run `51230027589`, with caches.

- **Windows:** 730 s before. Now 391 s from start to end: 284 s on Linux, then 99 s on the Windows runner.
- **Linux:** 321 s before, 315 s now.
- **macOS:** 1485 s before, without a build cache. Now 198 s to build and lint on Linux, and no tests. The one time
  a Mac was free, its job took under a minute.
- **`beals` tests on Windows** (the move to `gix`): 65.5 s for 328 tests before, 31.0 s for 378 now.
- **Without caches** the builds took 27 minutes for Windows, 10 of them the SDK download, and 14 for macOS.

One run each, so differences of a few seconds mean nothing.

**On `main` since:** the first run (`51237421963`) had no caches and took 35 minutes. The second (`51250304408`, with
the new Pkl, KDE, icon and timer code) took 468 s to the end of the Windows tests, 366 s of it the Windows build on
Linux; the Linux job took 358 s. All jobs passed.

## Open

- [ ] **No tests run on macOS any more.** The cross-built ones work: all 1208 passed on a Mac on 2026-12-23, the root
  daemon test (`live_root`) included. To bring them back, give the target a `runner` in `test.yml` again, and a step
  for `live_root` in `cross-test.yml` (removed in "run no tests on macOS"). Code merged since then, from v0.3.9 on, has
  only been built and linted for macOS.
- [x] **The `rust-ci` template** has the cross-compiled workflows (opt-in via `windows_cross`, default off) and
  the comparison test in `crates/beals/tests/rust_ci_template.rs` is back.
- [x] **`upgrade-deps` knows** cargo-zigbuild, zig and cargo-xwin in `mise.toml` (through `templates/rust-ci/template.pkl`).
- [ ] **Cache storage is over GitHub's 10 GB** (10.6 GB in 6090 entries), so GitHub evicts some. The caches of the old
  Windows and macOS jobs and of pull request #9 are unused now and can be deleted.
- [ ] **`beals-golden`'s doc examples still show `env!("CARGO_MANIFEST_DIR")`** (`crates/beals-golden/src/lib.rs`), which
  `CLAUDE.md` now forbids in tests: a test copied from them fails when it runs from an archive.
- [x] **`test.yml` still said "Runs on main all finish",** and so did the template (both corrected since). GitHub
  cancels a waiting run when a newer one queues, as run `51231733134` was.
- **The macOS framework stubs** in `.github/cross/frameworks` list only what `notify` uses now. A new `notify` can need
  more; the link error names the symbol.

## Shortcuts and limits

- **The Windows SDK in the cache gets old.** Its key is cargo-xwin's version and the architecture, and nothing pins the
  SDK's own version. A cache miss, or a new cargo-xwin, fetches Microsoft's newest, which takes 10 to 15 minutes.
- **`listed_crates_build` is left out of the Windows run by name** (`cross-test.yml`). Rename it, or add another test that
  runs the compiler, and that run fails until the filter follows.
- **Tests on the Windows runner that call `cargo` use the runner's own stable Rust,** not the pinned one.
- **`.github/cross/zigcc-macos.sh` copies the flags cargo-zigbuild passes itself,** as of 0.25.1. Compare them when it is
  upgraded.
- **`env.sh` for Windows was never run outside CI,** because it accepts Microsoft's licence. For macOS it was run on a
  Linux PC too. Clippy for Windows works without it and without the SDK (2026-12-24): `RUSTC_WRAPPER=` set to nothing, and
  `CC_`, `CXX_`, `AR_` and `RC_x86_64_pc_windows_msvc` set to scripts that only create the output file.
- **`actionlint` is not pinned and CI doesn't run it.** It was run by hand on each change, at its newest version.
- No one but the author reviewed any of this.
