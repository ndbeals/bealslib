# Cross-compiled tests in the `rust-ci` template: design

Brings what [the cross-compiled CI tests](2026-12-22-ci-cross-design.md) proved here to
[the template](2026-12-22-rust-ci-template-design.md). No engine code changes.

## What a project gets

| Choice | Result |
|---|---|
| `linux` | tests and clippy on a Linux runner, as before |
| `windows` | the same on a Windows runner, as before |
| `windows` and `windows_cross` | Linux builds and lints the tests, the Windows runner only runs them |
| `macos` | Linux builds and lints the tests; they don't run |
| none | no workflow |

`cross-test.yml` and `.github/cross/` come only with `macos` or `windows_cross`. They build on a Linux runner
also when `linux` is off; then nothing runs the tests of proc-macro crates, which are built for the host.

## Decisions

- **A project opts in to Microsoft's licence: `windows_cross` is off by default.** cargo-xwin accepts it on behalf
  of whoever runs the CI, and only they can do that. `beals update` gives a new variable its default without
  asking, so a default of "on" would accept it unseen. Turn it on with
  `beals update --template rust-ci --set windows_cross=true`.
- **Tests with `env!("CARGO_BIN_EXE_*")` keep working without it,** because the Windows runner then builds them
  itself. A project that opts in first reads those paths with `std::env::var`; `env!("CARGO_MANIFEST_DIR")` too.
  The variable's description says so. macOS runs no tests, so there it doesn't matter.
- **macOS has no such switch:** zig needs no licence of Apple's.
- **A project adds its own by editing its copy,** as with the workflow so far; `update` merges around it. There is
  no variable for test filters or steps. What it may need:
  - a test that needs the compiler: `and not binary(<name>)` in "Build the tests" (`cross-test.yml`);
  - a framework the project links on macOS: a stub in
    `.github/cross/frameworks/<Name>.framework/<Name>.tbd`. `env.sh` uses that folder if it exists. bealslib's
    own are an example; without one the link error names the framework;
  - Linux packages, a features check, a second archive: steps of its own.
- **The archive holds what `mise run test` of the `rust` template runs:** the workspace with default features.
  No tests is no failure, there too.
- **`env.sh` makes the zig scripts executable,** because `beals` writes files without that bit.

## Pins

cargo-zigbuild, zig and cargo-xwin are in the template's `mise.toml`, each only if the choices need it, and in
`tools` with a `find` for their inline table (`os = ["linux"]`). `upgrade-deps` moves them in the template, and in
this repo's `mise.toml` through the update it ends with. That update merges against `.config/beals.lock`, so
this repo is brought up to the new template in the same change, with `windows_cross` on.

## Comparing with this repo's workflows

The test renders the template with `windows_cross` on. A list in the test holds each place where this repo
differs: this repo's text and the template's. Each must be found exactly once; with them swapped, the files must
be equal. `uses:` lines are left out, because Dependabot upgrades those here only. `env.sh` and the zig scripts
must be equal as they are.

## An old project

`beals update` keeps Linux and Windows as they were, in the same job, `test`. macOS moves from its own runner to
a build on Linux, so **its tests no longer run**. Steps the project added to the job stay. A test updates a
project from the old workflow (`crates/beals/tests/fixtures/rust-ci-native.yml`), unedited and edited.

## Not checked

Neither workflow has run on GitHub from the template. What differs from this repo's is the single archive and the
native Windows job beside the cross build.
