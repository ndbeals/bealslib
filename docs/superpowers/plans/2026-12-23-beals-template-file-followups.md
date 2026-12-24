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
  `diff_and_update_agree_on_a_file_that_moves_to_an_earlier_template`,
  `a_file_that_moves_to_an_earlier_template_is_taken_over_in_the_same_update`, `a_skip_ends_once_no_other_template_owns_the_file`.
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
only through it. `execute` still reads the disk itself.

## Left open

- [ ] **With `only`, the other templates count as the lock has them.** `update b` and `diff --mine b` don't render `a`, so a file that `a`
  would let go of stays skipped by `b` until `a` is updated too. The update after that takes it over.
- [ ] **A skip stays while another template ships an identical file**, and is reported on every update: see "Don't apply v0.3.5's templates"
  in [2026-12-22-hk-templates-session-followups.md](2026-12-22-hk-templates-session-followups.md). `TemplateFile::skipped` keeps that
  order, so that this change left the reports as they were.
- [ ] **`diff --mine` values the variables as an update does**, each template seeing the new values of those before it. Before, each saw
  the stored ones. This differs only for a variable that two templates declare and one of them has no stored value for.
- [ ] **A plan now records `mise.toml` whenever it looks at the pin**, not only when it raises it. So `Plan::ensure_same_files` also refuses
  when that file changed between two plans and nothing else read it.
- [ ] **`TemplateFile` has no tests of its own.** Its rules are tested through `Engine`, as before.
