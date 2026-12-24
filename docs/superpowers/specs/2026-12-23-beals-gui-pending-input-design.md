# beals-gui: pending input

2026-12-23. Decided with the owner. The words are in the [glossary](../../../GLOSSARY.md). Code: `crates/beals-gui/src/settings/pending.rs`.

## Intent

Text, tags, map keys and the colour picker each had their own copy of the rules for what the user typed or picked and the form
doesn't have yet. Each rule was fixed one control at a time, and a refused map key or a colour being picked was lost while
`Form::save_and_wait` answered `Ok`. One module has the rules now, and a control only says how its input becomes a change.

## Decisions

1. **A refused map key holds up saving**, as a refused number or tag does: `Draft` doesn't save until it is fixed, `Each` saves the
   others and says so. That is one rule for every refused input. The form keeps it with its reason, and it comes back with its page.
2. **Pending input counts as unsaved**, in `Form::is_dirty` and in the save bar, so that an app that asks before it closes does ask.
3. **The way in is public.** One for text inputs, of one line or several: the app says how a text becomes a value or why it is
   refused, and the crate does the rest. One for any other control. The colour picker and `RuleEditor` of `beals-widgets` use the second.
4. The words are "pending input" and "refused input", also in the code.
5. **Ctrl+S still takes the focus away for a moment**, after it asked for pending input: an app's input that doesn't plug in writes only
   when it loses the focus. `save_and_wait` has no window, so it misses those, and the README says so.
6. **Adding, moving, renaming or removing an item keeps the refused input of the other items and entries**, at their new places, and that
   of the list or map itself, such as a new key. Only a removed item's goes. At first all of it was dropped. Now the form is told what
   happened to an item and knows where each one is (`form/identity.rs`), for the controls, the refused input, the pending input and
   the list's selection alike. After a reload it finds an item by its id, and one without an id only by its place.
7. **A colour being picked is pending input**, also a short code such as `#0f0` that is typed without Enter. In the kit's picker, which is
   the default, that is the code only: its sliders and palette write at once.

## The rules

- It is finished on Enter (not in several lines), when the input is left, before a save, before a change that moves or replaces what
  has inputs, and when the control goes: its page changed or its window closed. Another window in front finishes nothing.
  - But a held drag in the colour picker ends when its window is left, because its release never comes.
  - What a control through `SettingField::pending` calls gets no window, as that may have closed. The widgets of `beals-widgets` have a
    handler for it: `on_edit_at_close`, `on_pick_at_close`.
  - A save or a discard from right before the window closes counts first: "Save and close" has it, "Discard and close" doesn't.
- A reset or a discard gives it up. A reload leaves it alone, and so does a form that becomes read-only: the input of a new key and an open
  colour picker stay for as long as they have some.
- It takes the place of what was refused in its setting, which no longer holds up saving from then on.
- Another change of exactly its setting is newer, and replaces it: in a text input, and in the colour picker also a short code.
- What differs by control stays: a value is written while typing in `Draft`; a new entry's input is empty after it; a new key that was only
  typed and left doesn't choose its item.

## In the same work

- Root no longer tells the number in another user's private file that was put in place of the PID file (`beals-instance`). The lock file is
  as before, because refusing it would hide a daemon that runs.
- Two bugs of `beals diff` and `beals update` were found, and fixed after it: [follow-ups](../plans/2026-12-23-beals-template-file-followups.md).
