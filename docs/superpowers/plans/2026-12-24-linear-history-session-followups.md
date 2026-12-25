# Linear history after v0.4.0: session follow-ups

On 2026-12-24 the 89 commits after `cfc3a34` (v0.4.0), 22 of them merges, became 45 without merges. The files at the end, `6325bdd`,
are the same as at the old end, `3eda178`.

## To do

- [x] **The new history is only local.** Done: it is on `origin/main`. 85 of the old commits are on `origin/main`, so it takes
  `git push --force-with-lease=main:8b8182e origin main`. If that is refused, something new was pushed: look at it first. Until it is
  pushed, no `git pull` on `main`, which would bring the old commits back. Other clones then reset to the new `origin/main`.
- [x] **See the Windows job of CI pass after the push.** Done with `95fdcb2`, run `51736466156`. On `8b8182e` its build failed to link the tests of `beals-build`
  (`vswhom_find_visual_studio_and_windows_sdk`), so its tests were skipped, those of the parts merged that day included. `6325bdd` leaves
  that crate out, which should fix it, but it has not run on CI.
- [ ] **Delete the branch `backup/main-before-linear`**, the old history, once the new one is pushed and fine:
  `git branch -D backup/main-before-linear`.

## Not checked

- **Most commits in between were not compiled.** Many have a mix of files that never existed before, as branches made side by side now
  follow each other. Compiled, on Linux, and only the crate named: `f84513a` (`beals-daemon`), `80b7762` (`beals-store`), `78b5e06`,
  `9f2ba59` and `87c9c2e` (`beals-ipc`). `Cargo.lock` fits at every commit. No tests were run on any. It matters only for `git bisect`.
- **From `8930edb` to `cd876fd` the Windows tests can't be built on Linux**, for the reason above: skip these in a bisect of that build.
