//! A rule as nested groups of conditions.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, Context, Div, ElementId, Entity, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, RenderOnce,
    SharedString, Styled, Subscription, TestSupportExt, Window, div, px, rems,
};

use crate::unfinished::{Holding, Holds, connect};
use crate::{Button, Card, Entry, Input, Kind, Select, Unfinished, style};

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
    /// At every letter. For a [`RuleItem::Text`] at Enter, when the field loses the focus, before another edit, and at
    /// [`Unfinished::finish`].
    Text(SharedString),
    Remove,
}

type OnEdit = Rc<dyn Fn(&[usize], RuleEdit, &mut Window, &mut App)>;
type OnHistory = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// An editor of a rule. It knows nothing of the rule's language: the caller makes the groups from it, applies each edit to
/// it, and passes the new ones back in. A part is known by its place: `[1, 0]` is the first item of the second one.
#[derive(IntoElement)]
pub struct RuleEditor {
    id: ElementId,
    rule: RuleGroup,
    fields: Rc<[RuleChoice]>,
    on_edit: OnEdit,
    on_history: Option<OnHistory>,
    unfinished: Option<Unfinished>,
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
            on_history: None,
            unfinished: None,
        }
    }

    /// For the text of a [`RuleItem::Text`] that waits for Enter. With it, the text is also given if the editor isn't drawn
    /// any more, but not if its window closes.
    #[must_use]
    pub fn unfinished(mut self, unfinished: &Unfinished) -> Self {
        self.unfinished = Some(unfinished.clone());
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
    /// Whether what is typed is given up. It is there until the next drawing.
    given_up: bool,
    _typed: Subscription,
}

impl Field {
    /// What is typed, if the app doesn't have it.
    fn news(&self, cx: &App) -> Option<SharedString> {
        let text = self.state.read(cx).value();
        let is_new = text != self.given && self.sent.as_ref() != Some(&text);
        (is_new && !self.given_up).then_some(text)
    }
}

struct Memory {
    /// Of the whole editor, for its keys.
    focus: FocusHandle,
    fields: HashMap<Vec<usize>, Field>,
    on_edit: OnEdit,
    holding: Holding,
}

impl Holds for Memory {
    fn holding(&mut self) -> &mut Holding {
        &mut self.holding
    }

    fn holds(&self, cx: &App) -> bool {
        let mut fields = self.fields.values();
        fields.any(|field| field.waits && field.news(cx).is_some())
    }

    fn give_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.give_waiting(window, cx);
    }

    fn forget(&mut self) {
        for field in self.fields.values_mut().filter(|field| field.waits) {
            field.given_up = true;
        }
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
                        if let Some(field) = memory.fields.get_mut(&at) {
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
                    memory.give(&at, window, cx);
                }
                memory.tell_later(cx);
            });
            let field = Field {
                state,
                given: text.clone(),
                sent: None,
                waits,
                given_up: false,
                _typed: typed,
            };
            self.fields.insert(path.to_vec(), field);
        }
        let field = self.fields.get_mut(path).expect("it was just made");
        if field.given != *text || field.given_up {
            field.given = text.clone();
            (field.sent, field.given_up) = (None, false);
            if field.state.read(cx).value() != *text {
                let text = text.clone();
                field
                    .state
                    .update(cx, |state, cx| state.set_value(text, window, cx));
            }
        }
        field.state.clone()
    }

    /// Tells what is typed there, if the rule doesn't have it.
    fn give(&mut self, path: &[usize], window: &Window, cx: &mut App) {
        let Some(field) = self.fields.get_mut(path) else {
            return;
        };
        if let Some(text) = field.news(cx) {
            field.sent = Some(text.clone());
            let (on_edit, path) = (self.on_edit.clone(), path.to_vec());
            let call = move |window: &mut Window, cx: &mut App| {
                on_edit(&path, RuleEdit::Text(text), window, cx);
            };
            self.holding.calls.later(call, window, cx);
        }
    }

    /// Tells what waits for Enter.
    fn give_waiting(&mut self, window: &Window, cx: &mut App) {
        let waiting = self.fields.iter().filter(|(_, field)| field.waits);
        let paths: Vec<_> = waiting.map(|(path, _)| path.clone()).collect();
        for path in paths {
            self.give(&path, window, cx);
        }
    }

    /// The editor isn't drawn any more: no field loses the focus then.
    fn drop_out(&mut self, window: AnyWindowHandle, cx: &mut App) {
        if self.holding.is_watched() {
            // An error is a window that closed.
            _ = window.update(cx, |_, window, cx| {
                self.give_waiting(window, cx);
                self.holding.calls.run(window, cx);
            });
        }
        self.holding.drop_out(cx);
    }

    /// Before one that a button or a list makes: first what waits for Enter. The keys go on working here, as a press on
    /// those gives the focus to nothing, and what has it may go.
    fn before_edit(&mut self, window: &mut Window, cx: &mut Context<Memory>) {
        self.give_waiting(window, cx);
        self.tell_later(cx);
        // After a list that closes has given it back.
        let focus = self.focus.clone();
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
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
            memory.update(cx, |memory, cx| memory.before_edit(window, cx));
            let (on_edit, path, edit) =
                (memory.read(cx).on_edit.clone(), path.clone(), edit.clone());
            window.defer(cx, move |window, cx| on_edit(&path, edit, window, cx));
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
            memory.update(cx, |memory, cx| memory.before_edit(window, cx));
            let (on_edit, path) = (memory.read(cx).on_edit.clone(), path_of.clone());
            window.defer(cx, move |window, cx| on_edit(&path, edit(key), window, cx));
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
            let window = window.window_handle();
            cx.on_release(move |memory: &mut Memory, cx| memory.drop_out(window, cx))
                .detach();
            Memory {
                focus: cx.focus_handle(),
                fields: HashMap::new(),
                on_edit,
                holding: Holding::default(),
            }
        });
        // Not told: nothing is drawn from it.
        memory.update(cx, |memory, _| memory.on_edit = self.on_edit);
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
        connect(&memory, self.unfinished, cx);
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
