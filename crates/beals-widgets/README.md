# beals-widgets

Widgets for apps on [gpui-kit](https://gpui-kit.com) 1.1 (`gpui-fast`). They are built on the kit's unstyled layer, which has the
focus, keyboard and accessibility, and draw nothing of their own accord: every size and colour comes from a `Style` that the app sets once.

```rust
use beals_widgets::{Button, Kind, Style, set_style};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{App, hsla, linear_color_stop, linear_gradient, px};

/// After `gpui_kit::init`, and again when the app's theme changes.
fn apply(cx: &mut App) {
    let mut style = Style::plain(cx.theme());
    let mut primary = style.button.get(Kind::PRIMARY).clone();
    primary.shape.radius = px(9.);
    primary.rest.fill = Some(linear_gradient(
        145.,
        linear_color_stop(hsla(0.11, 1., 0.56, 1.), 0.),
        linear_color_stop(hsla(0.09, 0.9, 0.48, 1.), 1.),
    ));
    style.button = style.button.with(Kind::PRIMARY, primary);
    set_style(style, cx);
}

fn save() -> Button {
    Button::new("save").label("Save").kind(Kind::PRIMARY).on_click(|_, _, _| {})
}

/// Only this one differs.
fn small() -> Button {
    Button::new("small").label("Small").look(|look| look.shape.radius = px(2.))
}
```

| Widget | |
|---|---|
| `Button`, `Switch`, `Checkbox`, `Segmented`, `Slider` | controls. The app keeps the value and passes it back in |
| `Input`, `NumberField`, `TextArea` | text fields over the kit's states |
| `KeyRecorder` | shows a shortcut, and records another one |
| `Select`, `Menu`, `with_context_menu`, `Popover`, `tooltip` | what opens over the page. A list can be searched and have headings, icons, badges and a footer. `close_popover` closes one from its content, `close_popovers` all of the window |
| `ColourPicker` | with opacity and presets if wanted. Takes a `PendingInput` |
| `open_dialog`, `notice` | over the whole window. A dialog answers once |
| `Picker` | one or several of a long list, by searching it: apps, audio devices. For a popover or a page |
| `RuleEditor`, `Diagram` | a rule as nested groups of conditions, and as boxes that feed each other. They know no rule language: the app makes their parts from its rule and applies the edits. The editor takes a `PendingInput` |
| `SettingRow`, `Card`, `Banner`, `Tag`, `Spinner` | what a page is made of |
| `with_middle_scroll` | an area that scrolls, also by a middle click. Dialogs, lists and menus have it |
| `Dimmed` | a part that is faded as a whole: what is disabled in it isn't faded twice |

- `Button::content` holds any element in place of the icon and label.
- Each `Slider` needs a state of its own: the kit keeps the slider's place in it.
- A select, a menu and a colour picker close when Tab leaves them. A select or a colour picker that is disabled while it is open closes too.
- A key that is held on after its press did its work, such as the Enter that chose a row or confirmed a dialog, presses nothing where the focus goes next.
- An app that sets no style calls `init`, and the widgets follow the kit's theme.
- A `Kind` is a name, so an app adds its own: `const QUIET: Kind = Kind("quiet")`.
- Two whole styles are in `examples/looks/`. To see them and the plain one: `cargo run -p beals-widgets --example widget-gallery`
  (it takes the two apps' fonts from their checkouts beside this repo). With `-- --shots <folder>` it draws pictures
  instead, without opening a window: `<section>[-<state>]-<look>-<mode>.png`, where a section without a state is drawn
  desktop and `-narrow`, and the two apps' looks are dark only.
- Empty on macOS, like `beals-gui`. On Linux it needs `libfontconfig-dev` and
  `libxkbcommon-dev` to build (Debian's names).

**Recording keys.** While a `KeyRecorder` records, every key goes to it before the app's own shortcuts, so Ctrl+Z is recorded and undoes
nothing, also when it is held down. A modifier alone waits for a key. Escape, a click elsewhere, or going to another window
ends it without a change, and what had the focus gets it back. The app calls the keys as its files do:

```rust
use beals_widgets::KeyRecorder;
use gpui_kit::{Keystroke, SharedString};

/// Without a modifier it would take a letter from every text field.
fn shortcut(keys: &[SharedString], save: impl Fn(String) + 'static) -> KeyRecorder {
    KeyRecorder::new("shortcut")
        .name("Shortcut")
        .keys(keys.iter().cloned())
        .accepts(|key: &Keystroke| key.modifiers.modified())
        .on_record(move |key, _, _| {
            let ctrl = if key.modifiers.control { "Ctrl+" } else { "" };
            save(format!("{ctrl}{}", key.key.to_uppercase()));
        })
}
```

It only sees the keys that the window gets: not one that the system or another program takes, such as Win+L. With a button's
look in `RecorderLook::field` it is a "Record" button beside a text field, as in the gallery.

**Pending input.** A text in a `RuleEditor` can wait for Enter, and a colour is chosen at the end of a drag or of typing.
An app that saves meanwhile passes a `PendingInput` at each drawing (`.pending(&pending)`):

- `on_change` tells whether there is something now, to show it as unsaved.
- `finish` gives it to the widget's own handlers, which have run when it returns. A colour picker stays open, and a held drag goes on.
  It takes the window, or `None` if that has closed.
- `give_up` forgets it, and the widget shows the app's value again.

What is pending is also given when the widget isn't drawn any more, by a `RuleEditor` only with a `PendingInput`. So an app that cancels,
or removes the rule, calls `give_up` first. If the window closes, there is none left for the usual handlers:
`RuleEditor::on_edit_at_close` and `ColourPicker::on_pick_at_close` get it then.
