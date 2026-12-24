# What happens to one template file: follow-ups

Found on 2026-12-23 in an architecture review. `Engine::diff` and `plan_template` (`crates/beals/src/engine.rs`) each had the rules for a
template's file: skipped, owned by another template, given once, which merge. They had drifted. Fixed on 2026-12-24: both now ask
`TemplateFile` (`crates/beals/src/template_file.rs`). The tests are in `crates/beals/tests/diff.rs` and `engine.rs`. No built-in template
showed either bug.

## Bugs

- [x] **`update` drops a file that moves to an earlier template.** Templates `a` and `b` are applied in that order. If `b` stopped shipping a
  file in the version in which `a` started to, `a` was planned while the lock still said that `b` owned it, so `a` skipped it, and then `b`
  let it go. The skip stayed in the lock for good, so no template updated the file again. Now every template is rendered before the first is
  planned, and one that no longer ships a file lets go of it then. A skip lasts only while another template has the file, so a lock that
  already has such a skip is put right by the next update.
  `diff_and_update_agree_on_a_file_that_moves_to_an_earlier_template`, `a_skip_ends_once_no_other_template_owns_the_file`.
- [x] **A file that moves loses its last render.** The template that took it over had none, so a file the project had deleted was written
  again, and one that also changed in that version was left as it was while the lock took the new text as its base. That was so for a
  move to a later template before all this, and for a move to an earlier one after the fix above. Now the last render goes with the file,
  to either side: it is updated, merged, left deleted or left as given once, as it would be for the template that had it. A skip that
  outlived its owner has no render left; a file that is missing there stays deleted.
  `a_file_that_moves_to_another_template_is_updated_as_before`, `a_deleted_file_stays_deleted_when_it_moves_to_another_template`.
- [x] **A skip stays while another template ships an identical file**, and was reported on every update: "Don't apply v0.3.5's
  templates" in [2026-12-22-hk-templates-session-followups.md](2026-12-22-hk-templates-session-followups.md). Now the file is both
  templates', as it is when they ship the same text from the start. `a_skip_ends_once_the_templates_ship_the_same_file`.
- [x] **`diff --mine` shows a file that another template owns.** It looked only at what the lock said was skipped, so a file that a template
  newly ships and another one owns was shown as a difference until the next update. Now it goes through the templates as an update does.
  `diff_leaves_out_a_newly_shipped_file_that_another_template_owns`, and for two templates that newly ship the same one,
  `diff_shows_a_file_that_two_templates_newly_ship_only_for_the_one_that_will_own_it`.

## How it was done

`TemplateFile` takes the last render, the new one, the once rule and what the other templates have, and answers for both: `update` for an
update (leave, write, merge or skip, reading the project's file only if the answer needs it) and `difference` for `diff`. They differ on
purpose in the merge's base and in who wins, so they share the rules and not one result. `Kind` and `Text` moved to `merge`, so
`once.rs` no longer imports the engine.

What a plan read is now recorded by `ProjectFiles` (`crates/beals/src/project_files.rs`): planning reads and writes the project's files
only through it, and `Engine::open` is the one place that opens them, before it loads the lock. `execute` still reads the disk itself.

## Left open

- [ ] **With `only`, the other templates count as the lock has them.** `update b` and `diff --mine b` don't render `a`, so a file that `a`
  would let go of stays skipped by `b` until `a` is updated too. The update after that takes it over.
- [ ] **A template that drops a file no longer speaks for it in the same update.** If `b` drops a whole JSON file while `a` drops an
  array item that both listed, the item is now removed. Before, `b`'s last render kept it until `b`'s own turn, if `a` came first.
- [ ] **A moved file is merged against the render of the template that dropped it, whatever its kind.** What only the old template had is
  treated as in any update: TOML and JSON keys are reported and left, lines are never removed, and an item of a JSON array goes if the
  project did not edit it. Such an item stays if another template of the same update lists it, also one whose turn is yet to come
  (`a_json_file_that_two_templates_take_over_keeps_the_items_of_both`). If two templates split a TOML or lines file between them, each
  reports the other's half as "removed from the template, left in place".
- [ ] **The last render of a file is lost if the template that drops it is updated alone.** After `update c` the lock has no render of a
  file that `c` let go of. If the project deleted that file, a later update of the template that takes it over writes it again, and one
  that is still there is "left as it is" and not updated. Keeping the render needs a place in the lock, or a render of the templates that
  were not asked for.
- [ ] **`diff --mine` values the variables as an update does**, each template seeing the new values of those before it. Before, each saw
  the stored ones. This differs only for a variable that two templates declare and one of them has no stored value for.
- [ ] **A plan now records `mise.toml` whenever it looks at the pin**, not only when it raises it. So `Plan::ensure_same_files` also refuses
  when that file changed between two plans and nothing else read it.
- [ ] **`TemplateFile` has no tests of its own.** Its rules are tested through `Engine`, as before.
