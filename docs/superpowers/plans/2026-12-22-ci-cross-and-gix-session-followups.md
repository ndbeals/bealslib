# CI check, cross-compiling and gix: session follow-ups

What was left on 2026-12-22 after a look at how CI does, the merge of Dependabot's #5 to #8, the move of
`beals`' repository reads to `gix` (`c1710a7`) and a trial of cross-compiling the tests. Run states are as of
2026-12-23 00:53 UTC.

## Needs the owner

- [ ] **v0.3.1 was never published.** GitHub gave its macOS build no runner (run `51204319302`), and `release.yml`
  publishes only when every OS built. The tag exists, and v0.3.0 is still the newest release. v0.3.2's run
  (`51211884063`) was queued and can end the same way. Rerun the failed job (`gh run rerun <id> --failed`), or
  decide that a release may go out without macOS.
- [ ] **`main` and `origin/main` have diverged:** 19 local commits (before this file) against 2 on GitHub
  (`c49f221`, `b450527`, release v0.3.2). `git merge-tree` finds no conflict. Merge before pushing. v0.3.2 has none of
  the local commits.
- [ ] **Cross-compiling needs three yeses:** push a branch, open a draft pull request, and accept Microsoft's SDK
  licence in CI, which using `cargo-xwin` means.

## Ready to start: cross-compile the tests on Linux

The owner's idea: Linux builds the test binaries for every OS, and Windows and macOS runners only run them.
Release builds stay native. No spec or plan is written; this is the design as last proposed.

- One Linux job per OS makes a `cargo nextest archive` and runs clippy and the `features` checks for that target.
- Windows and macOS jobs download the archive and run it, without a Rust build or caches.
- Doc tests and the compile-fail tests (`compile_fail`, `plan_fail`) run on Linux only: they need the compiler.
- Pull requests can skip the macOS run and still compile and lint its code.
- First in this repo, then in the `rust-ci` template.

What the trial showed (on Linux, nothing kept in the repo):

- **macOS builds.** cargo-zigbuild 0.25.1 with zig 0.17.1 linked every test of the workspace, `aws-lc-sys` included.
  Without `beals`, the archive is 62 MB. `beals` linked but wasn't archived. **None of it ran on a Mac.**
- **`notify` needs two Apple frameworks** that zig doesn't have. Stub `.tbd` files (`tbd-version: 4`, target
  `arm64-macos`, install name `/System/Library/Frameworks/<name>.framework/Versions/A/<name>`), found through
  `-Lframework=<folder>` in the target's rustflags, were enough, with these symbols. A new `notify` can need more.
  - `CoreServices`: `_FSEventStreamCreate`, `_FSEventStreamGetLatestEventId`, `_FSEventStreamInvalidate`, `_FSEventStreamRelease`, `_FSEventStreamScheduleWithRunLoop`, `_FSEventStreamStart`, `_FSEventStreamStop`, `_FSEventsGetCurrentEventId`
  - `CoreFoundation`: `_CFArrayAppendValue`, `_CFArrayCreateMutable`, `_CFArrayGetCount`, `_CFArrayGetValueAtIndex`, `_CFArrayInsertValueAtIndex`, `_CFRelease`, `_CFRetain`, `_CFRunLoopGetCurrent`, `_CFRunLoopRunInMode`, `_CFRunLoopStop`, `_CFRunLoopWakeUp`, `_CFURLCopyAbsoluteURL`, `_CFURLCopyFileSystemPath`, `_CFURLCopyLastPathComponent`, `_CFURLCreateCopyAppendingPathComponent`, `_CFURLCreateCopyDeletingLastPathComponent`, `_CFURLCreateFilePathURL`, `_CFURLCreateFileReferenceURL`, `_CFURLCreateFromFileSystemRepresentation`, `_CFURLResourceIsReachable`, `_kCFAllocatorDefault`, `_kCFRunLoopDefaultMode`, `_kCFTypeArrayCallBacks`
- **cargo-zigbuild has no `nextest` command.** The archive was made by `cargo nextest archive` with cargo-zigbuild's
  generated `zigcc-aarch64-apple-darwin-*.sh` wrapper as the target's linker and C compiler, after a first
  `cargo-zigbuild build` had made the wrapper.
- **12 files bake in paths of the build machine** (`CARGO_BIN_EXE_*`, `CARGO_MANIFEST_DIR` through `env!`), two of them
  only in doc comments or unit tests (`beals-golden`, `beals-ipc/src/schema.rs`). They must read them at run time;
  check nextest's docs on archives for the variables it sets.
- **Windows wasn't tried:** no clang here. `cargo-xwin` also wants ninja for CMake.
- **The "5 to 7 minutes" for Windows is a guess** from the v0.3.0 run: 730 s, of which 96 s ran tests.

## Not verified

- **The `gix` change has not run on Windows or macOS,** only been linted for both. That it is faster on Windows is
  expected, not measured. Linux: 1871 to 646 git launches in the `beals` tests, 37 s to 24 s. Compare the `beals` nextest
  summary with v0.3.0's Windows run (65 s).
- **`c8c1c69` (no macOS on pull requests) has not run on GitHub.** It leaves an `exclude` entry with an empty `os` on
  `main`, which should match nothing. `actionlint` wasn't run: mise has no version set for it.
- **The full `mise run test` was not run** after these changes: the `beals` tests and the workspace's lint were.
- **macOS last passed on v0.3.0** (`085d71d`) and pull request #7. v0.3.1 and `5b62ee6` got no runner. Skipping it on pull
  requests doesn't help `main` or releases.

## To fix

- [ ] **`test.yml` says "Runs on main all finish", and they don't.** GitHub keeps one waiting run per concurrency group,
  so merging #5 to #8 in a row cancelled the first three. Only the last commit was tested. The template says the same.
- [ ] **Cache storage was 11.1 GB in 4569 entries,** over GitHub's default 10 GB, so useful caches may be evicted.
  Not looked at since. Cross-compiling would drop the Windows and macOS caches.

## Ideas not done

- On Windows, put Git's `mingw64/bin` first on `PATH`, so each call skips the `cmd/git.exe` launcher. Which one the
  runner uses wasn't checked.
- Put the tests' temporary folders on the runner's `D:` drive. Not measured.

## Shortcuts and limits

- **`Proj::commit` in `crates/beals/tests/common/mod.rs` is not `git commit`:** no hooks, no filters (so no line-ending
  conversion), plain files only (it panics on a symlink), and it drops index flags such as skip-worktree.
- **`LOCKFILE` in `crates/beals/tests/semver.rs` is written by hand** in lockfile version 4. A cargo that writes another
  version would show up as extra lines in those tests' diffs.
- **`gix` now decides what `semver release` and `upgrade-deps` see as clean, ignored and tagged.** One test compares it
  with git's behaviour. Submodules, SHA-256 repositories and the reftable format were not tried.
- No one but the author reviewed any of this.

## Decided

- Slower CI runs are fine for better sccache hits, so the drop step stays.
- Commits, tags, merges, worktrees and the printed diff stay with `git`: hooks, signing and its exact output.
- The `semver` crate stays: it is what cargo itself uses to read versions.
