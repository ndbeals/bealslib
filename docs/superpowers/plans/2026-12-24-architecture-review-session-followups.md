# Architecture review and the Linux GUI desktop: session follow-ups

What the session of 2026-12-23 and 24 left. What changed and why is in [the report](2026-12-24-architecture-review-report.md), with its
known limits. What is open in one crate is in that crate's file: [template files](2026-12-23-beals-template-file-followups.md),
[beals-gui](2026-12-22-beals-gui-followups.md), [beals-widgets](2026-12-23-beals-widgets-followups.md),
[beals-platform](2026-12-15-beals-platform-followups.md). This has the rest.

## To check by hand

- [x] **v0.4.0 is out**: its `Test` and `Release` runs on GitHub passed, the colour picker's change on Windows included.
- [x] **Restart Explorer on Windows** while an app watches for taskbar flashes: done in a VM on 2026-12-24, with the new hidden window (`hidden.rs`).
- [x] **The branch `windows-vm` is merged**, with the same commands as `gui`: `mise run vm`.

## The GUI tests (`mise run gui`)

- [x] **Every test was seen to fail for the right reason**, with the behaviour it covers taken out. Two passed without it and were fixed:
  `rule-editor` found the typed text in its own field instead of in the diagram, and `refused-map-key` didn't look for the key itself.
  Ctrl+S has two nets, asking for pending input and moving the focus: the tests only fail with both gone.
- [x] **Tests close the window** with a typed name, a refused map key and a colour code that wasn't entered (`close-*`). The gallery of
  `beals-gui` asks first: "Save and close", "Discard and close" or "Cancel". The question takes the focus, so what was typed counts as left
  by then: with `SaveMode::Each` it is saved before the user answers. `closed()` in the driver also fails if the app ended with an error.
- [ ] **On Wayland, an app panics when a window closes with a popup open** (a dropdown, a menu, a colour picker). Found by those tests, and
  it happens each time. It is in `gpui-fast-linux` 0.1.24, the newest: `drop_window` borrows the client's state, and hiding the popup
  borrows it again (`fast/composition/wayland.rs:181`). What is still to be saved then is lost. The gallery waits two frames after a click in its question;
  closing it with a popup open and nothing unsaved still panics. A fix is under review as
  longbridge/gpui-fast#307 (that repository takes no issues). Once a release has it: raise the version here, close with a popup open to see
  that it holds, and take out the wait in the gallery and the limit in the `beals-gui` README.
  - **The fix was tried on 2026-12-24 and holds**, as a local patch on 0.1.24: with a dropdown, a menu and a colour picker open, closing
    panics 15 of 15 times each without it and 0 of 7 with it. `mise run gui test` passes with it and without the wait. The result is a
    comment on #307, which was approved but not merged then. Only headless sway was tried, not KDE or GNOME.
  - [ ] **The rest waits, uncommitted, in the worktree `.claude/worktrees/gpui-popup-close`** (branch `gpui-popup-close`, no commits of
    its own, behind `main`): the gallery without the wait, and the drafts `tmp-dropdown`, `tmp-menu` and `tmp-picker` in
    `scripts/linux-gui/tests/`. They need real names and the comment with their rule. `mise run lint` and `mise run test` were not run there.
    First see that the release was made after #307 was merged.
  - [ ] **The `close-*` tests don't guard the wait.** Without the fix and the wait they mostly pass. `close-discards-colour` failed 4 times and
    `close-saves-colour` once in 6 runs of seven tests at once, then neither in 8 more such runs. The logs weren't kept, so the
    cause isn't known: this panic, or a flaky test. If one fails again, read `app.log` in its folder in `target/linux-gui/` before the next run.
- [ ] **CI doesn't run them.** They need Docker and take about a minute after the build.
- [x] **The lost click was the driver's**, not the debug build's. It made its mouse at the start but sent that only with the first move, so
  to the app the mouse was plugged in at that moment, and the press came before the app listened to it: the log of the protocol has the
  release only. Now the mouse is there from the start, and the pause of 0.15 s is gone. With the mouse there, none of over 500 clicks was
  lost, also without any time between press, release and a scroll. A real app can lose one only like this: the seat's first mouse
  appears and clicks within a frame or so.
- [ ] **The looks of tavo and PCPanel-rs have no icons and fonts in the container**, as those come from the apps' checkouts beside this one, which it
  doesn't see. So `widget-gallery` can't be judged by eye there, except in the plain look.
- [x] **An agent that hadn't seen the tool being made has used the skill**, and got by with it. It now also says that OCR misses white on black.
- Shortcuts: some places are points in the window, named at the top of each test, and move if the page changes. `NOTCH` was measured. Two test
  runs at once in one checkout overwrite each other's files. `run.sh one` works only from `run.sh test`.

## The colour picker of the kit

- [ ] A code for the colour that is set already (`#0f0` for `#00ff00`) counts as unsaved until the field is left. Harmless.
- [ ] If a setting's text was refused, the picker's code field shows that text too. Found by reading in a review, not tried.

## Loose ends

- [ ] **`mise` tasks set no limit on build jobs.** With 60 cores and 15 GB a full build ran out of memory once. By hand: `CARGO_BUILD_JOBS=6`.
- [x] **The upgrade notes for v0.4.0** have the widgets, the settings pages and the templates too.
- [ ] **The gallery's 100 pictures were not compared again** after the last merges and the colour picker's fix.
- [x] Cleaned up: the worktree `wayland-kde` and its branch, the Docker image `beals-gui-sway`, and the two merged dependabot branches on GitHub.
