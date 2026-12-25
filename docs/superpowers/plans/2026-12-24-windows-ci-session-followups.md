# Windows tests red on `main`: session follow-ups

`95fdcb2` allows `large_enum_variant` on `Claim` (`beals-ipc`), which had failed the Windows build job and so skipped the Windows
tests. Run `51736466156` on it is green: 2029 tests passed on Windows. v0.4.1 has the same code without that attribute, so it needs
no new release.

## To do

- [x] **A release goes out while `Test` is red.** `.github/workflows/release.yml` didn't wait for it: v0.4.1 was published before its
  `Test` run failed, with about 21,000 new lines whose tests had never run on Windows. The `release` template has the answer, a `check`
  job that compares the tag with `Cargo.toml` and waits for `Test` on the tag's commit; this repo's own workflow never got it.
  Now it has that job, and `release` needs it. **Its first real run is v0.4.2's** (see Not checked). Before that, its scripts
  were run by hand against finished `Test` runs (passed, failed, cancelled, none), not against one still going.
  If a newer push cancels the queued `Test` of the tagged commit, the release fails and says so: re-run that `Test`, then the
  release's failed jobs.
- [x] **The `release` template called a cancelled `Test` failed.** That sent the reader looking for a bug when a re-run is enough. Its
  `check` job now ends as this repo's does, and `release_template.rs` compares the two. Apps get it with their next `beals update`,
  from v0.4.2 on.
- [x] **A comment in `.github/workflows/test.yml` was wrong,** and in the `rust-ci` template. "Runs on main all finish" holds only for
  a run that has started: GitHub cancels one that waits when a newer push queues. 9 of the last 40 runs on `main` ended so. Only the
  comment changed, so that still happens.
- [ ] **The path guard fails in CI after a rewritten history.** The old end is gone then, so it checks every commit again, and 15 lines
  in 7 old commits have no `path-ok` (run `51731411526` on `ae38d5f`). All are made-up paths in tests, comments and docs. The next pushes
  passed, so it matters only at the next rewrite.

## Not checked

- **How v0.4.2's release ended** (run `51749027346`, the first with `check`). At 07:45 UTC on 2026-12-25 `check` had passed the tag's version
  and was still waiting after 5.5 minutes, as `Test` on `add2c33` (run `51749027147`) was queued behind the one on `ff91ad8`. **A push to
  `main` before that `Test` starts cancels it, and the release fails.** Still open: whether `check` passes once `Test` does, with
  `actions: read` as its token's only extra right, and the way back after a cancelled `Test` (re-run it, then the release's failed jobs).
- **The template's `check` job with its new ending** (`f336d37`) has not run on GitHub. `actionlint` with shellcheck passes on it, and
  its scripts are the same text as this repo's. The first real try is an app's release after its `beals update`
  with v0.4.2.
- **`mise run test` and `mise run lint` were not run here** after `f336d37` and `67fbb38`: only the 16 tests of the `release` and
  `rust-ci` templates, and `cargo fmt --check`. `Test` on `add2c33` is the first full one.
- **`beals update` in this repo was not tried** after `67fbb38`. `.config/beals.lock` still has the old comment of `test.yml`, as only
  `beals` writes that file. The template and `test.yml` have the same new text, so the next update should find no conflict.
- **11 tests are skipped in the Windows run**, and `mise run vm`, the checks on a real desktop, was not run in this session.
- **The published Windows program was never started.** The Linux one was: it says `0.4.1 (db5c505 2026-12-25)`.
- **No app was built against v0.4.1.** That the lint doesn't reach them is how cargo treats dependencies, not something that was tried.

## Shortcuts

- **`check` is a copy of the template's job,** so a later fix has to be made in both. `release_template.rs` fails if their scripts differ,
  but doesn't run them, and doesn't compare the rest of the job (`permissions`, the timeout, the checkout).
- **`check` gives up after 90 minutes**, with the time `Test` waits behind another run. Nothing is published then, but GitHub's timeout is
  the only message.
- **`build` doesn't wait for `check`,** as in the template: faster when `Test` is green, two wasted builds when it is red.
- **`Claim` has `#[allow]`, not `#[expect]`,** as only Windows is over the limit. So nothing tells when it is no longer needed.
