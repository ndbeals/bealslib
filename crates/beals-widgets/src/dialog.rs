//! Dialogs: the kit's dialog layer (overlay, centring, focus trap, Escape) around our own card.
//!
//! The card is in the kit surface's footer slot, with the surface itself bare: the other slots clip what they draw.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::mem;
use std::rc::Rc;
use std::task::{Poll, Waker};

use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::Enter;
use gpui_kit::component::{ActiveTheme, Theme, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Div, Edges, FocusHandle, Global, Hsla, InputEvent, InteractiveElement,
    IntoElement, KeyBinding, NoAction, ParentElement, Pixels, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Task, TestSupportExt, Window, div, px, transparent_black,
};

use crate::per_window::per_window;
use crate::popover::{self, close_others};
use crate::style::Drawn;
use crate::{Button, Font, Kind, Surface, style, with_middle_scroll};

#[derive(Clone, Debug, PartialEq)]
pub struct DialogLook {
    pub card: Surface,
    /// The kit has one overlay colour, its theme's: a dialog that opens sets it to this.
    pub scrim: Hsla,
    /// Where the dialog names none.
    pub width: Pixels,
    pub title: Font,
    pub header: DialogHeader,
    pub footer: DialogFooter,
    pub cancel: Kind,
    /// Where [`Confirm::kind`] names none.
    pub confirm: Kind,
}

/// The room around the title and around the body.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DialogHeader {
    pub title: Edges<Pixels>,
    pub body: Edges<Pixels>,
}

/// The row of buttons.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogFooter {
    pub padding: Edges<Pixels>,
    /// A hairline over it.
    pub line: Option<Hsla>,
    pub gap: Pixels,
    /// The confirm button's [`Button::size`].
    pub confirm_size: Kind,
}

/// Builds a part of a dialog; it runs again on every redraw, so state lives in entities made before.
pub type Body = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Asks what a dialog shows now.
pub type Live = Rc<dyn Fn(&mut App) -> DialogNow>;

type OnPress = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
type Change = Rc<dyn Fn(&mut DialogLook)>;

/// What may change while a dialog is open: asked on every redraw, and again at each confirm.
pub struct DialogNow {
    pub title: SharedString,
    /// The confirm button's label; `None` is no button.
    pub confirm: Option<SharedString>,
    pub enabled: bool,
    /// The confirm button stands alone, with no Cancel.
    pub alone: bool,
}

pub struct Confirm {
    pub label: SharedString,
    pub kind: Option<Kind>,
    /// Runs on each confirm in place of closing; `true` closes. After one that keeps the dialog open, the focus
    /// leaves the button, so a held Enter doesn't press it again.
    pub on_press: Option<OnPress>,
}

impl Confirm {
    #[must_use]
    pub fn new(label: impl Into<SharedString>) -> Self {
        Confirm {
            label: label.into(),
            kind: None,
            on_press: None,
        }
    }
}

/// What [`open_dialog`] shows.
pub struct Dialog {
    pub title: SharedString,
    pub body: Body,
    /// The footer's left side. What it holds doesn't close the dialog by itself.
    pub left: Option<Body>,
    /// Without one, Enter does nothing, unless it [closes](Dialog::enter_closes) the dialog.
    pub confirm: Option<Confirm>,
    /// The Cancel button's label; `None` is no button.
    pub cancel: Option<SharedString>,
    /// Replaces `title`, the confirm's label and whether Cancel is there.
    pub live: Option<Live>,
    /// Enter confirms only while the confirm button itself has the focus, for what shouldn't happen on a stray
    /// key: destroying something, writing flash.
    pub enter_needs_focus: bool,
    /// Enter closes the dialog, answering `false`, unless a button has the focus. For a question where doing nothing
    /// is the safe answer.
    pub enter_closes: bool,
    pub width: Option<Pixels>,
    /// Changes the look of this one only.
    pub look: Option<Change>,
    /// To close it from outside, and to tell whether it is still open.
    pub handle: DialogHandle,
}

impl Dialog {
    /// With Cancel alone.
    #[must_use]
    pub fn new<E: IntoElement>(
        title: impl Into<SharedString>,
        body: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        Dialog {
            title: title.into(),
            body: Rc::new(move |window, cx| body(window, cx).into_any_element()),
            left: None,
            confirm: None,
            cancel: Some("Cancel".into()),
            live: None,
            enter_needs_focus: false,
            enter_closes: false,
            width: None,
            look: None,
            handle: DialogHandle::default(),
        }
    }
}

/// The answer to one dialog, and who waits for it.
#[derive(Default)]
struct Reply {
    confirmed: Option<bool>,
    waker: Option<Waker>,
}

/// Whether this was the first answer, which is the one that counts.
fn answer(reply: &RefCell<Reply>, confirmed: bool) -> bool {
    let waker = {
        let mut reply = reply.borrow_mut();
        if reply.confirmed.is_some() {
            return false;
        }
        reply.confirmed = Some(confirmed);
        reply.waker.take()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
    true
}

struct Open {
    reply: Rc<RefCell<Reply>>,
    id: DialogId,
    /// The popovers that were open before it. Later ones are in it, or in a dialog that closes with it.
    popovers: popover::Opened,
}

/// One dialog, from outside: clone it before handing the [`Dialog`] to [`open_dialog`].
#[derive(Clone, Default)]
pub struct DialogHandle(Rc<RefCell<Option<Open>>>);

impl DialogHandle {
    /// Not yet answered, cancelled or closed.
    #[must_use]
    pub fn is_open(&self) -> bool {
        let open = self.0.borrow();
        open.as_ref()
            .is_some_and(|open| open.reply.borrow().confirmed.is_none())
    }

    /// Closes the dialog, which answers `false`; nothing once it has closed, so a late call never closes another
    /// one. Those opened after it close first, each answering `false`: they were opened from it.
    pub fn close(&self, window: &mut Window, cx: &mut App) {
        let open = opened(window, cx);
        open.retain(DialogHandle::is_open);
        let Some(at) = open.iter().position(|other| other.is(self)) else {
            return;
        };
        for dialog in open.split_off(at).iter().rev() {
            dialog.finish(false, window, cx);
        }
    }

    fn is(&self, other: &DialogHandle) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Whether it is open, and no other on top of it.
    fn is_newest(&self, window: &Window, cx: &mut App) -> bool {
        let newest = opened(window, cx).iter().rfind(|other| other.is_open());
        newest.is_some_and(|newest| newest.is(self))
    }

    /// The dialog to close, if this answer counted: whoever sends it is the one that closes.
    fn send(&self, confirmed: bool, window: &mut Window, cx: &mut App) -> Option<DialogId> {
        let open = self.0.borrow_mut().take()?;
        // The dialog is still there for a moment, and they could be used in it.
        close_others(&open.popovers, window, cx);
        answer(&open.reply, confirmed).then_some(open.id)
    }

    fn finish(&self, confirmed: bool, window: &mut Window, cx: &mut App) {
        if let Some(id) = self.send(confirmed, window, cx) {
            window.close_dialog_by_id(id, cx);
        }
    }
}

/// The dialogs of the window, the newest last.
fn opened<'a>(window: &Window, cx: &'a mut App) -> &'a mut Vec<DialogHandle> {
    per_window(window, cx)
}

/// The key context of what gets Enter as a key, whatever in it has the focus: no binding makes it an action, which
/// wouldn't say that the key is held.
pub(crate) const ENTER_AS_KEY: &str = "EnterAsKey";

/// Whether the binding for it is there.
struct EnterAsKey;

impl Global for EnterAsKey {}

pub(crate) fn bind_enter_as_key(cx: &mut App) {
    if !cx.has_global::<EnterAsKey>() {
        cx.set_global(EnterAsKey);
        // In all contexts below it too, so that it is the deepest one.
        let anywhere = format!("{ENTER_AS_KEY} || ({ENTER_AS_KEY} > (Input || !Input))");
        cx.bind_keys([KeyBinding::new("enter", NoAction, Some(&anywhere))]);
    }
}

/// What the kit's layer holds of an open dialog.
struct Shown {
    dialog: Dialog,
    reply: Rc<RefCell<Reply>>,
    /// Enter pressed the confirm, and wasn't let go of since.
    enter_is_down: Cell<bool>,
    /// Until an Enter is let go of or pressed in it: one that comes before may be held since before it opened.
    is_new: Cell<bool>,
    scroll: ScrollHandle,
}

/// Let go unanswered: the window closed, or something else closed the dialog.
impl Drop for Shown {
    fn drop(&mut self) {
        answer(&self.reply, false);
    }
}

impl Shown {
    /// A confirm, by the button or Enter: whether the dialog is to close.
    fn press(&self, window: &mut Window, cx: &mut App) -> bool {
        let dialog = &self.dialog;
        let stale = |live: &Live| {
            let now = live(cx);
            !now.enabled || now.confirm.is_none()
        };
        if !dialog.handle.is_open() || dialog.live.as_ref().is_some_and(stale) {
            return false;
        }
        let on_press = dialog.confirm.as_ref().and_then(|c| c.on_press.as_ref());
        on_press.is_none_or(|on_press| on_press(window, cx))
    }

    /// Enter reached the dialog itself. `true` makes the kit close the newest dialog.
    fn enter(&self, window: &mut Window, cx: &mut App) -> bool {
        let dialog = &self.dialog;
        if dialog.enter_closes {
            dialog.handle.finish(false, window, cx);
            return false;
        }
        if dialog.confirm.is_none() || dialog.enter_needs_focus {
            return false;
        }
        // A text field hands on every repeat of a held Enter, without saying that it is one.
        if self.enter_is_down.replace(true) || !self.press(window, cx) {
            return false;
        }
        if dialog.handle.is_newest(window, cx) {
            return dialog.handle.send(true, window, cx).is_some();
        }
        // The confirm opened another on top, which stays.
        dialog.handle.finish(true, window, cx);
        false
    }
}

/// Closes every dialog of the window, each answering `false`: what they belong to is going away.
pub fn close_dialogs(window: &mut Window, cx: &mut App) {
    for dialog in mem::take(opened(window, cx)).iter().rev() {
        dialog.send(false, window, cx);
    }
    window.close_all_dialogs(cx);
}

/// Whether a dialog is up.
pub fn dialog_is_open(window: &mut Window, cx: &mut App) -> bool {
    window.has_active_dialog(cx)
}

/// Holds a text field in a dialog's body whose Enter is not to confirm the dialog.
pub fn without_enter(field: impl IntoElement) -> Div {
    // The kit's dialog confirms on the Enter a field hands on, so that stops here.
    div().on_action(|_: &Enter, _, _| {}).child(field)
}

fn look_of(dialog: &Dialog, cx: &App) -> DialogLook {
    let mut look = style(cx).dialog.clone();
    if let Some(change) = &dialog.look {
        change(&mut look);
    }
    look
}

/// Opens a dialog that looks as [`Style::dialog`](crate::Style::dialog) says. A body taller than the window
/// scrolls.
///
/// Resolves once: `true` on the confirm button or Enter; `false` on Cancel, Escape, a click outside,
/// [`close_dialogs`], the window closing, or the dialog being closed any other way.
pub fn open_dialog(dialog: Dialog, window: &mut Window, cx: &mut App) -> Task<bool> {
    let scrim = look_of(&dialog, cx).scrim;
    if cx.theme().overlay != scrim {
        Theme::update(cx, |theme| theme.overlay = scrim);
    }
    let handle = dialog.handle.clone();
    let reply = Rc::new(RefCell::new(Reply::default()));
    let shown = Rc::new(Shown {
        dialog,
        reply: reply.clone(),
        enter_is_down: Cell::new(false),
        is_new: Cell::new(true),
        scroll: ScrollHandle::new(),
    });
    bind_enter_as_key(cx);
    // Where the focus goes from a confirm button that stays.
    let rest = cx.focus_handle();
    let held = rest.clone();
    let id = window.open_dialog(cx, move |kit, window, cx| {
        let look = look_of(&shown.dialog, cx);
        let width = shown.dialog.width.unwrap_or(look.width);
        let card = card(&shown, &rest, &look, window, cx);
        let (ok, cancel) = (shown.clone(), shown.dialog.handle.clone());
        kit.width(width)
            .centered()
            .close_button(false)
            .p_0()
            .gap_0()
            .min_h_0()
            .bg(transparent_black())
            .border_0()
            // The card has the look's.
            .shadow(Vec::new())
            .on_ok(move |_, window, cx| ok.enter(window, cx))
            // `false`: it is closed here, by its id.
            .on_cancel(move |_, window, cx| {
                cancel.finish(false, window, cx);
                false
            })
            .footer(card)
    });
    *handle.0.borrow_mut() = Some(Open {
        reply: reply.clone(),
        id,
        popovers: popover::opened(window, cx).clone(),
    });
    let open = opened(window, cx);
    open.retain(DialogHandle::is_open);
    open.push(handle);
    // The kit moves the focus to the first button once the dialog draws, unless something inside has it: Enter
    // right after opening must not land on a button. A caller may focus a field after.
    held.focus(window, cx);
    window.spawn(cx, async move |_| {
        poll_fn(|task| {
            let mut reply = reply.borrow_mut();
            match reply.confirmed {
                Some(confirmed) => Poll::Ready(confirmed),
                None => {
                    reply.waker = Some(task.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    })
}

fn pad<E: Styled>(element: E, room: &Edges<Pixels>) -> E {
    element
        .pt(room.top)
        .pr(room.right)
        .pb(room.bottom)
        .pl(room.left)
}

fn card(
    shown: &Rc<Shown>,
    rest: &FocusHandle,
    look: &DialogLook,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    // Its release goes elsewhere then.
    if !rest.contains_focused(window, cx) || !window.is_window_active() {
        shown.enter_is_down.set(false);
    }
    let (first, let_go) = (shown.clone(), shown.clone());
    let dialog = &shown.dialog;
    let content = (dialog.body)(window, cx);
    let left = dialog.left.as_ref().map(|left| left(window, cx));
    let now = dialog.live.as_ref().map(|live| live(cx));
    let title = now.as_ref().map_or(&dialog.title, |now| &now.title).clone();
    let alone = now.as_ref().is_some_and(|now| now.alone);

    let cancel = dialog.cancel.clone().filter(|_| !alone).map(|label| {
        let handle = dialog.handle.clone();
        Button::new("dialog-cancel")
            .label(label)
            .kind(look.cancel)
            .on_click(move |_, window, cx| handle.finish(false, window, cx))
    });
    let confirm = dialog.confirm.as_ref().and_then(|confirm| {
        let (label, enabled) = match &now {
            None => (confirm.label.clone(), true),
            Some(now) => (now.confirm.clone()?, now.enabled),
        };
        let (shown, rest) = (shown.clone(), rest.clone());
        let button = Button::new("dialog-confirm")
            .label(label)
            .kind(confirm.kind.unwrap_or(look.confirm))
            .size(look.footer.confirm_size)
            .disabled(!enabled)
            .on_click(move |_, window, cx| {
                let handle = &shown.dialog.handle;
                if shown.press(window, cx) {
                    handle.finish(true, window, cx);
                } else if handle.is_newest(window, cx) {
                    window.focus(&rest, cx);
                }
            });
        Some(button)
    });
    let footer = (left.is_some() || cancel.is_some() || confirm.is_some()).then(|| {
        let row = || div().flex().items_center().gap(look.footer.gap);
        pad(row(), &look.footer.padding)
            .justify_between()
            .when_some(look.footer.line, |footer, line| {
                footer.border_t_1().border_color(line)
            })
            .child(row().children(left))
            // Not centred: buttons with and without a border are as high as each other.
            .child(row().items_stretch().children(cancel).children(confirm))
    });

    // Room for the title, the footer and the margins.
    let body_limit = (window.viewport_size().height - px(160.)).max(px(0.));
    // The ids of all open dialogs are in one place.
    let body = div().id(("dialog-body", Rc::as_ptr(shown) as usize));
    let body = with_middle_scroll(body.max_h(body_limit), &shown.scroll, window, cx);
    div()
        .id("dialog-card")
        .test_support()
        .role(Role::Group)
        .aria_label(title.clone())
        .track_focus(rest)
        .w_full()
        .flex()
        .flex_col()
        .draw_surface(&look.card)
        .when(shown.is_new.get(), |card| card.key_context(ENTER_AS_KEY))
        .capture_key_down(move |event, window, cx| {
            if event.keystroke.key != "enter" || !first.is_new.get() {
                return;
            }
            if !event.is_held {
                // A press of its own: once more, now that the bindings take it. At once, as its release may be next.
                first.is_new.set(false);
                window.refresh();
                window.dispatch_event(event.clone().to_platform_input(), cx);
            }
            window.prevent_default();
            cx.stop_propagation();
        })
        // A held Enter is not another press: the dialog leaves it alone.
        .on_key_down(|event, window, _| {
            if event.is_held && event.keystroke.key == "enter" {
                window.prevent_default();
            }
        })
        .capture_key_up(move |event, window, _| {
            if event.keystroke.key == "enter" {
                let_go.enter_is_down.set(false);
                if let_go.is_new.replace(false) {
                    window.refresh();
                }
            }
        })
        .child(
            pad(div(), &look.header.title)
                .draw_font(&look.title)
                .child(title),
        )
        .child(pad(body, &look.header.body).child(content))
        .children(footer)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui_kit::component::ActiveTheme;
    use gpui_kit::component::input::{Input, InputState};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AnyWindowHandle, App, AppContext, Empty, InputEvent, KeyDownEvent, KeyUpEvent, Keystroke,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, PlatformInput, Point,
        TestAppContext, Window, div, point, px, red,
    };

    use super::{
        Confirm, Dialog, DialogNow, close_dialogs, dialog_is_open, open_dialog, without_enter,
    };
    use crate::{Style, set_style};

    type Answers = Rc<RefCell<Vec<bool>>>;

    fn window(cx: &mut TestAppContext) -> AnyWindowHandle {
        let opened = Rc::new(RefCell::new(None));
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            let mut style = Style::plain(cx.theme());
            style.dialog.scrim = red();
            set_style(style, cx);
            let task = gpui_kit::open_window(Default::default(), cx, |_, cx| cx.new(|_| Empty));
            let opened = opened.clone();
            cx.spawn(async move |_| *opened.borrow_mut() = task.await.ok())
                .detach();
        });
        cx.run_until_parked();
        let window = opened.take().expect("the window opened").0;
        update(window, cx, |window, _| window.activate_window());
        window
    }

    fn update<R>(
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> R {
        let result = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx)
        });
        cx.run_until_parked();
        result.expect("the window is open")
    }

    fn show(window: AnyWindowHandle, dialog: Dialog, cx: &mut TestAppContext) -> Answers {
        let answers = Answers::default();
        let to = answers.clone();
        update(window, cx, |window, cx| {
            let task = open_dialog(dialog, window, cx);
            cx.spawn(async move |_| {
                let answer = task.await;
                to.borrow_mut().push(answer);
            })
            .detach();
        });
        answers
    }

    fn ask() -> Dialog {
        let mut dialog = Dialog::new("Delete?", |_, _| div());
        dialog.confirm = Some(Confirm::new("Delete"));
        dialog
    }

    fn press(window: AnyWindowHandle, keys: &[&str], cx: &mut TestAppContext) {
        for key in keys {
            update(window, cx, |window, cx| window.press(key, cx));
        }
    }

    /// Without drawing a frame first.
    fn click_at(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let moved = MouseMoveEvent {
            position,
            ..Default::default()
        };
        window.dispatch_event(moved.to_platform_input(), cx);
        let down = MouseDownEvent {
            position,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(down.to_platform_input(), cx);
        let up = MouseUpEvent {
            position,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(up.to_platform_input(), cx);
    }

    fn up(window: AnyWindowHandle, cx: &mut TestAppContext) -> bool {
        update(window, cx, dialog_is_open)
    }

    #[gpui_kit::test]
    fn the_answer_comes_once(cx: &mut TestAppContext) {
        let window = window(cx);

        let answers = show(window, ask(), cx);
        assert_eq!(cx.read(|cx| cx.theme().overlay), red());
        update(window, cx, |window, cx| window.click("dialog-confirm", cx));
        assert_eq!(*answers.borrow(), [true]);
        assert!(!up(window, cx));

        let answers = show(window, ask(), cx);
        update(window, cx, |window, cx| window.click("dialog-cancel", cx));
        assert_eq!(*answers.borrow(), [false]);

        let answers = show(window, ask(), cx);
        press(window, &["escape"], cx);
        assert_eq!(*answers.borrow(), [false]);
        assert!(!up(window, cx));

        let answers = show(window, ask(), cx);
        // Below the title bar's height, where a press doesn't dismiss.
        update(window, cx, |window, cx| {
            click_at(point(px(5.), px(100.)), window, cx);
        });
        assert_eq!(*answers.borrow(), [false]);
        assert!(!up(window, cx));

        let dialog = ask();
        let handle = dialog.handle.clone();
        let answers = show(window, dialog, cx);
        assert!(handle.is_open());
        update(window, cx, |window, cx| handle.close(window, cx));
        assert!(!handle.is_open() && !up(window, cx));
        assert_eq!(*answers.borrow(), [false]);

        // Twice before the next frame: one answer, and the dialog beneath stays.
        let beneath = show(window, Dialog::new("Beneath", |_, _| div()), cx);
        let answers = show(window, ask(), cx);
        update(window, cx, |window, cx| {
            let enter = Keystroke::parse("enter").unwrap();
            window.dispatch_keystroke(enter.clone(), cx);
            window.dispatch_keystroke(enter, cx);
        });
        assert_eq!(*answers.borrow(), [true]);
        assert!(beneath.borrow().is_empty() && up(window, cx));
    }

    #[gpui_kit::test]
    fn closing_a_dialog_closes_those_opened_from_it(cx: &mut TestAppContext) {
        let window = window(cx);
        let under = ask();
        let handle = under.handle.clone();
        let under = show(window, under, cx);
        let over = show(window, ask(), cx);
        update(window, cx, |window, cx| handle.close(window, cx));
        assert_eq!(
            (under.borrow().clone(), over.borrow().clone()),
            (vec![false], vec![false])
        );
        assert!(!up(window, cx));

        // A late close of one that is gone takes nothing opened since.
        let since = show(window, ask(), cx);
        update(window, cx, |window, cx| handle.close(window, cx));
        assert!(since.borrow().is_empty() && up(window, cx));
    }

    #[gpui_kit::test]
    fn a_stale_button_does_nothing(cx: &mut TestAppContext) {
        let window = window(cx);
        let ready = Rc::new(Cell::new(true));
        let mut dialog = ask();
        let asked = ready.clone();
        dialog.live = Some(Rc::new(move |_| DialogNow {
            title: "Live".into(),
            confirm: Some("Go".into()),
            enabled: asked.get(),
            alone: false,
        }));
        let answers = show(window, dialog, cx);
        update(window, cx, |window, cx| {
            let button = window.find("dialog-confirm").bounds().center();
            // It still looks enabled.
            ready.set(false);
            click_at(button, window, cx);
            window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
        });
        assert!(answers.borrow().is_empty() && up(window, cx));
    }

    #[gpui_kit::test]
    fn a_confirm_that_stays_takes_one_press_of_a_held_enter(cx: &mut TestAppContext) {
        let window = window(cx);
        for enter_needs_focus in [true, false] {
            let pressed = Rc::new(Cell::new(0));
            let count = pressed.clone();
            let mut dialog = ask();
            dialog.enter_needs_focus = enter_needs_focus;
            dialog.confirm = Some(Confirm {
                on_press: Some(Rc::new(move |_, _| {
                    count.set(count.get() + 1);
                    false
                })),
                ..Confirm::new("Save")
            });
            let answers = show(window, dialog, cx);
            press(window, &["tab", "tab", "enter"], cx);
            for _ in 0..3 {
                update(window, cx, |window, cx| {
                    let held = KeyDownEvent {
                        keystroke: Keystroke::parse("enter").unwrap(),
                        is_held: true,
                        prefer_character_input: false,
                    };
                    window.dispatch_event(held.to_platform_input(), cx);
                });
            }
            assert_eq!(pressed.get(), 1, "{enter_needs_focus}");
            assert!(answers.borrow().is_empty() && up(window, cx));
            update(window, cx, close_dialogs);
        }
    }

    #[gpui_kit::test]
    fn a_held_enter_in_a_field_is_one_press(cx: &mut TestAppContext) {
        let window = window(cx);
        let input = update(window, cx, |window, cx| {
            cx.new(|cx| InputState::new(window, cx))
        });
        let (field, pressed) = (input.clone(), Rc::new(Cell::new(0)));
        let count = pressed.clone();
        let mut dialog = Dialog::new("Name", move |_, _| div().child(Input::new(&field)));
        dialog.confirm = Some(Confirm {
            on_press: Some(Rc::new(move |_, _| {
                count.set(count.get() + 1);
                false
            })),
            ..Confirm::new("Save")
        });
        show(window, dialog, cx);
        update(window, cx, |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
        let enter = |is_held, cx: &mut TestAppContext| {
            update(window, cx, |window, cx| {
                let down = KeyDownEvent {
                    keystroke: Keystroke::parse("enter").unwrap(),
                    is_held,
                    prefer_character_input: false,
                };
                window.dispatch_event(down.to_platform_input(), cx);
            });
        };
        let up = |cx: &mut TestAppContext| {
            update(window, cx, |window, cx| {
                let keystroke = Keystroke::parse("enter").unwrap();
                window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
            });
        };
        enter(false, cx);
        for _ in 0..3 {
            enter(true, cx);
        }
        assert_eq!(pressed.get(), 1);
        up(cx);
        enter(false, cx);
        assert_eq!(pressed.get(), 2);
        // Another dialog got its release.
        let over = ask();
        let handle = over.handle.clone();
        show(window, over, cx);
        up(cx);
        update(window, cx, |window, cx| handle.close(window, cx));
        update(window, cx, |window, cx| {
            input.update(cx, |input, cx| input.focus(window, cx));
        });
        enter(false, cx);
        assert_eq!(pressed.get(), 3);
    }

    #[gpui_kit::test]
    fn an_enter_held_since_before_it_opened_does_nothing(cx: &mut TestAppContext) {
        let window = window(cx);
        for on in ["field", "confirm", "card"] {
            let input = update(window, cx, |window, cx| {
                cx.new(|cx| InputState::new(window, cx))
            });
            let field = input.clone();
            let mut dialog = Dialog::new("Name", move |_, _| div().child(Input::new(&field)));
            dialog.confirm = Some(Confirm::new("Delete"));
            let answers = show(window, dialog, cx);
            match on {
                "field" => update(window, cx, |window, cx| {
                    input.update(cx, |input, cx| input.focus(window, cx));
                }),
                "confirm" => press(window, &["tab", "tab", "tab"], cx),
                _ => {}
            }
            let keystroke = Keystroke::parse("enter").unwrap();
            let down = |is_held| KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            };
            let up = KeyUpEvent {
                keystroke: keystroke.clone(),
            };
            let send = |event: PlatformInput, cx: &mut TestAppContext| {
                update(window, cx, |window, cx| {
                    window.dispatch_event(event, cx);
                });
            };
            for _ in 0..3 {
                send(down(true).to_platform_input(), cx);
            }
            assert!(answers.borrow().is_empty(), "held, on the {on}");
            send(up.clone().to_platform_input(), cx);
            assert!(answers.borrow().is_empty(), "let go, on the {on}");
            // A press of its own.
            send(down(false).to_platform_input(), cx);
            send(up.to_platform_input(), cx);
            assert_eq!(*answers.borrow(), [true], "pressed, on the {on}");
        }
    }

    #[gpui_kit::test]
    fn enter_confirms_only_where_wanted(cx: &mut TestAppContext) {
        let window = window(cx);
        // Whether Enter in the field is held back, `enter_needs_focus`, and whether it confirms.
        for (held_back, enter_needs_focus, confirms) in [
            (false, false, true),
            (true, false, false),
            (false, true, false),
        ] {
            let input = update(window, cx, |window, cx| {
                cx.new(|cx| InputState::new(window, cx))
            });
            let field = input.clone();
            let mut dialog = Dialog::new("Name", move |_, _| match held_back {
                true => without_enter(Input::new(&field)),
                false => div().child(Input::new(&field)),
            });
            dialog.confirm = Some(Confirm::new("Create"));
            dialog.enter_needs_focus = enter_needs_focus;
            let answers = show(window, dialog, cx);
            update(window, cx, |window, cx| {
                input.update(cx, |input, cx| input.focus(window, cx));
            });
            press(window, &["enter"], cx);
            assert_eq!(
                *answers.borrow() == [true],
                confirms,
                "{held_back} {enter_needs_focus}"
            );
            assert_eq!(up(window, cx), !confirms);
            update(window, cx, close_dialogs);
        }

        // With nothing focused, the same as from a field.
        let mut dialog = ask();
        dialog.enter_needs_focus = true;
        let answers = show(window, dialog, cx);
        press(window, &["enter"], cx);
        assert!(answers.borrow().is_empty());
        // On the confirm button.
        press(window, &["tab", "tab", "enter"], cx);
        assert_eq!(*answers.borrow(), [true]);

        let answers = show(window, ask(), cx);
        press(window, &["tab", "enter"], cx);
        assert_eq!(*answers.borrow(), [false], "on Cancel");
    }

    #[gpui_kit::test]
    fn enter_can_close_without_confirming(cx: &mut TestAppContext) {
        let window = window(cx);
        let ask = || {
            let mut dialog = ask();
            dialog.enter_closes = true;
            dialog
        };
        let answers = show(window, ask(), cx);
        press(window, &["enter"], cx);
        assert_eq!(*answers.borrow(), [false]);
        assert!(!up(window, cx));
        // The confirm button still confirms.
        let answers = show(window, ask(), cx);
        press(window, &["tab", "tab", "enter"], cx);
        assert_eq!(*answers.borrow(), [true]);
    }

    #[gpui_kit::test]
    fn closing_everything_answers_false(cx: &mut TestAppContext) {
        let window = window(cx);
        let under = show(window, ask(), cx);
        let over = show(window, ask(), cx);
        update(window, cx, close_dialogs);
        assert_eq!(
            (under.borrow().clone(), over.borrow().clone()),
            (vec![false], vec![false])
        );
        assert!(!up(window, cx));

        // The window goes.
        let answers = show(window, ask(), cx);
        update(window, cx, |window, _| window.remove_window());
        assert_eq!(*answers.borrow(), [false]);
    }

    #[gpui_kit::test]
    fn a_dialog_that_a_confirm_opens_gets_the_keys(cx: &mut TestAppContext) {
        let window = window(cx);
        let mut under = ask();
        under.confirm = Some(Confirm {
            on_press: Some(Rc::new(|window, cx| {
                open_dialog(ask(), window, cx).detach();
                false
            })),
            ..Confirm::new("Save")
        });
        let under = show(window, under, cx);
        update(window, cx, |window, cx| window.click("dialog-confirm", cx));
        press(window, &["escape"], cx);
        assert!(under.borrow().is_empty() && up(window, cx));
        press(window, &["escape"], cx);
        assert_eq!(*under.borrow(), [false]);
    }
}
