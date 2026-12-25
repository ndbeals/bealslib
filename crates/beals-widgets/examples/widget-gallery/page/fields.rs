//! Text and number fields, checkboxes, sliders, key recorders, tags and the rows of a form.

use beals_widgets::{
    Checkbox, Input, KeyRecorder, Kind, NumberField, SettingRow, Slider, Switch, Tag, TextArea,
    TextLook, style,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::slider::SliderState;
use gpui_kit::{
    App, AppContext, Div, Entity, InteractiveElement, IntoElement, Keystroke, ParentElement,
    SharedString, Styled, TestSupportExt, Window, div, px,
};

use super::{Look, Paper, group, judge, pcpanel, row, set, state, tavo};

/// The kit's states, which hold what is typed and where a slider is.
pub struct Fields {
    /// In every kind of field.
    texts: Vec<Entity<InputState>>,
    number: Entity<InputState>,
    password: Entity<InputState>,
    off: Entity<InputState>,
    lines: Entity<TextareaState>,
    pub slider: Entity<SliderState>,
    /// Of its own: a state knows where one slider is.
    dead_slider: Entity<SliderState>,
}

impl Fields {
    pub fn new(window: &mut Window, cx: &mut App) -> Fields {
        let mut slider = || cx.new(|_| SliderState::new().default_value(40.));
        let (slider, dead_slider) = (slider(), slider());
        let mut text = |value: &'static str| {
            cx.new(|cx| {
                let state = InputState::new(window, cx).placeholder("Placeholder");
                state.default_value(value)
            })
        };
        Fields {
            texts: ["Text", "", ""].map(&mut text).into(),
            number: text("800"),
            off: text("Disabled"),
            password: cx.new(|cx| {
                let state = InputState::new(window, cx).masked(true);
                state.default_value("secret")
            }),
            lines: cx.new(|cx| TextareaState::new(window, cx).rows(3)),
            slider,
            dead_slider,
        }
    }

    pub fn section(
        &self,
        paper: Paper,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        let kinds: &[Kind] = match paper.look {
            Look::Tavo => &[Kind::DEFAULT, tavo::SUNKEN],
            Look::PcPanel => &[Kind::DEFAULT, pcpanel::MONO, pcpanel::FIELD],
            Look::Plain => &[Kind::DEFAULT],
        };
        let mut texts = row(paper, "text fields");
        for (state, &kind) in self.texts.iter().zip(kinds) {
            let mut input = Input::new(state).kind(kind).name(kind.0);
            if kind == pcpanel::FIELD {
                input = input.label("Label");
            } else {
                input = input.prefix_icon(IconName::Search).clears();
            }
            texts = texts.child(wide(input));
        }
        let more = row(paper, "other fields")
            .child(wide(
                NumberField::new(&self.number).name("Number").unit("DPI"),
            ))
            .child(wide(Input::new(&self.password).name("Password").password()))
            .child(wide(Input::new(&self.off).disabled(true)))
            .child(wide(TextArea::new(&self.lines).name("Lines")));

        let on = state("checkbox on", true, window, cx);
        let change = set(&on);
        let boxes = row(paper, "checkboxes")
            .child(
                Checkbox::new("checkbox", *on.read(cx))
                    .label("Label")
                    .on_change(move |on, window, cx| change(*on, window, cx)),
            )
            .child(
                Checkbox::new("dead checkbox", true)
                    .label("Disabled")
                    .disabled(true),
            )
            .children(judge(
                paper,
                "the app has no checkbox: its look is made up from its switch",
            ));

        let slider = |id| Slider::new(id).name("Slider");
        let at = self.slider.read(cx).value().start();
        let sliders = row(paper, "sliders")
            .child(
                wide(slider(&self.slider).value_text(format!("{at} %")))
                    .id("slider")
                    .test_support(),
            )
            .child(wide(slider(&self.dead_slider).disabled(true)));

        let on = state("row on", true, window, cx);
        let change = set(&on);
        let form = SettingRow::new("A setting")
            .hint("What it does, in a line under its label")
            .control(
                Switch::new("row switch", *on.read(cx))
                    .name("A setting")
                    .on_change(move |on, window, cx| change(*on, window, cx)),
            );
        group("Fields, sliders, key recorders, tags and rows")
            .child(texts)
            .child(more)
            .child(boxes)
            .child(sliders)
            .child(recorders(paper, window, cx))
            .child(tags(paper))
            .child(div().max_w(px(640.)).child(form))
    }
}

/// The keys that are pressed are in both; the second is a button that records them.
fn recorders(paper: Paper, window: &mut Window, cx: &mut App) -> Div {
    let keys = state("recorder keys", vec!["Ctrl".into(), "Z".into()], window, cx);
    let shown: Vec<SharedString> = keys.read(cx).clone();
    let recorder = |id: &'static str| {
        let change = set(&keys);
        KeyRecorder::new(id)
            .name("Shortcut")
            .on_record(move |key, window, cx| {
                change(names(key), window, cx);
            })
    };
    let button = style(cx).button.get(Kind::DEFAULT).clone();
    let with_modifier = |key: &Keystroke| key.modifiers.modified();
    row(paper, "key recorders")
        .child(recorder("recorder").keys(shown).hint("SET").w(px(260.)))
        .child(
            recorder("record button")
                .placeholder("Record")
                .prompt("With Ctrl, Alt or Shift\u{2026}")
                .accepts(with_modifier)
                .look(move |look| {
                    look.field = button.clone();
                    (look.empty, look.dot) = (TextLook::default(), px(0.));
                    look.prompt = TextLook::default();
                }),
        )
        .child(recorder("dead recorder").disabled(true).w(px(190.)))
}

/// As this gallery calls them: each app has its own names.
fn names(key: &Keystroke) -> Vec<SharedString> {
    let held = key.modifiers;
    let held = [
        (held.control, "Ctrl"),
        (held.alt, "Alt"),
        (held.shift, "Shift"),
        (held.platform, "Win"),
    ];
    let held = held.into_iter().filter(|(is_held, _)| *is_held);
    let mut names: Vec<SharedString> = held.map(|(_, name)| name.into()).collect();
    let mut letters = key.key.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    names.push(first.chain(letters).collect::<String>().into());
    names
}

fn wide(field: impl IntoElement) -> Div {
    div().w(px(190.)).child(field)
}

fn tags(paper: Paper) -> Div {
    let kinds: &[Kind] = match paper.look {
        Look::Tavo => &[
            Kind::DEFAULT,
            tavo::TAG_MONO,
            tavo::ACCENT,
            Kind::SUCCESS,
            Kind::WARNING,
            tavo::WARNING_MONO,
            Kind::DANGER,
            tavo::SET_HERE,
            tavo::SET_IN,
            tavo::INHERITED_FROM,
            tavo::ACTIVE_NOW,
            tavo::LIST_KIND,
            tavo::LIST_KIND_SELECTED,
            tavo::ON_MOUSE,
            tavo::IN_SOFTWARE,
            tavo::USED_BY,
        ],
        Look::PcPanel => &[
            Kind::DEFAULT,
            pcpanel::MONO,
            pcpanel::DRAG,
            pcpanel::ADD,
            pcpanel::TOGGLE,
        ],
        Look::Plain => &[Kind::DEFAULT],
    };
    let tags = kinds.iter().map(|&kind| Tag::new(kind, kind.0));
    row(paper, "tags").children(tags).child(
        Tag::new(Kind::DEFAULT, "Icon, dot and x")
            .icon(IconName::Star)
            .dot(paper.text)
            .on_remove(|_, _| {}),
    )
}
