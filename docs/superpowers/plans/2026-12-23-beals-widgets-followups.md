# beals-widgets: known issues

- **Nobody has compared the looks by eye.** The tests hold sizes and colours to the apps' numbers. `cargo run -p beals-widgets --example widget-gallery` shows both looks and the plain one,
  and marks what the owner has to judge: PCPanel-rs's checkbox and the shadow of its notices.
- Not compiled or run on Windows or macOS (there the crate is empty).
- PCPanel-rs's look has parts that the app doesn't: a checkbox (made up from its switch), keyboard focus on its buttons, lists and sliders, and an icon in a text field.
- A part that a look gives no size is drawn with none, and only the log says so ("can't render at a zero size"). An app that starts to use a new part looks at that part's fields in its style.
- PCPanel-rs's notice can't have its stronger shadow: gpui-kit 1.1 sets its own on every frame.
- `Picker`, `RuleEditor` and `Diagram` are used by no app yet. They come from PCPanel-rs's app picker and alt-tab's two rule editors, by reading.
  In `Diagram` a box's menu needs the mouse, and the app has to handle the arrow keys. A text area of the kit doesn't scroll by a middle click.
- Stays in the apps: what the migration notes list, and all that knows a device.

## KeyRecorder

- Only tried on Linux, in tests and in sway. On Windows to see by hand: Win+D and Alt+Tab while it records (it ends without a change, as
  the window is left), and a key with AltGr or a dead key.
- It gives one key with its modifiers. No sequences such as Ctrl+K Ctrl+S, and no left or right modifier: GPUI doesn't tell them apart.
- PCPanel-rs's field shows a focus ring when it is reached by keyboard, which the app's can't be.

## Picker, RuleEditor and Diagram

Added last, with fewer tests than the rest and without a review by anyone else.

- Done: the checkboxes of a `Picker` for several are no Tab stops any more, and a click on one is a click on its row.
- Done: `RuleEditor` leaves the focus where it is after an edit by keyboard. A press that gives it to nothing, or leaves it in a text
  field, still gives it to the editor, so that undo works. Left: if what had it goes with the edit, as at removing the last row,
  or a row before a group, the next Tab starts from the top.
- An edit after a typed text has the place that its part had before that text. If the text changes how the rule is split, it can
  mean another part: the app has to check (see the [migration notes](2026-12-22-beals-gui-migration.md)).
- Done: an app that calls `PendingInput::finish` from an Enter handler around the `RuleEditor` gets that text once.
- A refused text belongs to a place: if a part above it is removed, it can stay at the place, over the next part, if both had the same text.
- `Diagram`: the wheel over it never scrolls the page. The zoom is a step for each 200 px of wheel, so a fast wheel jumps to an
  end. A drag that leaves the diagram stops moving it. Nothing resets the zoom or centres it.
- `Picker` draws every row. The texts of `RuleEditor`, and `Picker`'s "2 selected", are English only.
- Not tried: the diagram's right-click menu (neither in a test nor by hand), an item's image in a `Picker`, any of the three in a
  popover or with a screen reader, and by hand the zoom and the PCPanel-rs and plain looks (only seen in pictures).

## In a real window

The gallery was driven in sway in a container, with a scripted pointer, keys and screenshots. `mise run gui` does that now
(`scripts/linux-gui/`, and the skill `linux-gui`), with tests that click by text.

What the review of the button, switch, popover, select, menu and colour picker found and left as it is. No page of either app
needs it today, unless it says so.

## In both apps

- A list that grows past the search limit while it is open gets its search field at the next opening. Rows that change
  places while it is open leave the light on the place, not on the row.
- A grey or black from a preset or typed text keeps the hue that was there; the apps went back to red.
- A menu opened by the keyboard starts with its first row lit, so Enter twice chooses it. The kit lights none.

- A picked colour that the app turns down, by passing the one before again, stays in the open panel: that one can as well be a late
  one.
- Shift+Tab onto a disabled field goes forward if a key arrives in another window at that very moment: the direction is one for the
  whole app.
- A held Escape can still close several things in a row.
- An app's `cx.intercept_keystrokes` can see one press of Enter or Space twice: `press.rs` sends it again where a press may still be held.
- Turning the wheel under a resting pointer lights no row of a picker or select until the mouse moves.
- A slider's focus without rings is a pale edge.
- A kit call that closes a dialog (`window.close_dialog`) leaves a list in it open until the dialog is gone. The dialog's own ways of
  closing don't.
- A dialog's `handle` is for one opening: a clone of it given to a second dialog while the first is open closes the wrong one.
- The scrim is one for the window. A dialog over another with a scrim of its own leaves it behind when it closes.
- A tag that opens a popover and can be removed opens it at Enter on its x. Nothing has both.

## tavo

- The kit's lists fade in for 150 ms. Here they are there at once.
- The kit's context menu also opens at a long press, and holds back the wheel behind it.
- A refused segment in a muted control isn't faded.
- A switch with a label doesn't get narrower than its label.
- A row's submenu stays 8 from the window's edge, not 4.
- Its `Empty` asks a button whether it is primary: its callers give the size instead.

## PCPanel-rs

- The app sets a line height of 1.3 for its whole window, and has to go on doing so: the look has none of its own. The gallery and
  the tests set it as the app does.
- The app's `confirm` and `prompt_text` are 80 narrower inside than their dialog. That isn't in the look, as its other
  dialogs aren't: `narrow_dialog` in the example's look does it for the text. In the app the buttons are narrower too, and end
  42 short of the right edge: a flaw to mend there.
- A popover opens when the button goes down, not when it comes up.
- A press on a disabled button isn't passed on: the disabled "Reset" of a built-in curve no longer folds the curve.
- A disabled icon button shows its tooltip. The app can leave it out, but then has to give a `name`.
- After a click the button has the focus, not the page, so Space and Enter press it again.

## Style::plain

`tests/looks/plain.rs` paints it beside gpui-kit's own widgets: buttons, switches, checkboxes, text fields, tags, segments
and open selects, menus and popovers, in light and dark, two font sizes and square corners. It sees boxes, not
the colours of texts and icons, nor shadows: those were only read in the kit's code. Known to differ:

- A button that is on and disabled looks on. The kit's looks disabled.
- The value's segment doesn't slide to its new place, and a wholly disabled control fades as one: the kit has only
  disabled tabs.
- Its number field has no buttons to step, and a `SettingRow`'s label can take more than three fifths of the row.
  alt-tab uses both through the kit's settings page (`../alt-tab/crates/alt-tab-ui/src/settings/options.rs:99,255`).
- The colour picker is another widget than the kit's; only its parts have the kit's sizes.
- Banners don't have a bolder title or their icon at the first line, a notice's action is a link and not a button, and a
  dialog opens in the middle, not near the top. alt-tab has none of these.
- alt-tab is on gpui-kit 0.12. This is the look of 1.1.
