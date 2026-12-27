# The screens of `beals apply`: design

2026-12-27. Status: implemented. Replaces the form's screen and keys in
[template variables](2026-12-16-beals-template-vars-tui-design.md); the resolver there still holds.

## Why

Each template had a form of its own that was gone after Enter. The owner could not see which template a form was for, go back
to an answer, or confirm before files were written, and there was hardly any colour. A review found more: answers lost to
errors after the last form, values carried over from another template without a word, a picker that changed its value when
passed.

## The run

Choosing templates (only without a list), the project's name (only if the lock has none), a form for each template with
variables, a review. `flow::apply` walks these steps and can go back; every screen shows them all with the current one.

- **Going back keeps what was typed**, valid or not. A form is worked out again whenever the user comes to it: what they
  typed there stays, the rest follows the earlier answers.
- **A value that is not the default says where it is from**: another template, `--set`, the project, or the user.
- **What only `apply` uses is never shared** between templates: `rust` makes the crate `app-foo` of the program `foo`, so
  `release` must not build `foo`.
- **The review** has the settings that are not the default, the files, the notes, and what is in the way of writing, found by
  carrying the plan out in memory. An error there can be fixed by going back, or outside and then `r`.
- **Only `y` writes**, never Enter, so one press too many can't. `-n` shows the same review and ends with Enter.

## Look

Each colour has a sign or word beside it: `!` red needs a value, `*` yellow changed, `<` cyan from elsewhere, `✓` green done.
A variable whose `when` is false stays in the list with what it needs. The keys at the bottom are in order of importance;
those that don't fit are left out. Under 60 columns or 14 rows there is one pane.

## Keys of the form

Enter next, and after the last variable the next step. Esc back, on the first step quit after a question. Ctrl-C quit. Up,
Down and Tab move. Space, Left and Right change a choice. Ctrl-N accepts the rest of the template. Ctrl-R default, Ctrl-U
and Ctrl-W delete to the start and a word.
