//! Pending input: what the user typed or picked that the form has neither taken nor refused yet. Here is when it counts as
//! finished, and what a save, a reset, a change of a list and a control that goes do with it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use beals_config::{KeyPath, Presence, Value};
use gpui_kit::base::input::InputBaseState;
use gpui_kit::component::input::{InputEvent, InputModeKind, InputState, TextareaState};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, Focusable, Subscription, WeakEntity, Window,
};

use super::form::Anchor;
use super::{Form, FormEvent, SettingField};

/// Asks every control for its pending input.
pub(super) struct FinishPending;

impl EventEmitter<FinishPending> for Form {}

/// Does `change` once the form has what is pending. For one that moves or replaces what has inputs: a click on a button is
/// no blur for them, and a text that is written later would go to what is in their place then.
pub(super) fn after_pending(
    form: &Entity<Form>,
    cx: &mut App,
    change: impl FnOnce(&mut App) + 'static,
) {
    form.update(cx, |_, cx| cx.emit(FinishPending));
    // Behind the event, and what the controls do on it.
    cx.defer(change);
}

/// Whether a control has pending input. The form counts it as unsaved for as long as this is kept.
#[derive(Clone)]
pub struct Pending {
    form: WeakEntity<Form>,
    held: Rc<Held>,
}

/// What the form knows of a control's pending input.
pub(super) struct Held {
    /// Where the setting that it is for was first drawn. Not the form itself, which an app's control would keep alive.
    path: KeyPath,
    /// The innermost item that the setting is in.
    item: Option<Rc<Anchor>>,
    pub is_pending: Cell<bool>,
}

impl Held {
    /// Where its setting is now: an item that it is in can have moved since its control was first drawn. `None` if
    /// that item is gone.
    fn now(&self) -> Option<KeyPath> {
        match &self.item {
            Some(item) => item.moved(&self.path),
            None => Some(self.path.clone()),
        }
    }

    /// Where it counts as unsaved.
    pub fn at(&self) -> KeyPath {
        self.now().unwrap_or_else(|| self.path.clone())
    }
}

impl Pending {
    fn new(field: &SettingField, cx: &mut App) -> Pending {
        let held = Rc::new(Held {
            path: field.item().path.clone(),
            item: field.inside.last().cloned(),
            is_pending: Cell::new(false),
        });
        let known: Weak<Held> = Rc::downgrade(&held);
        field.form().update(cx, |form, _| form.hold(known));
        Pending {
            form: field.form().downgrade(),
            held,
        }
    }

    /// To be told whenever it begins, and when the form has it or it is given up.
    pub fn set(&self, is_pending: bool, cx: &mut App) {
        if self.held.is_pending.replace(is_pending) != is_pending {
            // It takes the place of what was refused here, which no longer holds up saving.
            let refused = self.held.now().filter(|_| is_pending);
            // The save bar shows it. Without the form there is nothing to tell.
            let _ = self.form.update(cx, |form, cx| {
                cx.notify();
                if let Some(at) = refused {
                    form.take_back(&at, cx);
                }
            });
        }
    }

    #[must_use]
    pub fn is_set(&self) -> bool {
        self.held.is_pending.get()
    }
}

/// What is still to be done for a control that is gone. A save or a discard from right before, such as at "Save and close",
/// has yet to reach the controls then, so this waits for its turn behind it.
struct Last {
    /// To finish the input, and to give it up.
    calls: RefCell<Option<(LastCall, LastCall)>>,
    _events: [Subscription; 2],
}

type LastCall = Box<dyn FnOnce(&mut App)>;

impl Last {
    /// Made with the control: a subscription hears nothing from before it.
    fn new(field: &SettingField, cx: &mut App) -> Rc<Last> {
        Rc::new_cyclic(|last: &Weak<Last>| {
            let (saves, restores, own) = (last.clone(), last.clone(), field.clone());
            let events = [
                cx.subscribe(field.form(), move |_, _: &FinishPending, cx| {
                    if let Some(last) = saves.upgrade() {
                        last.finish(cx);
                    }
                }),
                cx.subscribe(field.form(), move |_, event: &FormEvent, cx| {
                    if let FormEvent::Restored(at) = event
                        && let Some(last) = restores.upgrade()
                        && own.is_in(at)
                        && let Some((_, give_up)) = last.calls.take()
                    {
                        give_up(cx);
                    }
                }),
            ];
            Last {
                calls: RefCell::new(None),
                _events: events,
            }
        })
    }

    /// The control goes: its page changed, or its window closed.
    fn leave(
        self: &Rc<Self>,
        finish: impl FnOnce(&mut App) + 'static,
        give_up: impl FnOnce(&mut App) + 'static,
        cx: &mut App,
    ) {
        self.calls
            .replace(Some((Box::new(finish), Box::new(give_up))));
        let last = self.clone();
        cx.defer(move |cx| last.finish(cx));
    }

    fn finish(&self, cx: &mut App) {
        let calls = self.calls.take();
        if let Some((finish, _)) = calls {
            finish(cx);
        }
    }
}

/// Takes a text: gives it to the form, or says why not. With whether it was Enter.
type Take = Rc<dyn Fn(&str, bool, &mut App) -> Result<(), String>>;
type Show = Box<dyn Fn(&App) -> String>;

/// A text input's state, for as long as its control is drawn.
pub(super) struct TextInput<M: InputModeKind> {
    /// What a refused text belongs to.
    field: SettingField,
    pub input: Entity<InputBaseState<M>>,
    /// The input's text: the input may be gone when it is written.
    pub text: String,
    pending: Pending,
    last: Rc<Last>,
    take: Take,
    /// What it shows when nothing is typed or refused.
    show: Show,
    /// Whether it shows the setting's value, and not a text to add or a name.
    is_value: bool,
    placeholder: &'static str,
    pub subscriptions: Vec<Subscription>,
}

impl<M: InputModeKind> TextInput<M> {
    /// For the setting's value. `read` gives `None` for "not set".
    pub fn of_value(
        field: &SettingField,
        input: Entity<InputBaseState<M>>,
        read: impl Fn(&str) -> Result<Option<Value>, String> + 'static,
        show: impl Fn(Option<&Value>) -> String + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own = field.clone();
        let take = move |text: &str, _: bool, cx: &mut App| {
            let value = read(text)?;
            // The form's own value again would be a needless save.
            if value != own.value(cx) {
                match value {
                    Some(value) => own.set(value, cx),
                    None => own.clear(cx),
                }
            }
            Ok(())
        };
        let own = field.clone();
        let show = move |cx: &App| show(own.value(cx).as_ref());
        let mut new = TextInput::new(
            field,
            input,
            Rc::new(take),
            Box::new(show),
            true,
            window,
            cx,
        );
        let item = field.item();
        let placeholder = match item.presence {
            Presence::Optional => "Not set",
            _ => item.hints.placeholder.unwrap_or_default(),
        };
        new.set_placeholder(placeholder, window, cx);
        new
    }

    /// For a text that is taken on Enter and when the input is left, such as a new entry or a name. The input shows what
    /// `show` gives again after it.
    pub fn of_entry(
        field: &SettingField,
        input: Entity<InputBaseState<M>>,
        take: impl Fn(&str, bool, &mut App) -> Result<(), String> + 'static,
        show: impl Fn(&App) -> String + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (take, show) = (Rc::new(take), Box::new(show));
        TextInput::new(field, input, take, show, false, window, cx)
    }

    fn new(
        field: &SettingField,
        input: Entity<InputBaseState<M>>,
        take: Take,
        show: Show,
        is_value: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = field.form().clone();
        let subscriptions = vec![
            cx.subscribe_in(&input, window, Self::on_input),
            cx.subscribe_in(&form, window, Self::follow),
            cx.subscribe_in(&form, window, |this, _, _: &FinishPending, window, cx| {
                if this.pending.is_set() {
                    this.finish(false, window, cx);
                }
            }),
            // A dropped input has no blur.
            cx.on_release(|this: &mut Self, cx| {
                if this.pending.is_set() {
                    let (field, pending) = (this.field.clone(), this.pending.clone());
                    let (take, text) = (this.take.clone(), std::mem::take(&mut this.text));
                    let finish = move |cx: &mut App| {
                        write(&field, &pending, &take, &text, false, cx);
                    };
                    this.last.leave(finish, |_| {}, cx);
                }
            }),
        ];
        let mut new = TextInput {
            pending: Pending::new(field, cx),
            last: Last::new(field, cx),
            field: field.clone(),
            input,
            text: String::new(),
            take,
            show,
            is_value,
            placeholder: "",
            subscriptions,
        };
        new.refresh(window, cx);
        new
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_set()
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            self.input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx);
            });
        }
    }

    fn on_input(
        &mut self,
        input: &Entity<InputBaseState<M>>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.text = input.read(cx).value().to_string();
                if self.is_value && self.field.writes_at_once(cx) {
                    self.write(false, cx);
                    return;
                }
                // What the form has again is none, unless a refused text has to go.
                let is_pending = self.text != (self.show)(cx) || self.field.refused(cx).is_some();
                self.pending.set(is_pending, cx);
            }
            // In a multiline, Enter is a line break.
            // A refused text isn't pending, but may be taken by now.
            InputEvent::PressEnter { .. }
                if !M::MULTI_LINE
                    && (self.pending.is_set() || self.field.refused(cx).is_some()) =>
            {
                self.finish(true, window, cx);
            }
            // Another app coming to the front blurs too, but the input keeps the focus then: what is typed isn't
            // done yet.
            InputEvent::Blur if self.input.focus_handle(cx).is_focused(window) => {}
            InputEvent::Blur if self.pending.is_set() => self.finish(false, window, cx),
            // Untouched: the form may have changed meanwhile.
            InputEvent::Blur => self.refresh(window, cx),
            _ => {}
        }
    }

    /// Keeps up with the form. Never writes to it, or the two would go round.
    fn follow(
        &mut self,
        _: &Entity<Form>,
        event: &FormEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_pending = self.pending.is_set();
        // Whether even a focused input is overwritten.
        let is_forced = match event {
            FormEvent::Restored(at) if self.field.is_in(at) => true,
            // With a text for the same value that isn't written yet, it is another control's: the newer one counts.
            FormEvent::Edited(at) if self.field.is_in(at) && self.is_value => {
                is_pending && self.field.path().as_ref() == Some(at)
            }
            // A refused text may have gone with the change, and then it mustn't look as if it was still kept.
            FormEvent::Edited(at) if self.field.is_in(at) => !is_pending,
            FormEvent::Reloaded(_) => false,
            _ => return,
        };
        // An input that was just left is only told with the next frame, and has its text until then.
        if is_forced || !is_pending && !self.input.focus_handle(cx).is_focused(window) {
            self.refresh(window, cx);
        }
    }

    /// Shows the refused text, or else what the form has. What is pending is given up.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let refused = self.field.refused(cx).and_then(|problem| problem.text);
        let text = refused.unwrap_or_else(|| (self.show)(cx));
        self.replace(text, window, cx);
        self.pending.set(false, cx);
    }

    fn replace(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.text = text;
        // Setting the same text would only move the cursor.
        if self.input.read(cx).value().as_str() != self.text {
            let text = self.text.clone();
            self.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    /// As if `text` was typed and entered.
    pub fn enter(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.replace(text, window, cx);
        self.finish(true, window, cx);
    }

    fn finish(&mut self, is_entered: bool, window: &mut Window, cx: &mut Context<Self>) {
        // A value stays as it was typed until the input is left.
        if self.write(is_entered, cx) && !self.is_value {
            self.refresh(window, cx);
        }
    }

    fn write(&self, is_entered: bool, cx: &mut App) -> bool {
        let (field, pending) = (&self.field, &self.pending);
        write(field, pending, &self.take, &self.text, is_entered, cx)
    }
}

/// Whether the text was taken, and not refused.
fn write(
    field: &SettingField,
    pending: &Pending,
    take: &Take,
    text: &str,
    is_entered: bool,
    cx: &mut App,
) -> bool {
    // The form takes nothing then, so the text stays pending.
    if field.read_only(cx) {
        return false;
    }
    pending.set(false, cx);
    match take(text, is_entered, cx) {
        Ok(()) => {
            field.take_back(cx);
            true
        }
        Err(message) => {
            field.refuse(text.to_owned(), message, cx);
            false
        }
    }
}

/// A control that isn't a text input, and has pending input.
struct PendingControl {
    own: Own,
    last: Rc<Last>,
    _subscriptions: [Subscription; 3],
}

/// What outlives the control for a moment.
#[derive(Clone)]
struct Own {
    field: SettingField,
    pending: Pending,
    finish: Rc<dyn Fn(&mut App)>,
    give_up: Rc<dyn Fn(&mut App)>,
}

impl Own {
    fn finish(&self, cx: &mut App) {
        // A read-only form takes nothing, so it stays pending.
        if self.pending.is_set() && !self.field.read_only(cx) {
            self.pending.set(false, cx);
            (self.finish)(cx);
        }
    }

    fn give_up(&self, cx: &mut App) {
        self.pending.set(false, cx);
        (self.give_up)(cx);
    }
}

/// For an app's own controls. The crate's own do all of this by themselves.
impl SettingField {
    /// The state of a text input for this setting, to draw with any widget for it. What is typed is pending input: it is
    /// written while typing or when the user is done ([`SettingField::writes_at_once`]), before a save, and when the page
    /// changes or the window closes. A reset or a discard gives it up.
    ///
    /// `read` makes the value of a text, `None` for "not set", or says why it is none: the text is then kept as a refused
    /// one. `show` is the text of a value. Both are kept from the first drawing on.
    ///
    /// `part` tells it apart from others in the same setting's control, as with [`SettingField::id`]: two with the same one
    /// would be one input.
    pub fn text_input(
        &self,
        part: &'static str,
        read: impl Fn(&str) -> Result<Option<Value>, String> + 'static,
        show: impl Fn(Option<&Value>) -> String + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<InputState> {
        let state = window.use_keyed_state(self.state_id(part), cx, |window, cx| {
            let input = cx.new(|cx| InputState::new(window, cx));
            TextInput::of_value(self, input, read, show, window, cx)
        });
        state.read(cx).input.clone()
    }

    /// [`SettingField::text_input`] with several lines, where Enter is a line break.
    pub fn text_area(
        &self,
        part: &'static str,
        read: impl Fn(&str) -> Result<Option<Value>, String> + 'static,
        show: impl Fn(Option<&Value>) -> String + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<TextareaState> {
        let state = window.use_keyed_state(self.state_id(part), cx, |window, cx| {
            let input = cx.new(|cx| TextareaState::new(window, cx).rows(4));
            TextInput::of_value(self, input, read, show, window, cx)
        });
        state.read(cx).input.clone()
    }

    /// For any other control that has input which the form doesn't know yet. It says so with [`Pending::set`].
    ///
    /// `finish` is to write it at once, not later, with [`SettingField::set`] or [`SettingField::refuse`]. It is called
    /// before a save and before a change that moves the setting, and when the control goes. Its window may have closed by
    /// then, so it gets none. `give_up` is to forget it, and is called at a reset or a discard, also if nothing is pending.
    ///
    /// `part` tells it apart from others in the same setting's control, as with [`SettingField::id`]: two with the same one
    /// would share their state, and what the first has would be lost.
    pub fn pending(
        &self,
        part: &'static str,
        finish: impl Fn(&mut App) + 'static,
        give_up: impl Fn(&mut App) + 'static,
        window: &mut Window,
        cx: &mut App,
    ) -> Pending {
        let state = window.use_keyed_state(self.state_id(part), cx, |_, cx| {
            let subscriptions = [
                cx.subscribe(
                    self.form(),
                    |this: &mut PendingControl, _, _: &FinishPending, cx| this.own.finish(cx),
                ),
                cx.subscribe(self.form(), |this: &mut PendingControl, _, event, cx| {
                    if let FormEvent::Restored(at) = event
                        && this.own.field.is_in(at)
                    {
                        this.own.give_up(cx);
                    }
                }),
                cx.on_release(|this: &mut PendingControl, cx| {
                    let (finishes, gives_up) = (this.own.clone(), this.own.clone());
                    let give_up = move |cx: &mut App| gives_up.give_up(cx);
                    this.last.leave(move |cx| finishes.finish(cx), give_up, cx);
                }),
            ];
            PendingControl {
                own: Own {
                    field: self.clone(),
                    pending: Pending::new(self, cx),
                    finish: Rc::new(|_| {}),
                    give_up: Rc::new(|_| {}),
                },
                last: Last::new(self, cx),
                _subscriptions: subscriptions,
            }
        });
        state.update(cx, |state, _| {
            (state.own.finish, state.own.give_up) = (Rc::new(finish), Rc::new(give_up));
            state.own.pending.clone()
        })
    }

    /// [`SettingField::pending`] for a widget of `beals-widgets` that takes a [`PendingInput`](beals_widgets::PendingInput),
    /// such as its `RuleEditor`. Each widget in the setting's control needs a `part` of its own. If the window closes, the
    /// widget's handler for that writes: `on_edit_at_close` or `on_pick_at_close`.
    ///
    /// A widget that gives something at Enter does so in a read-only form too, which takes nothing. Its handler asks
    /// [`SettingField::read_only`] first and then calls `give_up`, so that the widget shows the form's value again.
    #[cfg(feature = "widgets")]
    pub fn pending_widget(
        &self,
        part: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) -> beals_widgets::PendingInput {
        let widget = beals_widgets::PendingInput::default();
        let (finish, give_up) = (widget.clone(), widget.clone());
        let handle = window.window_handle();
        let finish = move |cx: &mut App| {
            let finished = handle.update(cx, |_, window, cx| finish.finish(Some(window), cx));
            if finished.is_err() {
                // The window closed.
                finish.finish(None, cx);
            }
        };
        let give_up = move |cx: &mut App| give_up.give_up(cx);
        let pending = self.pending(part, finish, give_up, window, cx);
        widget.on_change(move |is, cx| pending.set(is, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use beals_config::{Field, FileType, Labels, Presence, Shape, Value};
    use gpui_kit::component::button::Button;
    use gpui_kit::component::color_picker::ColorPickerState;
    use gpui_kit::component::input::{Input, InputEvent, InputState};
    use gpui_kit::test::{TestEventExt, TestWindowExt};
    use gpui_kit::{
        App, AppContext, ElementId, Entity, IntoElement, MouseButton, ParentElement, Subscription,
        TestAppContext, Window, div,
    };

    use crate::settings::controls::choice;
    use crate::settings::testing::{Memory, Page, both, field, map, open_store, table};
    use crate::settings::values::{at, put};
    use crate::settings::{Controls, Form, Preset, SaveMode, SettingField, SettingsView, key_path};

    /// A control that can have pending input.
    #[derive(Debug)]
    struct Kind {
        label: &'static str,
        path: &'static str,
        text: &'static str,
        /// What the setting is with `text`.
        value: fn() -> Value,
        /// A text that is refused.
        bad: Option<&'static str>,
        /// Whether a draft has it while it is typed.
        is_value: bool,
    }

    const KINDS: &[Kind] = &[
        Kind {
            label: "Nick",
            path: "nick",
            text: "you",
            value: || str("you"),
            bad: None,
            is_value: true,
        },
        Kind {
            label: "Count",
            path: "count",
            text: "7",
            value: || Value::Int(7),
            bad: Some("abc"),
            is_value: true,
        },
        Kind {
            label: "Notes",
            path: "notes",
            text: "new",
            value: || str("new"),
            bad: None,
            is_value: true,
        },
        Kind {
            label: "Add to Numbers",
            path: "numbers",
            text: "7",
            value: || Value::List(vec![Value::Int(1), Value::Int(7)]),
            bad: Some("abc"),
            is_value: false,
        },
        Kind {
            label: "Add to Flags",
            path: "flags",
            text: "two",
            value: || entries(&["one", "two"], Value::Bool(false)),
            bad: Some("No good"),
            is_value: false,
        },
        Kind {
            label: "Add to Rules",
            path: "rules",
            text: "two",
            value: || entries(&["one", "two"], rule()),
            bad: Some("one"),
            is_value: false,
        },
        // The name of the one that is there.
        Kind {
            label: "Name",
            path: "rules",
            text: "two",
            value: || entries(&["two"], rule()),
            bad: Some("No good"),
            is_value: false,
        },
        Kind {
            label: "Code",
            path: "code",
            text: "ab",
            value: || str("AB"),
            bad: Some("abc"),
            is_value: true,
        },
        Kind {
            label: PICKED,
            path: "picked",
            text: "red",
            value: || str("red"),
            bad: Some("bad"),
            is_value: false,
        },
        #[cfg(feature = "widgets")]
        Kind {
            label: RULE,
            path: "rule",
            text: "c > d",
            value: || str("c > d"),
            bad: None,
            is_value: false,
        },
        Kind {
            label: TINT,
            path: "tint",
            text: "#0f0",
            value: || str("#00ff00"),
            bad: None,
            is_value: false,
        },
    ];

    /// The one that isn't an input.
    const PICKED: &str = "Picked";
    /// A text of a `RuleEditor`.
    const RULE: &str = "Rule";
    /// The colour picker's field.
    const TINT: &str = "Tint";

    fn str(text: &str) -> Value {
        Value::Str(text.to_owned())
    }

    fn entries(keys: &[&str], value: Value) -> Value {
        let entries = keys.iter().map(|&key| (key.to_owned(), value.clone()));
        Value::Table(entries.collect())
    }

    fn rule() -> Value {
        Value::Table(vec![("limit".to_owned(), Value::Int(0))])
    }

    /// The setting at `path`, which isn't at its default, and one more.
    fn store(path: &str) -> Memory {
        let limit = field("limit", i64::shape(), Presence::Default(Value::Int(0)));
        let none = || Value::Table(Vec::new());
        let fields = [
            ("nick", String::shape(), str(""), str("me")),
            ("count", i64::shape(), Value::Int(0), Value::Int(5)),
            ("notes", String::shape(), str(""), str("old")),
            (
                "numbers",
                Vec::<i64>::shape(),
                Value::List(Vec::new()),
                Value::List(vec![Value::Int(1)]),
            ),
            (
                "flags",
                map(Shape::Bool),
                none(),
                entries(&["one"], Value::Bool(false)),
            ),
            (
                "rules",
                map(table(vec![limit])),
                none(),
                entries(&["one"], rule()),
            ),
            ("code", String::shape(), str(""), str("X")),
            ("picked", String::shape(), str(""), str("blue")),
            ("rule", String::shape(), str(""), str("a > b")),
            ("tint", String::shape(), str(""), str("#ff0000")),
            ("other", i64::shape(), Value::Int(0), Value::Int(0)),
        ];
        let (mut shape, mut values) = (Vec::new(), Vec::new());
        let is_wanted = |name: &str| name == path || name == "other";
        for (name, of, default, value) in fields.into_iter().filter(|field| is_wanted(field.0)) {
            let custom = match name {
                "notes" => Some("multiline"),
                "tint" => Some("colour"),
                _ => None,
            };
            shape.push(Field {
                labels: Labels {
                    custom,
                    ..Labels::default()
                },
                ..field(name, of, Presence::Default(default))
            });
            values.push((name.to_owned(), value));
        }
        Memory::of(Value::Table(values), table(shape))
    }

    /// An app's input: two letters at most, in capitals.
    fn code(field: &SettingField, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let read = |text: &str| match text.len() {
            0..=2 => Ok(Some(str(&text.to_uppercase()))),
            _ => Err("two letters at most".to_owned()),
        };
        let show = |value: Option<&Value>| match value {
            Some(Value::Str(text)) => text.clone(),
            _ => String::new(),
        };
        Input::new(&field.text_input("code", read, show, window, cx)).aria_label("Code")
    }

    /// An app's control that isn't an input: a click picks `next`, and the form isn't told what.
    fn picked(
        field: &SettingField,
        next: &Rc<RefCell<String>>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        let held: Entity<Option<String>> =
            window.use_keyed_state(field.id("held"), cx, |_, _| None);
        let (own, finished, given_up) = (field.clone(), held.clone(), held.clone());
        let pending = field.pending(
            "pick",
            move |cx| match finished.update(cx, |held, _| held.take()) {
                Some(text) if text == "bad" => own.refuse(text, "no such one".to_owned(), cx),
                Some(text) => own.set(Value::Str(text), cx),
                None => {}
            },
            move |cx| given_up.update(cx, |held, _| *held = None),
            window,
            cx,
        );
        let next = next.clone();
        Button::new("pick").label("Pick").on_click(move |_, _, cx| {
            let text = next.borrow().clone();
            held.update(cx, |held, _| *held = Some(text));
            pending.set(true, cx);
        })
    }

    /// An app's rule that is only a text.
    #[cfg(feature = "widgets")]
    fn rule_editor(
        field: &SettingField,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        use beals_widgets::{RuleEdit, RuleEditor, RuleGroup, RuleItem, RuleJoin};
        let rule = RuleGroup {
            join: RuleJoin::All,
            fixed: true,
            items: vec![RuleItem::Text {
                text: field.read::<String>(cx).map(Into::into),
                problem: None,
            }],
        };
        let (own, last) = (field.clone(), field.clone());
        let write = |field: &SettingField, edit, cx: &mut App| {
            if let RuleEdit::Text(text) = edit {
                field.write(&text.to_string(), cx);
            }
        };
        RuleEditor::new(field.id("editor"), rule, [], move |_, edit, _, cx| {
            write(&own, edit, cx);
        })
        .on_edit_at_close(move |_, edit, cx| write(&last, edit, cx))
        .pending(&field.pending_widget("editor", window, cx))
    }

    /// A page with one kind on it.
    struct Case {
        kind: &'static Kind,
        page: Page,
        view: Entity<SettingsView>,
        /// Whether the form has the text while it is typed.
        is_at_once: bool,
        name: String,
        next: Rc<RefCell<String>>,
        is_read_only: Rc<Cell<bool>>,
        /// Of a tint without the widgets.
        kit_picker: KitPicker,
    }

    type KitPicker = Rc<RefCell<Option<Entity<ColorPickerState>>>>;

    impl Case {
        fn type_in(&self, text: &str, cx: &mut TestAppContext) {
            let kit_picker = self.kit_picker.borrow().clone();
            if self.kind.label == PICKED {
                text.clone_into(&mut self.next.borrow_mut());
                self.page.click("pick", cx);
            } else if let Some(picker) = kit_picker {
                self.page.update(cx, |_, cx| {
                    picker.update(cx, |picker, cx| picker.set_open(true, cx));
                });
                // The panel takes the focus as it opens.
                self.page.settle(cx);
                self.page.update(cx, |window, cx| {
                    let input = picker.read(cx).hex_input().clone();
                    input.update(cx, |input, cx| input.focus(window, cx));
                });
                self.page.update(cx, |window, cx| {
                    window.press("ctrl-a", cx);
                    window.input(text, cx);
                });
            } else if [RULE, TINT].contains(&self.kind.label) {
                let (widget, input) = match self.kind.label {
                    RULE => ("editor:rule", "value 0"),
                    _ => ("picker:tint", "hex"),
                };
                if self.kind.label == TINT {
                    self.page.click(widget, cx);
                }
                self.page.update(cx, |window, cx| {
                    let widget = ElementId::Name(widget.into());
                    window.click(ElementId::NamedChild(widget.into(), input.into()), cx);
                    window.press("ctrl-a", cx);
                    window.input(text, cx);
                });
            } else {
                self.page.type_into(self.kind.label, text, cx);
            }
        }

        /// What the draft has.
        fn now(&self, cx: &mut TestAppContext) -> Option<Value> {
            self.page.get(self.kind.path, cx)
        }

        /// What the last save had.
        fn saved(&self) -> Option<Value> {
            let sent = self.page.sent.borrow();
            at(sent.last()?, &key_path(self.kind.path).0).cloned()
        }

        fn is_dirty(&self, cx: &mut TestAppContext) -> bool {
            self.page.form.read_with(cx, |form, _| form.is_dirty())
        }

        /// As when the file becomes one that can't be written.
        fn set_read_only(&self, is_read_only: bool, cx: &mut TestAppContext) {
            self.is_read_only.set(is_read_only);
            self.page.form.update(cx, |form, cx| {
                let same = form.saved().clone();
                form.reload(same, cx);
            });
            self.page.settle(cx);
        }

        /// Takes the rows off the page, or puts them back. The focus isn't moved.
        fn show(&self, is_shown: bool, cx: &mut TestAppContext) {
            let query = if is_shown { "" } else { "zz" };
            self.page.update(cx, |window, cx| {
                self.view
                    .update(cx, |view, cx| view.set_query(query, window, cx));
            });
            self.page.settle(cx);
        }
    }

    /// For each kind, on a page that saves on demand and on one that saves each change.
    fn cases(cx: &mut TestAppContext, check: impl Fn(&Case, &mut TestAppContext)) {
        for kind in KINDS {
            for (set, controls) in both().into_iter().enumerate() {
                for preset in [Preset::Desktop, Preset::Live] {
                    let next = Rc::new(RefCell::new(String::new()));
                    let picks = next.clone();
                    let controls = controls
                        .clone()
                        .at("code", code)
                        .at("picked", move |field, window, cx| {
                            picked(field, &picks, window, cx)
                        });
                    #[cfg(feature = "widgets")]
                    let controls = controls.at("rule", rule_editor);
                    let kit_picker: KitPicker = Rc::default();
                    let seen = kit_picker.clone();
                    let controls = match set {
                        0 => controls.at("tint", move |field, window, cx| {
                            let drawn = choice::colour(field, window, cx);
                            *seen.borrow_mut() = Some(choice::kit_picker(field, window, cx));
                            drawn
                        }),
                        _ => controls,
                    };
                    let store = store(kind.path);
                    let sent = store.sent.clone();
                    let is_read_only = store.is_read_only.clone();
                    let (mut page, view) = open_store(store, (1200., 2000.), controls, preset, cx);
                    page.sent = sent;
                    let mode = page.form.read_with(cx, |form, _| form.mode());
                    let case = Case {
                        kind,
                        page,
                        view,
                        is_at_once: kind.is_value && mode == SaveMode::Draft,
                        name: format!("{}, {mode:?}, set {set}", kind.label),
                        next,
                        is_read_only,
                        kit_picker,
                    };
                    check(&case, cx);
                }
            }
        }
    }

    #[gpui_kit::test]
    fn it_counts_as_unsaved_and_the_bar_saves_it(cx: &mut TestAppContext) {
        cases(cx, |case, cx| {
            let Case { page, name, .. } = case;
            case.type_in(case.kind.text, cx);
            let count = page.form.read_with(cx, |form, _| form.count_unsaved());
            assert_eq!((case.is_dirty(cx), count), (true, 1), "{name}");
            let has_bar = page.has("settings:save", cx);
            assert_eq!(has_bar, name.contains("Draft"), "{name}");
            if has_bar {
                assert!(page.shows("1 unsaved change", cx), "{name}");
                page.click("settings:save", cx);
                page.settle(cx);
                assert_eq!(case.saved(), Some((case.kind.value)()), "{name}");
                assert!(!case.is_dirty(cx), "{name}");
            }
        });
    }

    #[gpui_kit::test]
    fn another_window_in_front_does_not_finish_it(cx: &mut TestAppContext) {
        cases(cx, |case, cx| {
            let before = case.now(cx);
            case.type_in(case.kind.text, cx);
            case.page.switch_away(cx);
            let value = Some((case.kind.value)());
            let now = if case.is_at_once { &value } else { &before };
            assert_eq!(case.now(cx), *now, "{}", case.name);
            assert_eq!(case.page.saves(), 0, "{}", case.name);
            assert!(case.is_dirty(cx), "{}", case.name);
            assert_eq!(case.page.save_and_wait(cx), Some(Ok(())), "{}", case.name);
            assert_eq!(case.saved(), value, "{}", case.name);
        });
    }

    #[gpui_kit::test]
    fn enter_and_leaving_the_input_finish_it(cx: &mut TestAppContext) {
        for by_enter in [true, false] {
            cases(cx, |case, cx| {
                let label = case.kind.label;
                // In several lines, Enter is a line break.
                if label == PICKED || by_enter && label == "Notes" {
                    return;
                }
                case.type_in(case.kind.text, cx);
                if by_enter {
                    case.page.press("enter", cx);
                } else {
                    case.page.blur(cx);
                }
                assert_eq!(case.now(cx), Some((case.kind.value)()), "{}", case.name);
                let saves = usize::from(!case.name.contains("Draft"));
                assert_eq!(case.page.saves(), saves, "{}", case.name);
                case.page.blur(cx);
                assert_eq!(case.page.saves(), saves, "{}", case.name);
                assert_eq!(case.now(cx), Some((case.kind.value)()), "{}", case.name);
            });
        }
    }

    #[gpui_kit::test]
    fn it_is_kept_when_its_page_goes_or_the_window_closes(cx: &mut TestAppContext) {
        for closes in [false, true] {
            cases(cx, |case, cx| {
                case.type_in(case.kind.text, cx);
                if closes {
                    case.page.update(cx, |window, _| window.remove_window());
                } else {
                    case.show(false, cx);
                }
                let kept = Some((case.kind.value)());
                assert_eq!(case.now(cx), kept, "{}, closes: {closes}", case.name);
            });
        }
    }

    /// An app that asks "Save, or discard?" closes right after either.
    #[gpui_kit::test]
    fn a_save_or_a_discard_counts_as_the_window_closes(cx: &mut TestAppContext) {
        for saves in [false, true] {
            cases(cx, |case, cx| {
                let before = case.now(cx);
                case.type_in(case.kind.text, cx);
                let form = case.page.form.clone();
                case.page.update(cx, |window, cx| {
                    if saves {
                        Form::save_and_wait(&form, cx).detach();
                    } else {
                        form.update(cx, |form, cx| form.discard(cx));
                    }
                    window.remove_window();
                });
                cx.run_until_parked();
                let (name, value) = (&case.name, Some((case.kind.value)()));
                if saves {
                    assert_eq!(case.saved(), value, "{name}");
                } else {
                    assert_eq!((case.now(cx), case.page.saves()), (before, 0), "{name}");
                }
            });
        }
    }

    #[gpui_kit::test]
    fn a_reset_and_a_discard_give_it_up(cx: &mut TestAppContext) {
        for resets in [false, true] {
            cases(cx, |case, cx| {
                let Case { page, name, .. } = case;
                let path = case.kind.path;
                let mut left = case.now(cx);
                case.type_in(case.kind.text, cx);
                if resets {
                    // The press closes a picker's panel, before the release is the click.
                    let at = page.update(cx, |window, _| {
                        let reset = ElementId::Name(format!("reset:{path}").into());
                        window.find(reset).bounds().center()
                    });
                    page.update(cx, |window, cx| {
                        window.pointer_down(at, MouseButton::Left, cx);
                    });
                    page.update(cx, |window, cx| {
                        window.pointer_up(at, MouseButton::Left, cx)
                    });
                    let form = page.form.clone();
                    left = form.read_with(cx, |form, _| form.default_at(&key_path(path)));
                } else {
                    page.form.update(cx, |form, cx| form.discard(cx));
                    assert!(!case.is_dirty(cx), "{name}");
                }
                page.settle(cx);
                page.blur(cx);
                assert_eq!(page.save_and_wait(cx), Some(Ok(())), "{name}");
                assert_eq!(case.now(cx), left, "{name}, resets: {resets}");
            });
        }
    }

    /// Also between the input losing the focus and being told so.
    #[gpui_kit::test]
    fn a_reload_leaves_it(cx: &mut TestAppContext) {
        for leaves in [false, true] {
            cases(cx, |case, cx| {
                let Case { page, name, .. } = case;
                case.type_in(case.kind.text, cx);
                page.update(cx, |window, cx| {
                    if leaves {
                        window.blur(cx);
                    }
                    page.form.update(cx, |form, cx| {
                        let (mut new, shape) = (form.saved().clone(), form.shape().clone());
                        put(&mut new, &shape, &key_path("other").0, Some(Value::Int(9)));
                        form.reload(new, cx);
                    });
                });
                page.settle(cx);
                assert_eq!(page.save_and_wait(cx), Some(Ok(())), "{name}");
                assert_eq!(case.saved(), Some((case.kind.value)()), "{name}");
                assert_eq!(page.get("other", cx), Some(Value::Int(9)), "{name}");
            });
        }
    }

    #[gpui_kit::test]
    fn a_save_has_it(cx: &mut TestAppContext) {
        for waits in [false, true] {
            cases(cx, |case, cx| {
                let Case { page, name, .. } = case;
                case.type_in(case.kind.text, cx);
                if waits {
                    assert_eq!(page.save_and_wait(cx), Some(Ok(())), "{name}");
                } else {
                    page.update(cx, |window, cx| {
                        case.view.update(cx, |view, cx| view.save(window, cx));
                    });
                    page.settle(cx);
                }
                assert_eq!(case.saved(), Some((case.kind.value)()), "{name}");
                assert_eq!((page.saves(), case.is_dirty(cx)), (1, false), "{name}");
            });
        }
    }

    #[gpui_kit::test]
    fn a_refused_one_holds_up_saving_until_it_is_replaced_or_given_up(cx: &mut TestAppContext) {
        for replaces in [false, true] {
            cases(cx, |case, cx| {
                let Case { page, name, .. } = case;
                let Some(bad) = case.kind.bad else {
                    return;
                };
                let held_up = Some(Err("1 setting needs fixing".to_owned()));
                let before = case.now(cx);
                case.type_in(bad, cx);
                assert_eq!(page.save_and_wait(cx), held_up, "{name}");
                // It comes back with its page.
                case.show(false, cx);
                assert_eq!(page.save_and_wait(cx), held_up, "{name}");
                case.show(true, cx);
                // A number's input has no label of its own.
                if !["Count", PICKED].contains(&case.kind.label) {
                    assert_eq!(page.text(case.kind.label, cx), bad, "{name}");
                }
                assert_eq!((case.now(cx), page.saves()), (before.clone(), 0), "{name}");
                assert!(case.is_dirty(cx), "{name}");
                let mut left = before;
                if replaces {
                    case.type_in(case.kind.text, cx);
                    left = Some((case.kind.value)());
                    // The button is on again while the refused one is being corrected.
                    if page.has("settings:save", cx) {
                        page.click("settings:save", cx);
                        page.settle(cx);
                        assert_eq!(case.saved(), left, "{name}");
                    }
                } else {
                    page.form.update(cx, |form, cx| form.discard(cx));
                }
                assert_eq!(page.save_and_wait(cx), Some(Ok(())), "{name}");
                assert_eq!((case.now(cx), case.is_dirty(cx)), (left, false), "{name}");
            });
        }
    }

    #[gpui_kit::test]
    fn a_text_that_is_the_forms_again_is_none(cx: &mut TestAppContext) {
        cases(cx, |case, cx| {
            let Case { page, name, .. } = case;
            let label = case.kind.label;
            if [PICKED, RULE, TINT].contains(&label) {
                return;
            }
            let before = case.now(cx);
            let shown = match &before {
                _ if label == "Name" => "one".to_owned(),
                Some(Value::Str(text)) => text.clone(),
                Some(Value::Int(number)) => number.to_string(),
                _ => String::new(),
            };
            case.type_in(case.kind.text, cx);
            assert!(case.is_dirty(cx), "{name}");
            case.type_in(&shown, cx);
            assert!(!case.is_dirty(cx), "{name}");
            // Unless a refused one has to go.
            if let Some(bad) = case.kind.bad {
                case.type_in(bad, cx);
                page.press("enter", cx);
                assert!(case.is_dirty(cx), "{name}");
                case.type_in(&shown, cx);
                page.press("enter", cx);
                assert!(!case.is_dirty(cx), "{name}");
            }
            page.blur(cx);
            assert_eq!((case.now(cx), page.saves()), (before, 0), "{name}");
        });
    }

    /// An app can keep it for longer than the form.
    #[gpui_kit::test]
    fn it_does_not_keep_the_form_alive(cx: &mut TestAppContext) {
        let form = cx.new(|_| crate::settings::Form::new(store("code")));
        let pending = cx.update(|cx| {
            let controls = Controls::new();
            let tree = controls.tree(&form.read(cx).shape().clone());
            let (_, item) = tree.items().next().expect("a setting");
            super::Pending::new(&SettingField::new(&form, item, &controls), cx)
        });
        let known = form.downgrade();
        drop(form);
        cx.update(|_| ());
        assert!(known.upgrade().is_none());
        // Nothing to tell.
        cx.update(|cx| pending.set(true, cx));
    }

    #[gpui_kit::test]
    fn a_form_that_became_read_only_leaves_it(cx: &mut TestAppContext) {
        cases(cx, |case, cx| {
            let Case { page, name, .. } = case;
            case.type_in(case.kind.text, cx);
            case.set_read_only(true, cx);
            assert_eq!(
                page.save_and_wait(cx),
                Some(Err("look only".to_owned())),
                "{name}"
            );
            assert!(case.is_dirty(cx), "{name}");
            case.set_read_only(false, cx);
            assert_eq!(page.save_and_wait(cx), Some(Ok(())), "{name}");
            assert_eq!(case.saved(), Some((case.kind.value)()), "{name}");
        });
    }

    /// An app can keep it, so it isn't asked for what the form would drop.
    #[gpui_kit::test]
    fn a_control_that_goes_from_a_read_only_form_is_not_asked(cx: &mut TestAppContext) {
        for is_read_only in [false, true] {
            let asked = Rc::new(Cell::new(0));
            let count = asked.clone();
            let controls = Controls::new().at("code", move |field, window, cx| {
                let count = count.clone();
                let finish = move |_: &mut App| count.set(count.get() + 1);
                let pending = field.pending("own", finish, |_| {}, window, cx);
                Button::new("own").on_click(move |_, _, cx| pending.set(true, cx))
            });
            let store = store("code");
            let switch = store.is_read_only.clone();
            let (page, view) = open_store(store, (1200., 2000.), controls, Preset::Live, cx);
            page.click("own", cx);
            switch.set(is_read_only);
            page.form.update(cx, |form, cx| {
                let same = form.saved().clone();
                form.reload(same, cx);
            });
            page.update(cx, |window, cx| {
                view.update(cx, |view, cx| view.set_query("zz", window, cx));
            });
            page.settle(cx);
            assert_eq!(asked.get(), usize::from(!is_read_only));
        }
    }

    /// Such as one for each end of a range.
    #[gpui_kit::test]
    fn two_widgets_in_one_control_each_keep_their_own(cx: &mut TestAppContext) {
        for preset in [Preset::Desktop, Preset::Live] {
            let controls = Controls::new().at("numbers", |field, window, cx| {
                let mut add = |part: &'static str, number: i64| {
                    let own = field.clone();
                    let finish = move |cx: &mut App| {
                        let mut numbers: Vec<i64> = own.read(cx).unwrap_or_default();
                        numbers.push(number);
                        own.write(&numbers, cx);
                    };
                    let pending = field.pending(part, finish, |_| {}, window, cx);
                    Button::new(part).on_click(move |_, _, cx| pending.set(true, cx))
                };
                div().child(add("low", 7)).child(add("high", 9))
            });
            let store = store("numbers");
            let sent = store.sent.clone();
            let (page, _) = open_store(store, (1200., 2000.), controls, preset, cx);
            page.click("low", cx);
            page.click("high", cx);
            // They are one setting.
            let count = page.form.read_with(cx, |form, _| form.count_unsaved());
            assert_eq!(count, 1);
            assert_eq!(page.save_and_wait(cx), Some(Ok(())));
            let saved = sent.borrow().last().cloned().expect("a save");
            let numbers = [1, 7, 9].map(Value::Int).to_vec();
            assert_eq!(
                at(&saved, &key_path("numbers").0),
                Some(&Value::List(numbers))
            );
        }
    }

    /// Each with its own text and state.
    #[gpui_kit::test]
    fn two_text_inputs_in_one_control_are_not_one(cx: &mut TestAppContext) {
        let controls = Controls::new().at("code", |field, window, cx| {
            let mut input = |part: &'static str, label: &'static str| {
                let read = |text: &str| Ok(Some(str(text)));
                let show = |value: Option<&Value>| match value {
                    Some(Value::Str(text)) => text.clone(),
                    _ => String::new(),
                };
                Input::new(&field.text_input(part, read, show, window, cx)).aria_label(label)
            };
            div()
                .child(input("first", "First"))
                .child(input("second", "Second"))
        });
        let (page, _) = open_store(store("code"), (1200., 2000.), controls, Preset::Live, cx);
        page.type_into("First", "ab", cx);
        assert_eq!(page.text("Second", cx), "X");
        page.press("enter", cx);
        assert_eq!(page.text("Second", cx), "ab");
    }

    /// An app's input that writes when it loses the focus, and that the form knows nothing of.
    #[gpui_kit::test]
    fn ctrl_s_saves_an_input_that_does_not_plug_in(cx: &mut TestAppContext) {
        struct Own {
            input: Entity<InputState>,
            _blur: Subscription,
        }
        for preset in [Preset::Desktop, Preset::Live] {
            let controls = Controls::new().at("code", |field, window, cx| {
                let state = window.use_keyed_state(field.id("own"), cx, |window, cx| {
                    let input = cx.new(|cx| InputState::new(window, cx));
                    let field = field.clone();
                    let blur = cx.subscribe(&input, move |_, input, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Blur) {
                            field.set(str(&input.read(cx).value()), cx);
                        }
                    });
                    Own { input, _blur: blur }
                });
                Input::new(&state.read(cx).input).aria_label("Code")
            });
            let store = store("code");
            let sent = store.sent.clone();
            let (page, view) = open_store(store, (1200., 2000.), controls, preset, cx);
            page.type_into("Code", "own", cx);
            assert_eq!(page.save_and_wait(cx), Some(Ok(())));
            assert_eq!(sent.borrow().len(), 0, "the known limit");
            page.update(cx, |window, cx| {
                view.update(cx, |view, cx| view.save(window, cx));
            });
            page.settle(cx);
            let saved = sent.borrow().last().cloned().expect("a save");
            assert_eq!(at(&saved, &key_path("code").0), Some(&str("own")));
        }
    }
}
