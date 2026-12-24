//! A rule as nested groups of conditions.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, RenderOnce, SharedString, Styled,
    Subscription, TestSupportExt, Window, div, px, rems,
};

use crate::pending::{HasPending, Link, connect};
use crate::{Button, Card, Entry, Input, Kind, PendingInput, Select, style};

/// What a list of a [`RuleEditor`] offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleChoice {
    pub key: SharedString,
    pub label: SharedString,
}

impl RuleChoice {
    pub fn new(key: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        RuleChoice {
            key: key.into(),
            label: label.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleJoin {
    All,
    Any,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuleGroup {
    pub join: RuleJoin,
    /// Whether the join can't be changed: that of a rule with one condition says nothing.
    pub fixed: bool,
    pub items: Vec<RuleItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuleItem {
    Group(RuleGroup),
    Row(RuleRow),
    /// A part that has no lists: the user edits its text. `None` for one that can't be shown.
    Text {
        text: Option<SharedString>,
        problem: Option<SharedString>,
    },
}

/// A condition: "Title contains Mail".
#[derive(Clone, Debug, PartialEq)]
pub struct RuleRow {
    /// The key of one of the editor's fields.
    pub field: SharedString,
    pub op: SharedString,
    /// Those that go with the field.
    pub ops: Vec<RuleChoice>,
    pub value: RuleValue,
    /// Why the value that was typed isn't in the rule.
    pub problem: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuleValue {
    /// Typed, or one of the choices in its place, if there are any.
    Text(SharedString, Vec<RuleChoice>),
    /// The key of one of the choices.
    Choice(SharedString, Vec<RuleChoice>),
}

/// What the user did to a part of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleEdit {
    /// Of a group.
    Join(RuleJoin),
    /// Adds one to a group.
    AddCondition,
    AddGroup,
    /// Of a row: the new key.
    Field(SharedString),
    Op(SharedString),
    Choice(SharedString),
    /// At every letter. For a [`RuleItem::Text`] at Enter, when the field loses the focus, before another edit, at
    /// [`PendingInput::finish`], and with a [`PendingInput`] also if the editor isn't drawn any more: see
    /// [`RuleEditor::pending`].
    Text(SharedString),
    Remove,
}

type OnEdit = Rc<dyn Fn(&[usize], RuleEdit, &mut Window, &mut App)>;
type OnEditAtClose = Rc<dyn Fn(&[usize], RuleEdit, &mut App)>;
type OnHistory = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// An editor of a rule. It knows nothing of the rule's language: the caller makes the groups from it, applies each edit to
/// it, and passes the new ones back in. A part is known by its place: `[1, 0]` is the first item of the second one.
#[derive(IntoElement)]
pub struct RuleEditor {
    id: ElementId,
    rule: RuleGroup,
    fields: Rc<[RuleChoice]>,
    on_edit: OnEdit,
    on_edit_at_close: Option<OnEditAtClose>,
    on_history: Option<OnHistory>,
    pending: Option<PendingInput>,
}

impl RuleEditor {
    pub fn new(
        id: impl Into<ElementId>,
        rule: RuleGroup,
        fields: impl Into<Rc<[RuleChoice]>>,
        on_edit: impl Fn(&[usize], RuleEdit, &mut Window, &mut App) + 'static,
    ) -> Self {
        RuleEditor {
            id: id.into(),
            rule,
            fields: fields.into(),
            on_edit: Rc::new(on_edit),
            on_edit_at_close: None,
            on_history: None,
            pending: None,
        }
    }

    /// Given what was typed when the window closed: there is no window left for the handler of [`RuleEditor::new`]. An app
    /// that saves there needs this too, and [`RuleEditor::pending`] for a text that waits for Enter.
    #[must_use]
    pub fn on_edit_at_close(
        mut self,
        handler: impl Fn(&[usize], RuleEdit, &mut App) + 'static,
    ) -> Self {
        self.on_edit_at_close = Some(Rc::new(handler));
        self
    }

    /// For the text of a [`RuleItem::Text`] that waits for Enter. With it, the text is also given if the editor isn't drawn
    /// any more or its window closes. So before the app cancels, or removes the rule, it calls [`PendingInput::give_up`]:
    /// else the text comes after that, for a rule that is gone.
    #[must_use]
    pub fn pending(mut self, pending: &PendingInput) -> Self {
        self.pending = Some(pending.clone());
        self
    }

    /// At Ctrl+Z, and with `true` at Ctrl+Y and Ctrl+Shift+Z. While a text field has the focus, they are the field's.
    #[must_use]
    pub fn on_history(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_history = Some(Rc::new(handler));
        self
    }
}

/// A text field in the rule.
struct Field {
    state: Entity<InputState>,
    /// The text that the rule had here.
    given: SharedString,
    /// The last text that was given to the app, until it has a new one: it may have refused it.
    sent: Option<SharedString>,
    /// Whether what is typed is given at Enter only.
    waits: bool,
    _typed: Subscription,
}

impl Field {
    /// What is typed, if the app doesn't have it.
    fn news(&self, cx: &App) -> Option<SharedString> {
        let text = self.state.read(cx).value();
        let is_new = text != self.given && self.sent.as_ref() != Some(&text);
        is_new.then_some(text)
    }
}

struct Memory {
    /// Of the whole editor, for its keys.
    focus: FocusHandle,
    fields: HashMap<Vec<usize>, Field>,
    on_edit: OnEdit,
    on_edit_at_close: Option<OnEditAtClose>,
    /// Whether the app just asked for what was typed, and got it. Its handler of the same Enter may have.
    is_asked: bool,
    link: Link,
    _focus_lost: Subscription,
}

impl HasPending for Memory {
    fn link(&mut self) -> &mut Link {
        &mut self.link
    }

    fn is_pending(&self, cx: &App) -> bool {
        let mut fields = self.fields.values();
        !self.link.given_up && fields.any(|field| field.waits && field.news(cx).is_some())
    }

    fn finish_pending(&mut self, _: Option<&mut Window>, cx: &mut Context<Self>) {
        self.is_asked |= self.is_pending(cx);
        self.give_waiting(cx);
        // Until the Enter is told, which can be behind the first of these.
        let memory = cx.weak_entity();
        cx.defer(move |cx| {
            cx.defer(move |cx| _ = memory.update(cx, |memory, _| memory.is_asked = false));
        });
    }
}

impl Memory {
    /// The field for the part at `path`, with the rule's text, unless that is what the user is typing.
    fn field(
        &mut self,
        path: &[usize],
        text: &SharedString,
        waits: bool,
        window: &mut Window,
        cx: &mut Context<Memory>,
    ) -> Entity<InputState> {
        if self
            .fields
            .get(path)
            .is_none_or(|field| field.waits != waits)
        {
            let state = cx.new(|cx| InputState::new(window, cx).default_value(text.clone()));
            let at = path.to_vec();
            let typed = cx.subscribe_in(&state, window, move |memory, state, event, window, cx| {
                let now = match event {
                    InputEvent::Change => !waits,
                    InputEvent::PressEnter { .. } => {
                        // Once more, also if it was refused.
                        if let Some(field) = memory.fields.get_mut(&at)
                            && !memory.is_asked
                        {
                            field.sent = None;
                        }
                        waits
                    }
                    // Another window coming to the front blurs too, but the field keeps the focus then: what is typed
                    // isn't done yet.
                    InputEvent::Blur => waits && !state.focus_handle(cx).is_focused(window),
                    InputEvent::Focus => false,
                };
                if now {
                    memory.give(&at, cx);
                }
                memory.tell_later(cx);
            });
            let field = Field {
                state,
                given: text.clone(),
                sent: None,
                waits,
                _typed: typed,
            };
            self.fields.insert(path.to_vec(), field);
        }
        let given_up = waits && self.link.given_up;
        let field = self.fields.get_mut(path).expect("it was just made");
        if field.given != *text || given_up {
            field.given = text.clone();
            field.sent = None;
            if field.state.read(cx).value() != *text {
                let text = text.clone();
                field
                    .state
                    .update(cx, |state, cx| state.set_value(text, window, cx));
            }
        }
        field.state.clone()
    }

    /// Tells the app of an edit.
    fn tell(&self, path: &[usize], edit: RuleEdit, cx: &mut App) {
        let (on_edit, at_close) = (self.on_edit.clone(), self.on_edit_at_close.clone());
        let path = path.to_vec();
        let call = move |window: Option<&mut Window>, cx: &mut App| match window {
            Some(window) => on_edit(&path, edit, window, cx),
            None => {
                if let Some(at_close) = at_close {
                    at_close(&path, edit, cx);
                }
            }
        };
        self.link.calls.later(call, cx);
    }

    /// Tells what is typed there, if the rule doesn't have it.
    fn give(&mut self, path: &[usize], cx: &mut App) {
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        if field.waits && self.link.given_up {
            return;
        }
        if let Some(text) = field.news(cx) {
            field.sent = Some(text.clone());
            self.tell(path, RuleEdit::Text(text), cx);
        }
    }

    /// Tells what waits for Enter.
    fn give_waiting(&mut self, cx: &mut App) {
        let waiting = self.fields.iter().filter(|(_, field)| field.waits);
        let paths: Vec<_> = waiting.map(|(path, _)| path.clone()).collect();
        for path in paths {
            self.give(&path, cx);
        }
    }

    /// The editor isn't drawn any more: no field loses the focus then. Only an app with a [`PendingInput`] can say whether it
    /// was cancelled.
    fn drop_out(&mut self, cx: &mut App) {
        if self.link.is_linked() {
            self.give_waiting(cx);
        }
        self.link.drop_out(cx);
    }

    /// One that a button or a list makes: first what waits for Enter.
    fn edit(
        &mut self,
        path: &[usize],
        edit: RuleEdit,
        window: &mut Window,
        cx: &mut Context<Memory>,
    ) {
        self.give_waiting(cx);
        self.tell_later(cx);
        // After a list that closes has given the focus back.
        cx.defer_in(window, Memory::keep_keys);
        self.tell(path, edit, cx);
    }

    /// The keys for undo work after an edit. By keyboard the focus is at what made it, and stays there. But a press can give
    /// it to nothing, or leave it in a text field, which has an undo of its own.
    fn keep_keys(&mut self, window: &mut Window, cx: &mut Context<Memory>) {
        let mut fields = self.fields.values();
        let is_typing = fields.any(|field| field.state.focus_handle(cx).is_focused(window));
        if is_typing || !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
    }

    /// What had the focus went with an edit, such as the button of a part that it removed.
    fn focus_lost(&mut self, window: &mut Window, cx: &mut Context<Memory>) {
        // Nothing has it after a press elsewhere, and that is meant.
        let is_gone = window.focused(cx).is_some();
        if is_gone && window.focus_lost_restore_target(cx).as_ref() == Some(&self.focus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
    }
}

/// Draws the parts of one rule.
struct Drawing {
    id: ElementId,
    fields: Rc<[RuleChoice]>,
    memory: Entity<Memory>,
    drawn: HashSet<Vec<usize>>,
}

/// An element's name: "field 1.0".
fn name(part: &str, path: &[usize]) -> SharedString {
    let path: Vec<_> = path.iter().map(ToString::to_string).collect();
    format!("{part} {}", path.join("."))
        .trim_end()
        .to_owned()
        .into()
}

impl Drawing {
    fn id(&self, part: &str, path: &[usize]) -> ElementId {
        ElementId::NamedChild(self.id.clone().into(), name(part, path))
    }

    /// Does `edit` to the part at `path`, after what is typed elsewhere.
    fn edit(
        &self,
        path: &[usize],
        edit: RuleEdit,
    ) -> impl Fn(&mut Window, &mut App) + Clone + use<> {
        let (memory, path) = (self.memory.clone(), path.to_vec());
        move |window, cx| {
            memory.update(cx, |memory, cx| {
                memory.edit(&path, edit.clone(), window, cx)
            });
        }
    }

    /// A list that makes one edit for each choice.
    fn list(
        &self,
        part: &'static str,
        path: &[usize],
        choices: &[RuleChoice],
        value: Option<&SharedString>,
        edit: fn(SharedString) -> RuleEdit,
    ) -> Select<SharedString> {
        let entries: Vec<_> = choices
            .iter()
            .map(|choice| Entry::new(choice.key.clone(), choice.label.clone()))
            .collect();
        let (memory, path_of) = (self.memory.clone(), path.to_vec());
        let select = Select::new(self.id(part, path), entries, value.cloned());
        select.fill().on_change(move |key, window, cx| {
            memory.update(cx, |memory, cx| {
                memory.edit(&path_of, edit(key), window, cx)
            });
        })
    }

    fn remove(&self, path: &[usize]) -> Button {
        let edit = self.edit(path, RuleEdit::Remove);
        Button::icon_only(self.id("remove", path), IconName::Close)
            .name("Remove")
            .on_click(move |_, window, cx| edit(window, cx))
    }

    fn input(
        &mut self,
        path: &[usize],
        text: &SharedString,
        waits: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        self.drawn.insert(path.to_vec());
        let state = self
            .memory
            .update(cx, |memory, cx| memory.field(path, text, waits, window, cx));
        let input = Input::new(&state).name(if waits { "Condition" } else { "Value" });
        let place = div().id(self.id("value", path)).test_support();
        let place = place.w_full().child(input);
        div().flex_1().min_w(rems(8.)).child(place)
    }

    fn group(
        &mut self,
        group: &RuleGroup,
        path: &[usize],
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let choices = [
            RuleChoice::new("all", "All of"),
            RuleChoice::new("any", "Any of"),
        ];
        let join = match group.join {
            RuleJoin::All => "all",
            RuleJoin::Any => "any",
        };
        let join = self
            .list("join", path, &choices, Some(&join.into()), |key| {
                RuleEdit::Join(match &*key {
                    "any" => RuleJoin::Any,
                    _ => RuleJoin::All,
                })
            })
            .name("Which of these conditions")
            .disabled(group.fixed);
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_none().w(rems(6.5)).child(join))
            .child(div().flex_1().child("these conditions"))
            .children((!path.is_empty()).then(|| self.remove(path)));
        let mut items = Vec::with_capacity(group.items.len());
        for (at, item) in group.items.iter().enumerate() {
            let path = [path, &[at]].concat();
            items.push(match item {
                RuleItem::Group(group) => self.group(group, &path, window, cx),
                RuleItem::Row(row) => self.row(row, &path, window, cx),
                RuleItem::Text { text, problem } => {
                    let part = match text {
                        Some(text) => self.input(&path, text, true, window, cx),
                        None => div().flex_1().child("This part can't be shown"),
                    };
                    let row = beside(part, self.remove(&path));
                    with_problem(row, problem.as_ref(), cx)
                }
            });
        }
        let add = |part, label: &'static str, edit| {
            let edit = self.edit(path, edit);
            Button::new(self.id(part, path))
                .kind(Kind::GHOST)
                .icon(IconName::Plus)
                .label(label)
                .on_click(move |_, window, cx| edit(window, cx))
        };
        let parts = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head)
            .children(items)
            .child(
                line()
                    .child(add("add", "Condition", RuleEdit::AddCondition))
                    .child(add("add-group", "Group", RuleEdit::AddGroup)),
            );
        match path.is_empty() {
            // What it is in is the frame of the outer one.
            true => parts.into_any_element(),
            false => Card::new().child(parts).into_any_element(),
        }
    }

    fn row(
        &mut self,
        row: &RuleRow,
        path: &[usize],
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let fields = self.fields.clone();
        let field = self.list("field", path, &fields, Some(&row.field), RuleEdit::Field);
        let op = self.list("op", path, &row.ops, Some(&row.op), RuleEdit::Op);
        let value = match &row.value {
            RuleValue::Text(text, choices) => {
                let input = self.input(path, text, false, window, cx);
                let instead = (!choices.is_empty()).then(|| {
                    let list = self.list("choice", path, choices, None, RuleEdit::Choice);
                    let list = list.name("Instead of a value").placeholder("or…");
                    div().flex_none().w(rems(5.)).child(list)
                });
                line().flex_1().child(input).children(instead)
            }
            RuleValue::Choice(key, choices) => {
                let list = self.list("choice", path, choices, Some(key), RuleEdit::Choice);
                div().flex_1().min_w(rems(8.)).child(list.name("Value"))
            }
        };
        let line = line()
            .child(div().w(rems(10.)).child(field.name("What")))
            .child(div().w(rems(8.)).child(op.name("How")))
            .child(value);
        let line = beside(line, self.remove(path));
        with_problem(line, row.problem.as_ref(), cx)
    }
}

fn line() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

/// The button stays at the end of the first line if the others need more.
fn beside(parts: Div, remove: Button) -> Div {
    let parts = parts.flex_1().min_w_0();
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(parts)
        .child(remove)
}

fn with_problem(line: Div, problem: Option<&SharedString>, cx: &App) -> AnyElement {
    use gpui_kit::base::TestTextExt;
    let color = style(cx).button.get(Kind::DANGER_GHOST).rest.text;
    let problem = problem.cloned().map(|problem| {
        let text = div().when_some(color, Styled::text_color);
        text.child(problem.clone()).test_text(problem)
    });
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(line)
        .children(problem)
        .into_any_element()
}

impl RenderOnce for RuleEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let on_edit = self.on_edit.clone();
        let memory = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            cx.on_release(Memory::drop_out).detach();
            Memory {
                focus: cx.focus_handle(),
                fields: HashMap::new(),
                on_edit,
                on_edit_at_close: None,
                is_asked: false,
                link: Link::new(window),
                _focus_lost: cx.on_focus_lost(window, Memory::focus_lost),
            }
        });
        // Not told: nothing is drawn from it.
        memory.update(cx, |memory, _| {
            memory.on_edit = self.on_edit;
            memory.on_edit_at_close = self.on_edit_at_close;
        });
        let mut drawing = Drawing {
            id: self.id.clone(),
            fields: self.fields,
            memory: memory.clone(),
            drawn: HashSet::new(),
        };
        let rule = drawing.group(&self.rule, &[], window, cx);
        let drawn = drawing.drawn;
        memory.update(cx, |memory, _| {
            memory.fields.retain(|path, _| drawn.contains(path))
        });
        connect(&memory, self.pending, cx);
        div()
            .id(self.id)
            .track_focus(&memory.read(cx).focus)
            .w_full()
            .when_some(self.on_history, |editor, on_history| {
                editor.on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let (key, held) = (&*event.keystroke.key, event.keystroke.modifiers);
                    let redo = match key {
                        "z" => held.shift,
                        "y" => true,
                        _ => return,
                    };
                    if held.secondary(cx) && !held.alt {
                        cx.stop_propagation();
                        on_history(redo, window, cx);
                    }
                })
            })
            .child(rule)
    }
}
