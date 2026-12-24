# Architecture review and fixes: report

2026-12-23 and 24. What changed after the architecture review, why, and what is left. Everything named here is on local `main`
(`2e3535e`) and not pushed, except the Windows work, which waits on the branch `hidden-window`.

## In short

- The review looked for places where the same rules were written more than once, as those are where fixes get forgotten. It found seven.
  Six are fixed and merged. The seventh is Windows code that nobody has compiled yet.
- On the way, bugs came up that users could meet. The worst: "Save and close" on a settings page said that all was saved when a map's
  key had been refused, or a colour was still being picked. `beals update` could stop updating a file for good.
- Each part was written by one AI model and reviewed by the other (Opus and Fable). The reviews found defects in five of the seven new
  branches that the tests had not caught. They were fixed before the merge.
- The full run on the final code passed: lint, the builds with single features, 1,861 tests (21 more are left out by default, because they
  need a real desktop or other opt-in) and the doc tests. It ran on Linux only.

## What you need to do

1. **Build the Windows branch.** On a Windows PC, on the branch `hidden-window` (`main` is merged into it):

   ```
   mise exec -- cargo nextest run -p beals-platform --all-features
   mise exec -- cargo clippy -p beals-platform --all-targets --all-features -- -D warnings
   ```

   If both pass, merge it. CI can do the same after a push of the branch.
2. **Run the test as root.** The code for root acting for a user was moved, and only this test runs it as real root. It needs sudo without a
   password and uses the test app's real config folder:

   ```
   BEALS_SUDO_TESTS=1 mise exec -- cargo nextest run -p beals-daemon --features test-daemon --run-ignored only live_root_daemon_acts_for_the_user
   ```
3. **Look at the settings pages once by eye**, in `cargo run -p beals-gui --example gallery --all-features`: typing, refusing, moving items, the
   colour picker, a rule editor. Nothing was tried in a real window.
4. **Before the next release:** `beals-config` has breaking changes, so the version has to say so. The
   [upgrade notes](2026-12-17-upgrade-notes.md) have them under "Past v0.3.16".

## What the apps will notice

| Where | Change |
|---|---|
| Colour picker | A short code such as `#0f0` is taken when the field is left or the panel closes. Until now only Enter took it |
| Colour picker, rule editor | Switching to another window no longer finishes what is half typed |
| Rule editor | An edit by keyboard no longer takes the focus away, so Tab goes on from there |
| Picker for several | Its checkboxes are no Tab stops any more |
| `beals-config` | `save` and `save_over` are replaced by `OpenFile`. An `on_problem` callback has to be `Sync`, also with `load` and `read_with` |
| `beals update`, `beals diff` | Files that move between templates are handled (below). The repeated "skipped" note for an identical file is gone |

No app uses `beals-gui`'s settings pages or `beals-config`'s saving yet, so changes there break nothing today.

## What changed and why

### 1. Pending input has one owner (`beals-gui`, `beals-widgets`)

**Why.** "Pending input" is what a user typed or picked that the form doesn't have yet. Text fields, tags, map keys and the colour picker each
had their own copy of the rules for it: when it is finished, what a reset does, what happens when the window closes. At least seven
earlier fixes had each mended one rule in one control.

**What.** `settings/pending.rs` has the rules once. A control only says how its text becomes a value. Apps can use it for their own controls:
`SettingField::text_input` and `text_area` for text, `pending` for anything else, `pending_widget` for the colour picker and the rule editor.
One table of tests runs every rule over every kind of control.

**Bugs fixed**
- A refused map key was lost, while `Form::save_and_wait` said that all was saved.
- A colour still being picked was missing from the save in the same way, with `SaveMode::Each`.
- A tag or key that was typed but not entered didn't count as unsaved, so an app didn't ask before closing.
- "Discard" right before the window closed was undone: the text was written after all.
- A colour typed while the form was read-only was shown, but never saved.
- A text waiting for Enter in a rule editor was lost when its window closed.

### 2. The form knows where each item is (`beals-gui`)

**Why.** Three places worked out for themselves where a list's item had gone after a move, a rename or a reload, and they disagreed when two
items had the same id. To be safe, any change to a list dropped everything in it that had been refused.

**What.** `settings/form/identity.rs` is told what happens to an item and answers where it is now, for everyone.

**Effect.** Adding, moving, renaming or removing an item keeps what was refused in the others. This lifts the limit that was accepted at first.

### 3. One place decides about a template's file (`beals`)

**Why.** `update` and `diff` each had the rules for skipped, owned, given-once and merged files. They had drifted.

**What.** `template_file.rs` has the rules, and `project_files.rs` records what a plan read, in the right order.

**Bugs fixed**
- A file that moved to an earlier template was skipped for good, so no template updated it any more. Locks that already have this are put right
  by the next update.
- A file that moved and changed in the same version didn't get the change.
- `diff --mine` showed files that another template owns.

### 4. The questions of apply and update (`beals`)

**Why.** `main.rs` had to know in which order to plan, ask, check and plan again, and no test ran that loop.

**What.** `flow.rs` goes from the arguments to a finished plan and asks through a small interface, which the terminal and a script for tests both
fill. Whole conversations are tested now. Where a variable's value comes from is worked out in one place.

**Bugs fixed**
- A value that an `update` form had hidden could replace other templates' values.
- `update --set` couldn't set one name in two templates that give it different types.

### 5. Root acting for a user (`beals-platform`)

**Why.** Security code was there twice, byte for byte the same and held together by a test. The rules beside it had drifted: one crate refused
another user's private file, the other read it.

**What.** `beals-platform/src/platform/acting_for_user.rs` has it once. The review compared every way of opening a file before and after: no rule is weaker.

**Bug fixed.** Root could tell the number in another user's private file that had been put in place of the PID file. The effect was very small.

### 6. Saving a settings file (`beals-config`)

**Why.** The loop that reads, merges, writes and tries again was there twice, because `save` took seven arguments but not the rules for merging.

**What.** `OpenFile` keeps the path and the rules and has the only loop. `FileStore` only puts the outcome into words.

**Bug fixed.** After a file with a bad setting was deleted, the form went on showing that problem.

### 7. The hidden window behind the Windows watches (`beals-platform`), not merged

**Why.** The watches for taskbar flashes and for session events both put together the same rules for stopping, panics and nested messages, and three
earlier fixes had to be made in both.

**What.** `hidden.rs` has them once, with six tests that don't need Explorer, and the flash watch's stop has its first test. A review of the unsafe
code found no problem, but **it has never been compiled for Windows.**

### Smaller

- The choice between the kit's widgets and `beals-widgets` is made in `parts.rs` only. 100 gallery pictures were identical before and after that
  change; they were not compared again after the last merge.
- `GLOSSARY.md` is new, with "pending input" and "refused input". `docs/agents/` tells the skills where issues and docs live, and four labels for
  triage were made on GitHub.

## What the reviews caught before the merge

| Branch | Defect in the new code |
|---|---|
| Template files | `update` brought back a file that the user had deleted, if it moved to another template |
| Template files | The fix for that lost an entry when a JSON file was split between two templates |
| Settings file | `OpenFile` couldn't change threads, which tavo's and PCPanel-rs's daemons would need |
| Settings file | A save made any missing folder. Both daemons refuse that on purpose, as the path may be mistyped |
| Items | After an app removed an item through `Form::clear`, half-typed text could go to the next one |
| Items | A map's entry that went and came back at once ignored typing |
| Widgets | Text of a cancelled rule editor could still be written, or go to another rule |
| Widgets | An app that saved while its window closed missed what was being typed |
| Pending input | Two widgets in one setting shared a place, so the first one's input was lost |

## Decisions

**Yours**
- A refused map key holds up saving. Pending input counts as unsaved. Both words are in the glossary.
- The way in for apps is public, for text inputs and for other controls.
- Ctrl+S still takes the focus away for a moment, for inputs of an app that don't take part.
- A colour being picked is pending input.
- The refactor fixed the bugs, without a patch before it. Then: fix everything that was found.

**Made for you; say so if you want one changed**
- Issues go to GitHub, with the default labels, and one glossary serves all crates.
- A save writes only what differs between the value as it was read and the new one. A value that an app migrates after reading has to be passed as
  new, or it isn't written. The old way could undo an edit by hand.
- A save makes a missing folder only if the app asks for it. The settings pages do.
- Root may still look at another user's private lock file. Refusing would hide a daemon that runs.
- A rule editor gives its waiting text when it goes only if the app passed a `PendingInput`.
- After an `update` of one template only, the others count as the lock has them.

## Known limits

- **A deleted file can come back** in one case: the template that gives it up is updated alone, and the one that takes it over later. To fix that,
  the lock has to keep more.
- **Lists whose items have no id:** after a reload an item is known only by its place, so pending or refused input can end up in another one.
- **`update --set` with two types:** if a number template reads `007` first, a text template gets `7`.
- **`apply`:** a value that was typed and then hidden can still be the first suggestion in the next template's form.
- **A form that becomes read-only** while something is typed: Enter in the colour picker gives the colour up, and an app's rule editor has to
  handle it itself. The docs say how.
- **Keyboard in the rule editor:** after removing the last row, or a row before a group, Tab starts from the top.
- **Not reviewed:** telemetry's pipeline and delivery, most of `beals-daemon` and `beals-ipc`, and the insides of most widgets. Telemetry has had many
  fixes and would be the next to look at. Older follow-ups that this work didn't touch are as they were.
- **Memory:** a full build with all 60 cores ran out of memory once and was killed. `CARGO_BUILD_JOBS=6` went through.

More detail: [pending input](../specs/2026-12-23-beals-gui-pending-input-design.md), [template files](2026-12-23-beals-template-file-followups.md),
[beals-gui](2026-12-22-beals-gui-followups.md), [beals-widgets](2026-12-23-beals-widgets-followups.md).

## Commits

`git log 80826d4..main --no-merges` has all of them; `819bee3`, `4ad7b3b` and `a7f796c` in there are from other work. In all, 113 files changed.
