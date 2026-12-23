# beals-widgets: known issues

- **Nobody has compared the looks by eye.** The tests hold sizes and colours to the apps' numbers. `cargo run -p beals-widgets --example widget-gallery` shows both looks and the plain one,
  and marks what the owner has to judge: PCPanel-rs's checkbox and the shadow of its notices.
- Not compiled or run on Windows or macOS (there the crate is empty).
- PCPanel-rs's look has parts that the app doesn't: a checkbox (made up from its switch), keyboard focus on its buttons, lists and sliders, and an icon in a text field.
- A part that a look gives no size is drawn with none, and only the log says so ("can't render at a zero size"). An app that starts to use a new part looks at that part's fields in its style.
- PCPanel-rs's notice can't have its stronger shadow: gpui-kit 1.1 sets its own on every frame.
- The plain look in the gallery is the dark one only.
- Stays in the apps: what the migration notes list, and all that knows a device.

What the review of the button, switch, popover, select, menu and colour picker found and left as it is. No page of either app
needs it today, unless it says so.

## In both apps

- A list that grows past the search limit while it is open gets its search field at the next opening. Rows that change
  places while it is open leave the light on the place, not on the row.
- A grey or black from a preset or typed text keeps the hue that was there; the apps went back to red.
- A menu opened by the keyboard starts with its first row lit, so Enter twice chooses it. The kit lights none.

## tavo

- Its square theme (`"radius": 0` in a user's theme file) made switches square. Here they are always round.
- The kit's lists fade in for 150 ms. Here they are there at once.
- The kit's context menu also opens at a long press, and holds back the wheel behind it.
- A refused segment in a muted control isn't faded.
- A switch with a label doesn't get narrower than its label.
- A row's submenu has 3.5 before its chevron, not 7, and stays 8 from the window's edge, not 4.
- Its `Empty` asks a button whether it is primary: its callers give the size instead.

## PCPanel-rs

- `Popover::row`, a panel under a whole row that a chip at its end opens (its apps and device fields), has no
  counterpart. For the migration: the row as the trigger with `open` set by the app, which ignores the row's own
  opening.
- A popover opens when the button goes down, not when it comes up.
- A press on a disabled button isn't passed on: the disabled "Reset" of a built-in curve no longer folds the curve.
- A disabled icon button shows its tooltip. The app can leave it out, but then has to give a `name`.
- After a click the button has the focus, not the page, so Space and Enter press it again.

## Style::plain

- Its buttons are near the kit's but not the same: a disabled one is half as strong as a whole, and hover and pressed
  texts of links and ghosts don't change. To compare before alt-tab uses it.
