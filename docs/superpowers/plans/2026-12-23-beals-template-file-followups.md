# What happens to one template file: follow-ups

Found on 2026-12-23 in an architecture review. `Engine::diff` and `plan_template` (`crates/beals/src/engine.rs`) each have the rules for a
template's file: skipped, owned by another template, given once, which merge. They have drifted. The tests are in
`crates/beals/tests/diff.rs`, ignored until this is fixed. No built-in template shows either bug today.

## Bugs

- [ ] **`update` drops a file that moves to an earlier template.** Templates `a` and `b` are applied in that order. If `b` stops shipping a file in
  the version in which `a` starts to, `a` is planned while the lock still says that `b` owns it, so `a` skips it, and then `b` lets it go. By
  reading, the skip stays in the lock for good, so no template updates the file again.
  `diff_and_update_agree_on_a_file_that_moves_to_an_earlier_template`.
- [ ] **`diff --mine` shows a file that another template owns.** It looks only at what the lock says was skipped, so a file that a template
  newly ships and another one owns is shown as a difference until the next update.
  `diff_leaves_out_a_newly_shipped_file_that_another_template_owns`, and for two templates that newly ship the same one,
  `diff_shows_a_file_that_two_templates_newly_ship_only_for_the_one_that_will_own_it`.

## How

One place that decides, from the last render, the new one, the project's text, the once rule and what the other templates own, whether to
leave, write, merge or skip. `diff` and `update` differ on purpose in the merge's base and in who wins, so they share the decision and not one
result. The lint exception on `plan_template` says that splitting "would only pass the same locals around": true of cutting up the loop, not
of this.
