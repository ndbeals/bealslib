# sccache in CI and the `rust-ci` template: session follow-ups

What was left on 2026-12-22, after [the plan](2026-12-22-rust-ci-template.md) was merged into the local `main`
(`d638874`). The next two pieces, project names and crate lists, are in
[the notes](../specs/2026-12-22-project-name-and-crate-lists-notes.md).

## Needs the owner

- **Push `main`.** The template, its drop script fix and other sessions' work are only local. v0.2.2 was tagged
  before the template.
- **Don't apply `rust-ci` in another repo before the workflow has passed on GitHub** (next section).
- **Confirm the "Proposed, not objected to" list for crate lists in the notes.** The one for project names is
  confirmed and built ([design](../specs/2026-12-22-beals-project-name-design.md)).

## Not verified

Partly out of date: v0.3.0 passed on all three OSes with this workflow, drop step included. What is known since is in
[the later follow-ups](2026-12-22-ci-cross-and-gix-session-followups.md).

- **The new workflow has not finished once.** Run `51186756200` (`ff80ce3`) was the first, with empty caches. At
  22:46 UTC: Linux tests passed, but took 912 s (134 s the run before, with a warm `rust-cache`); Windows was
  still testing after 16 minutes. The job stopped at 30 minutes (60 since). If Windows hits that, `rust-cache` saves nothing,
  though sccache should keep what it already uploaded.
- **Run `51187006645` (v0.2.2) was waiting behind it** and is the first that can show sccache hits.
- **It is slower so far, and the owner accepts that for the better cache hits (2026-12-22).** v0.3.0 with warm
  caches: test step 261 s on Linux, 511 s on Windows, about 80% sccache hits. How it was to be judged: compare a warm run after a `Cargo.lock` change with the old numbers: about
  90 s of test builds on Linux, 105 s on Windows; test step 134 s and 242 s. The dropped libraries are fetched
  one by one on every run, which costs time. If it is slower, remove the drop step first: it only saves storage.
- **The drop step has only run on Linux, by hand.** On Windows and macOS it is untested, `uv` finding a Python
  included.
- **Cache size.** The caches were at about 10.5 GB, around GitHub's 10 GB limit, before sccache's entries came.
  Check that the newest `rust-cache` set of each OS survives.
- **macOS has not run since `c0f3b54`.** GitHub gave no runner for v0.2.1 (three tries) or for `ff80ce3`. So
  `c60b7f1`, the fix for the `beals-ipc` test that failed there, is unproven, and so is all later code.

## To fix

- **The actions pinned in `rust-ci` go stale unseen.** Dependabot upgrades them in this repo only, and
  `renders_this_repos_ci` skips `uses:` lines so that its pull requests pass. Someone has to copy them over.

## Not looked at

- Dependabot's pull requests #7 and #8: Linux and Windows passed, macOS got no runner, and nobody ran it again.
  #5 and #6 were not opened.
- A Dependabot update job on `main` failed (run `51168323682`): its own container image was missing. Not retried.

## Shortcuts and limits

- `SCCACHE_CACHE_PROC_MACROS` is on in CI. Its key covers the linker but not the system libraries, so a runner
  image with a new C library can reuse an old macro. sccache leaves it off by default for that reason. It does
  nothing on Windows.
- sccache's documentation says `cargo check` output can't be cached. It can: tested with 0.21.0 and 0.22.0.
- The two `drop_script_*` tests need `uv` on the PATH, so they fail outside mise.
- `rust-ci` needs the `rust` template's files, and nothing enforces it. CI is red until the first crate exists.
- No one but the author reviewed the script, the workflow or the template.
