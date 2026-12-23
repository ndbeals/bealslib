# beals-widgets W04: dialog

Final path: `docs/superpowers/plans/2026-12-23-beals-widgets-04-dialog.md` (spec and plan in one). Part of [beals-widgets](../specs/2026-12-23-beals-widgets-design.md). Needs W01, W02. All **[self]**. Limits as in W01; Linux only. Not compiled.

Start from tavo's `dialog.rs`: it has the hard parts, each with its reason in a comment. Its approach stays: the kit's dialog layer (overlay, centring, focus trap, Escape) around our own card.

```rust
pub struct DialogLook { pub card: Surface, pub scrim: Hsla, pub width: Pixels, pub title: Font, pub header: DialogHeader, pub footer: DialogFooter, pub cancel: Kind, pub confirm: Kind }
pub struct Dialog { pub title: SharedString, pub body: Body, pub left: Option<Body>, pub confirm: Option<Confirm>, pub cancel: Option<SharedString>, pub live: Option<Live>, pub enter_needs_focus: bool, pub width: Option<Pixels>, pub handle: DialogHandle }
pub fn open_dialog(dialog: Dialog, window: &mut Window, cx: &mut App) -> Task<bool>;
pub fn close_dialogs(window, cx);  pub fn dialog_is_open(window, cx) -> bool;  pub fn without_enter(field) -> Div;
```

What it must keep, each with a test (tavo's tests are the model):

- the answer comes once: confirm, cancel, Escape, a click outside, or `handle.close`
- closing an outer dialog first closes and answers those opened from it
- `live` is asked again at the confirm, so a stale button does nothing
- a confirm that keeps the dialog open takes the focus off the button, so a held Enter doesn't press again
- **Enter in a text field confirms only where that is wanted; with `enter_needs_focus` (destroying, writing flash) only the focused button does; Enter on a focused Cancel cancels**
- closing the window or `close_dialogs` answers `false`

PCPanel-rs's `dialog.rs` for its look and what it can do beyond this: add it as an option if it isn't there. Commit: `feat(beals-widgets): one dialog for both apps`.

## As built

- `Dialog` is a struct with `Dialog::new(title, body)`; `Confirm` has a `kind` and an `on_press` that can keep the dialog open. `look` changes one dialog: PCPanel-rs's confirm and prompt have a body 80 narrower than the card.
- The kit has one scrim, its theme's `overlay`: opening a dialog sets it to the look's.
- **A held Enter doesn't press again**: the dialog leaves out a key's repeats, besides taking the focus off the button.
- A confirm that opens another dialog no longer closes that one: dialogs are closed by their id.
- Enter in an open select inside a dialog picks there and doesn't confirm. Not tried with a menu.
- Left in the apps: the texts and the prompt of their `confirm` helpers, PCPanel-rs's `on_enter` and `on_dismiss` (await the answer instead) and its loading button. Its "Unsaved changes" and its introduction close on Enter, which the app's own comments say on purpose and which only stays on the page: `enter_closes`, also with a confirm.
- Only the body scrolls, without a scrollbar, as in tavo. PCPanel-rs's scrolled as a whole, with one.
