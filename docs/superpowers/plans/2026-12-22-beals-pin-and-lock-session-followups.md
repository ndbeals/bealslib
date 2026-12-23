# The beals pin and hidden values in the lock: session follow-ups

What was left on 2026-12-22, after the `rust` template's `beals` pin and the lock were fixed (`44ede64`) and this repo's
own pin was moved (`cb506a0`). There is no plan or design doc; the reasons are in those commits. What an app has to do is
in [the upgrade notes](2026-12-17-upgrade-notes.md). `aaec970` later changed the pin to a table.

## Needs the owner

- **No published release has the fix yet** (checked 18:37 PST). v0.3.5 doesn't have it. v0.3.6 is tagged, but its
  release run failed (the macOS build was cancelled), so it has no GitHub release. v0.3.7's run was still queued.
- **Don't pin 0.3.7 anywhere before it is published.** The main checkout had an uncommitted `mise.toml` with it, from
  another session: every `mise exec` and `mise run` there fails until the files exist. This session ran into that and so
  asked `mise-versions.jdx.dev` for 0.3.7 too early, which may make it remember the 404 for a while.
  `MISE_USE_VERSIONS_HOST=0 mise install` goes around it.
- **Don't run `beals update` in this repo with the released 0.3.5.** Its rust template still pins 0.3.0 and is older than
  this repo's, so it lowers the pin and undoes newer template changes.
- **alt-tab still has to be updated,** with a published release that has the fix. The `../alt-tab` on this PC has no
  `.config/beals.lock` on any branch, so its templates were applied in another clone. Look there. If a commit there has
  git's user name as `holder`, clean that up before its first push. Its own follow-ups still list both problems as open.

## Known limits

- **`update` pins a version that may not be published.** The pin is the version that runs, so updating right after a
  release, or with a build from `main`, breaks `mise` in that project until the release is out. Nothing warns about it.
- **Only `mise.toml` in the project's root is raised,** not `.mise.toml`, `mise.local.toml` or `.config/mise.toml`. It is
  raised in any project that has the pin, also without the `rust` template.
- **A pin such as `latest` should conflict on the `rust` template's update after every `beals` release,** since the
  template's line now changes each time. Read from the code; there is no test for it.
- **`--set holder=X` with `license = false` is dropped without a word.** The lock doesn't record whether a value was typed
  or a default, so a hidden value can't be kept without keeping git's user name too.
- **Nothing checks that templates read a variable only where its `when` holds.** One that does would render the default,
  not the user's value, and with `git_user_name()` that depends on who runs `update`. No built-in template does.
- **`beals update --template X` cleans only X's values:** a hidden one of another template stays until that is updated.
- [x] **`upgrade-deps` refused to run after a version bump** until `beals update` was run here and committed. Fixed: a
  newer `beals` alone no longer counts as behind, and the pin goes up with the next upgrade.
- **The owner's name stays in this repo's history** (`5a441aa` and later locks). Left on purpose: it is in `LICENSE` and
  on the commits too.

## Deferred

- [x] **`rust-ci` pinned sccache in the workflow, while `apply` keeps a project's older one in `mise.toml`.** Fixed: the
  workflow reads the version with `mise current sccache`. The new step has not run on GitHub yet.

## Not verified

- [x] **Windows and macOS,** for both fixes. The tests and lint passed on all three OSes for v0.3.6 (CI run `51226115114`),
  which has both.
- **The apply and update forms by hand** with hidden variables; only the engine's tests and `--no-tui` runs cover them.
- [x] **The full tests and lint on `cb506a0` or later.** They passed in that run, and on Linux on `8bdf218` plus the
  sccache fix.
- **That the pinned `beals` is the one that runs.** On this PC a copy in cargo's bin folder comes first on PATH, also
  under `mise exec`, so an old copy there would still refuse the lock.
- **"About 15 minutes" and the `MISE_USE_VERSIONS_HOST` advice** in the upgrade notes come from the task and alt-tab's
  follow-ups, not from a check here.
