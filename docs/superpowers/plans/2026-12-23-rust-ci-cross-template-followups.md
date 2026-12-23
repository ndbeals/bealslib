# Cross-compiled tests in the `rust-ci` template: follow-ups

What was left on 2026-12-23, after the work of [the design](../specs/2026-12-23-rust-ci-cross-template-design.md) was
merged into the local `main`. Follow-ups of this repo's own workflow are in
[the earlier list](2026-12-22-ci-cross-followups.md).

## Needs the owner

- [ ] **Push `main` and release.** Until then, don't run the released v0.3.13's `beals update` in this repo: it has the
  old `rust-ci` template under the same version number, so it can take the new one's changes out of the lock and
  `mise.toml`. Read from the code, not tried. A `beals` built from this checkout is fine.
- [ ] **Run `mise install`.** The `beals` pin went from 0.3.10 to 0.3.13.
- [ ] **Projects on the old workflow lose their macOS tests** at their next `beals update`: macOS is then only built and
  linted. `alt-tab` has macOS off; its update was tried on a copy and had no conflict.

## Not verified

- [ ] **No workflow rendered by the template has run on GitHub.** Try one project first. New against this repo's
  workflow: one archive, the native Windows job beside the macOS cross build, no `frameworks` folder, and
  `env.sh` making the zig scripts executable. `actionlint` 1.7.12 with shellcheck passes for every choice.
- [ ] **A macOS link without the `frameworks` folder** was never tried, also not locally.
- [ ] **"zig needs no licence of Apple's"** in the design is from general knowledge, not looked up.
- **Only `beals` was tested and linted** (393 tests on the branch, and its tests again after the merge), not the whole
  workspace. Nothing was built for Windows or macOS.
- **`upgrade-deps` was seen to move** zig and cargo-zigbuild here and in the template. cargo-xwin was at its newest, so
  only finding its pin is tested.

## Shortcuts and limits

- **A project that links Apple frameworks fails its first macOS build** until it adds stubs. `notify` is enough to
  need them.
- **A GPUI project needs its own step for Linux packages** (`libfontconfig-dev`, `libxkbcommon-dev`), as here. The
  template doesn't look at the `rust` template's `gui`.
- **The archive uses default features.** A project whose `test` task uses others changes "Build the tests" too.
- **With `linux` off, nothing runs the tests of proc-macro crates.**
- **The comparison test lists this repo's differences as exact text** (`crates/beals/tests/rust_ci_template.rs`), so an
  edit of those steps in `test.yml` or `cross-test.yml` needs the same edit there.
- **It skips `uses:` lines,** so the template's actions can fall behind this repo's, and nothing says so. There are
  more of them now, in two workflows.
- **The test's YAML check is a small one of its own.** It missed an undefined `matrix.runner` that `actionlint` found.
  `actionlint` still isn't pinned or run in CI.
- **A comment in the rendered `test.yml` is only half right:** "Each OS lints its own cfg code" is about the native
  jobs; the others are linted in `cross-test.yml`.
- **[The first template design](../specs/2026-12-22-rust-ci-template-design.md) still describes the native macOS job.**
