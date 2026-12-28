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

## Templates

**Needed template**:
A template that another template asks for by name. It is applied along with the first one that asks, and once per project
however many ask.
_Avoid_: target, installable, dependency

**Claim**:
A template's sole right to write a file, or a key in a file that templates share. Another template that writes it is refused
and told which template to need instead. Claims bind templates, not the project, whose own edits are kept as ever.
_Avoid_: lock, exclusive file, reserved
