# The pin's release age, the diff legend and releases without macOS: session follow-ups

What was left on 2026-12-22, after the `beals` pin became a table with `minimum_release_age = "0s"` (`aaec970`),
printed and viewed diffs got a line that names their sides (`d4f1b6b`), and releases dropped macOS (`de15fe1`). There
is no plan or design doc; the reasons are in the commits. More on the pin is in
[the pin and lock follow-ups](2026-12-22-beals-pin-and-lock-session-followups.md).

## Needs the owner

- **Done on `ci-cross`, with v0.3.8: this repo pins `beals` 0.3.7, which has no release** (`40f9613`, pushed). Its release run was still waiting for a
  macOS runner at 18:41 PST; v0.3.6's was cancelled for that reason. Until the pin moves, `mise exec` fails here, and in
  any worktree that has this commit. Once v0.3.8 is published (its run was building at 18:41 PST):
  `mise exec github:ndbeals/bealslib@0.3.8 -- beals update`, `mise install`, commit. To work here before that, set
  `MISE_DISABLE_TOOLS=github:ndbeals/bealslib`: the git hooks still run.
- **The v0.3.7 release run (`51228105611`) can be cancelled.** Its tag has the old workflow, so a rerun would wait for
  macOS again. If it does get a runner, 0.3.7 is simply published.
- **`stash@{0}` in the main checkout can be dropped.** It holds what v0.3.5's `beals update` wrote here, which undid
  part of the path guard's move to hk.

## Known limits

- **The tests still run on macOS** (`test.yml`, on pushes to `main`), so a missing runner can still fail them. No
  longer, with `ci-cross`: the owner asked for that too. The `macos` variable of the `rust-ci` template turns it off.
- **The table form of the pin is written out twice:** in `templates/rust/files/mise.toml.jinja` and in `raise_pin`
  (`crates/beals/src/engine.rs`), which turns an old pin into it. Change both together;
  `an_update_gives_an_old_pin_the_new_form` fails if they differ.
- **`raise_pin` knows two spellings only:** `"x.y.z"` and `{ version = "x.y.z"` with `version` first and exactly those
  spaces. A pin reformatted by hand, or under its own `[tools."github:ndbeals/bealslib"]`, is not raised.
- **An old pin becomes a table on any template's update,** also in a project without the `rust` template.
- **`semver` and `template upgrade-deps` show the same "yours now / will be written"** as the other commands. The
  `semver release` diff comes from git, so its file names still say `a/` and `b/`.
- **The conflict screen has no colour per side.** Red for yours and green for the template on the pane borders was
  suggested, not asked for.

## Not verified

- **The full workspace tests and lint.** Only `beals` was tested (382 tests) and linted, on Linux, before v0.3.8.
- **The release workflow without macOS** had not finished once when this was written.
- **The line in the viewer** is covered by a test for its text, not its colours, and was not looked at in a terminal.
  The printed one was, through `delta` 0.25.0 and with `NO_COLOR`; not with our own colours (no `delta`), nor with
  `delta`'s pager open.
- **`beals update` turning an old pin into the table in a real project.** Only the engine's tests did it.
- **mise installing a release less than a day old through the new option.** `mise ls-remote` and `mise latest` listed
  the hidden ones with it. An exact pin was never held back, so the option matters for `mise latest`, `upgrade` and
  the like.
- **No one but the author reviewed any of this.**
