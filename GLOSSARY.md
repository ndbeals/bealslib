# bealslib

The words this repo uses for what its crates do, for people and agents. How something is built belongs in the crates' READMEs.

## Settings pages

**Pending input**:
What a user has typed or picked in a control that was neither taken nor refused yet: by the form, or by the app if the control
is a widget without a form. It counts as unsaved.
_Avoid_: typed text, half-typed, unfinished, unwritten, uncommitted

**Refused input**:
What a user has typed that can't be the setting's value, such as `abc` for a number or a map key that is already there. The form
keeps it with the reason, and it holds up saving until it is changed or given up.
_Avoid_: invalid text, bad value, rejected
