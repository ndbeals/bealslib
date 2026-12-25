# Windows tests red on `main`: session follow-ups

`95fdcb2` allows `large_enum_variant` on `Claim` (`beals-ipc`), which had failed the Windows build job and so skipped the Windows
tests. Run `51736466156` on it is green: 2029 tests passed on Windows. v0.4.1 has the same code without that attribute, so it needs
no new release.

## To do

- [x] **A release goes out while `Test` is red.** `.github/workflows/release.yml` didn't wait for it: v0.4.1 was published before its
  `Test` run failed, with about 21,000 new lines whose tests had never run on Windows. The `release` template has the answer, a `check`
  job that compares the tag with `Cargo.toml` and waits for `Test` on the tag's commit; this repo's own workflow never got it.
  Now it has that job, and `release` needs it. **It has not run on GitHub yet:** the next release is the first real try. Its scripts
  were run by hand against finished `Test` runs (passed, failed, cancelled, none), not against one still going.
  If a newer push cancels the queued `Test` of the tagged commit, the release fails and says so: re-run that `Test`, then the
  release's failed jobs.
- [ ] **The `release` template calls a cancelled `Test` failed.** It publishes nothing either, but "Test failed" sends the reader looking
  for a bug when a re-run is enough. Copy the end of the `check` job (the `conclusion` part) from this repo's `release.yml` to
  `templates/release/files/.github/workflows/release.yml.jinja`. Apps get it with their next `beals update`.
- [ ] **A comment in `.github/workflows/test.yml` is wrong.** "Runs on main all finish" holds only for a run that has started: GitHub
  cancels one that waits when a newer push queues. 9 of the last 40 runs on `main` ended so. Look for the same comment in the `rust-ci`
  template.
- [ ] **The path guard fails in CI after a rewritten history.** The old end is gone then, so it checks every commit again, and 15 lines
  in 7 old commits have no `path-ok` (run `51731411526` on `ae38d5f`). All are made-up paths in tests, comments and docs. The next pushes
  passed, so it matters only at the next rewrite.

## Not checked

- **The new `check` job on GitHub**, above all waiting for a `Test` that is still going, whether `actions: read` is enough for the job's
  token, and the way back after a cancelled `Test` (re-run it, then the release's failed jobs). Look at all three at the next release.
- **11 tests are skipped in the Windows run**, and `mise run vm`, the checks on a real desktop, was not run in this session.
- **The published Windows program was never started.** The Linux one was: it says `0.4.1 (db5c505 2026-12-25)`.
- **No app was built against v0.4.1.** That the lint doesn't reach them is how cargo treats dependencies, not something that was tried.

## Shortcuts

- **`check` is a copy of the template's job, and no test covers it.** `release_template.rs` tests only the template, so a later fix has to
  be made in both.
- **`check` gives up after 90 minutes**, with the time `Test` waits behind another run. Nothing is published then, but GitHub's timeout is
  the only message.
- **`build` doesn't wait for `check`,** as in the template: faster when `Test` is green, two wasted builds when it is red.
- **`Claim` has `#[allow]`, not `#[expect]`,** as only Windows is over the limit. So nothing tells when it is no longer needed.
