//! Controls to choose with: switches, dropdowns, checkboxes, sliders and colours.

use beals_config::{Presence, Shape, Value};
use gpui_kit::base::TestTextExt;
use gpui_kit::component::button::{Toggle, ToggleGroup, ToggleVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputMode};
use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, ElementId, Entity, EventEmitter, Focusable, Hsla,
    InteractiveElement, IntoElement, ParentElement, Rgba, Role, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div, rems, rgb,
};

use super::SettingField;
use crate::settings::parts::checkbox;
use crate::settings::pending::TextInput;
use crate::settings::tree::words;
use crate::settings::values::resolved;
use crate::settings::{FormEvent, Item};

pub fn switch(field: &SettingField, _: &mut Window, cx: &mut App) -> AnyElement {
    let writer = field.clone();
    Switch::new(field.id("control"))
        .checked(field.value(cx) == Some(Value::Bool(true)))
        .disabled(field.read_only(cx))
        .accessibility_label(field.item().title.clone())
        .on_change(move |on, _, cx| writer.set(Value::Bool(*on), cx))
        .into_any_element()
}

/// A dropdown, for a choice and for an optional `Bool`.
pub fn select(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let item = field.item().clone();
    let state = kept(
        field,
        "select",
        window,
        cx,
        |window, cx| SelectState::new(Vec::<Pick>::new(), None, window, cx),
        |field, SelectEvent::Confirm(picked): &SelectEvent<Vec<Pick>>, cx| match picked {
            Some(Some(value)) => field.set(value.clone(), cx),
            Some(None) => field.clear(cx),
            None => {}
        },
        move |state, value, window, cx| {
            state.set_items(picks(&item, value), window, cx);
            state.set_selected_value(&value.cloned(), window, cx);
        },
    );
    let select = Select::new(&state)
        .id(field.id("control"))
        .disabled(field.read_only(cx))
        .accessibility_label(field.item().title.clone());
    div().w_64().max_w_full().child(select).into_any_element()
}

pub fn segmented(field: &SettingField, _: &mut Window, cx: &mut App) -> AnyElement {
    let choices = choices(&field.item().shape);
    let value = field.value(cx);
    let chosen = match &value {
        Some(Value::Str(chosen)) => Some(chosen.as_str()),
        _ => None,
    };
    let toggles = choices.iter().map(|(choice, doc)| {
        Toggle::new(choice_id(field, choice))
            .label(words(choice))
            .checked(chosen == Some(*choice))
            .when(!doc.is_empty(), |toggle| toggle.tooltip(one_line(doc)))
    });
    let names: Vec<&'static str> = choices.iter().map(|(choice, _)| *choice).collect();
    let writer = field.clone();
    ToggleGroup::new(field.id("control"))
        .segmented()
        .outline()
        .single()
        .disabled(field.read_only(cx))
        .accessibility_label(field.item().title.clone())
        .children(toggles)
        // A click on the chosen one leaves none on.
        .on_click(move |on, _, cx| {
            let index = on.iter().position(|on| *on);
            choose(&writer, index.map(|index| names[index].to_owned()), cx);
        })
        .into_any_element()
}

/// After a click on a segment: `None` if it is the chosen one, which clears an optional setting.
pub(super) fn choose(field: &SettingField, new: Option<String>, cx: &mut App) {
    match new {
        Some(choice) => field.set(Value::Str(choice), cx),
        None if field.item().presence == Presence::Optional => field.clear(cx),
        None => {}
    }
}

/// A checkbox for each choice of a list. A list that they can't show is edited as tags.
pub fn checks(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let Shape::List { item, .. } = &field.item().shape else {
        return super::tags::tags(field, window, cx);
    };
    let shape = resolved(item).0;
    let choices = choices(&shape);
    let list = list_of(field, cx);
    let is_choice = |value: &Value| matches!(value, Value::Str(text) if choices.iter().any(|(choice, _)| *choice == text.as_str()));
    let mut entries = list.iter().enumerate();
    if entries.any(|(index, value)| !is_choice(value) || list[..index].contains(value)) {
        return super::tags::tags(field, window, cx);
    }
    let read_only = field.read_only(cx);
    let boxes = choices.iter().map(|(choice, _)| {
        let value = Value::Str((*choice).to_owned());
        let writer = field.clone();
        let on = list.contains(&value);
        let id = choice_id(field, choice);
        checkbox(
            id,
            words(choice),
            on,
            read_only,
            &field.controls,
            move |checked, _, cx| {
                // Only this one goes or comes, so an order set by hand stays.
                let mut list = list_of(&writer, cx);
                if *checked {
                    list.push(value.clone());
                } else {
                    list.retain(|other| *other != value);
                }
                writer.set(Value::List(list), cx);
            },
        )
    });
    // No box is on for an empty list either.
    let optional = field.item().presence == Presence::Optional;
    let unset = (optional && field.value(cx).is_none()).then(|| {
        let muted = cx.theme().muted_foreground;
        let text = div().text_sm().text_color(muted).child("Not set");
        text.test_text("Not set")
    });
    h_flex()
        .id(field.id("control"))
        .role(Role::Group)
        .aria_label(field.item().title.clone())
        .w_full()
        .flex_wrap()
        .gap_4()
        .children(boxes)
        .children(unset)
        .into_any_element()
}

/// The slider's state, and the text of its value.
pub(super) fn sliding(
    field: &SettingField,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<SliderState>, SharedString) {
    let (min, max) = match &field.item().shape {
        Shape::Int(range) => (*range.start() as f32, *range.end() as f32),
        Shape::Float(range) => (*range.start() as f32, *range.end() as f32),
        _ => (0., 0.),
    };
    let item: &Item = field.item();
    let step = super::text::step(item);
    let shape = item.shape.clone();
    let state = kept(
        field,
        "slider",
        window,
        cx,
        move |_, _| SliderState::new().min(min).max(max).step(step as f32),
        move |field, event: &SliderEvent, cx| {
            let value = match event {
                SliderEvent::Change(value) if field.writes_at_once(cx) => value,
                SliderEvent::Release(value) if !field.writes_at_once(cx) => value,
                _ => return,
            };
            field.set(number(&shape, value.start(), step), cx);
        },
        move |state, value, window, cx| {
            state.set_value(value.and_then(position).unwrap_or(min), window, cx);
        },
    );
    // The slider's, so that it follows a drag that writes on release. Until it moves, the form's: a file can have
    // what the slider would clamp or round.
    let value = field.value(cx);
    let at = state.read(cx).value().start();
    let own = value.clone().filter(|own| position(own) == Some(at));
    let shown = match own.unwrap_or_else(|| number(&item.shape, at, step)) {
        Value::Int(value) => value.to_string(),
        Value::Float(value) => super::text::float_text(value),
        _ => String::new(),
    };
    let text = SharedString::from(match (value, item.hints.unit) {
        (None, _) => "Not set".to_owned(),
        (Some(_), Some(unit)) => format!("{shown} {unit}"),
        (Some(_), None) => shown,
    });
    (state, text)
}

/// For a number with both ends of a range.
pub fn slider(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let (state, text) = sliding(field, window, cx);
    let slider = Slider::new(&state)
        .disabled(field.read_only(cx))
        .accessibility_label(field.item().title.clone());
    let value = div()
        .flex_none()
        // Fits "0.95" or "100 ms", so that the slider keeps its length.
        .min_w(rems(if field.item().hints.unit.is_some() {
            3.5
        } else {
            2.
        }))
        .text_right()
        .whitespace_nowrap()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.clone())
        .test_text(text);
    h_flex()
        .w_64()
        .max_w_full()
        .gap_3()
        .child(slider)
        .child(value)
        .into_any_element()
}

/// The text input of any text, with the kit's picker before it.
pub fn colour(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let input = super::text::text(field, window, cx);
    // shortcut: the picker's sliders write at each step, also with `SaveMode::Each`: the kit tells of no release.
    let state = kept(
        field,
        "picker",
        window,
        cx,
        ColorPickerState::new,
        |field, ColorPickerEvent::Change(colour): &ColorPickerEvent, cx| {
            if let Some(colour) = colour {
                write_colour(field, *colour, cx);
            }
        },
        |state, value, window, cx| show_colour(state, value.and_then(colour_of), window, cx),
    );
    let code = code(field, &state, window, cx);
    // The kit's picker can't be disabled, so a read-only one has none, unless there is still a code in it.
    let picker = (!field.read_only(cx) || code.read(cx).is_pending()).then(|| {
        ColorPicker::new(&state).accessibility_label(format!("{} colour", field.item().title))
    });
    h_flex()
        .gap_2()
        .children(picker)
        .child(input)
        .into_any_element()
}

/// The code that is typed in the kit's picker, which only takes it on Enter.
fn code(
    field: &SettingField,
    picker: &Entity<ColorPickerState>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextInput<InputMode>> {
    window.use_keyed_state(field.state_id("code"), cx, |window, cx| {
        let input = picker.read(cx).hex_input().clone();
        let own = field.clone();
        let take = move |text: &str, _: bool, cx: &mut App| {
            // One that isn't typed to its end is forgotten.
            if let Ok(colour) = Rgba::try_from(text) {
                write_colour(&own, colour.into(), cx);
            }
            Ok(())
        };
        let own = field.clone();
        let show = move |cx: &App| {
            let colour = own.value(cx).as_ref().and_then(colour_of);
            colour
                .map(|colour| hex(colour).to_uppercase())
                .unwrap_or_default()
        };
        // The picker shows what was typed until it is told otherwise.
        let (left, restored) = (picker.clone(), picker.clone());
        let (is_own, picked) = (field.clone(), field.clone());
        let events = [
            // A colour of the palette or a slider is newer than a code that wasn't entered. The form has it by now, or is
            // read-only: then the picker goes back to the form's.
            cx.subscribe_in(
                picker,
                window,
                move |code: &mut TextInput<_>, picker, _, window, cx| {
                    code.refresh(window, cx);
                    let colour = picked.value(cx).as_ref().and_then(colour_of);
                    picker.update(cx, |picker, cx| show_colour(picker, colour, window, cx));
                },
            ),
            cx.subscribe_in(&input, window, move |_, input, event, window, cx| {
                let is_left = !input.focus_handle(cx).is_focused(window);
                if matches!(event, InputEvent::Blur) && is_left {
                    left.update(cx, |picker, cx| picker.clear_preview(window, cx));
                }
            }),
            cx.subscribe_in(field.form(), window, move |_, _, event, window, cx| {
                if matches!(event, FormEvent::Restored(at) if is_own.is_in(at)) {
                    restored.update(cx, |picker, cx| picker.clear_preview(window, cx));
                }
            }),
        ];
        let mut code = TextInput::of_entry(field, input, take, show, window, cx);
        code.subscriptions.extend(events);
        code
    })
}

fn write_colour(field: &SettingField, colour: Hsla, cx: &mut App) {
    let value = Value::Str(hex(colour));
    // Enter is told by the picker and by its input, and would be saved twice.
    if !field.read_only(cx) && field.value(cx).as_ref() != Some(&value) {
        field.set(value, cx);
    }
}

fn show_colour(
    picker: &mut ColorPickerState,
    colour: Option<Hsla>,
    window: &mut Window,
    cx: &mut Context<ColorPickerState>,
) {
    // Left alone when it is the same: setting it again would lose the hue of a grey under a drag.
    if picker.value().map(hex) != colour.map(hex) {
        match colour {
            Some(colour) => picker.set_value(colour, window, cx),
            None => picker.clear_value(window, cx),
        }
    }
}

fn colour_of(value: &Value) -> Option<Hsla> {
    match value {
        Value::Str(text) => parse_colour(text),
        _ => None,
    }
}

/// The state that [`colour`] drew.
#[cfg(test)]
pub(in crate::settings) fn kit_picker(
    field: &SettingField,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ColorPickerState> {
    let id = field.state_id("picker");
    let kept: Entity<Kept<ColorPickerState>> =
        window.use_keyed_state(id, cx, |_, _| unreachable!());
    kept.read(cx).widget.clone()
}

/// The kit's state of a control, for as long as the control is drawn.
struct Kept<T> {
    widget: Entity<T>,
    /// The form's value that the widget was last given.
    shown: Option<Option<Value>>,
    _events: Subscription,
}

/// The kit's state of `field`'s control. `write` is given its events. `show` puts the form's value in it, whenever
/// that isn't the one it was last given; it must not write.
fn kept<T: EventEmitter<E> + 'static, E: 'static>(
    field: &SettingField,
    part: &'static str,
    window: &mut Window,
    cx: &mut App,
    make: impl FnOnce(&mut Window, &mut Context<T>) -> T,
    write: impl Fn(&SettingField, &E, &mut App) + 'static,
    show: impl FnOnce(&mut T, Option<&Value>, &mut Window, &mut Context<T>),
) -> Entity<T> {
    let state = window.use_keyed_state(field.state_id(part), cx, |window, cx| {
        let widget = cx.new(|cx| make(window, cx));
        let field = field.clone();
        let events = cx.subscribe(&widget, move |_, _, event: &E, cx| write(&field, event, cx));
        Kept {
            widget,
            shown: None,
            _events: events,
        }
    });
    let widget = state.read(cx).widget.clone();
    let value = field.value(cx);
    if state.read(cx).shown.as_ref() != Some(&value) {
        widget.update(cx, |widget, cx| show(widget, value.as_ref(), window, cx));
        state.update(cx, |state, _| state.shown = Some(value));
    }
    widget
}

/// An entry of a dropdown.
#[derive(Clone)]
pub(super) struct Pick {
    /// `None` is "Not set".
    pub value: Option<Value>,
    pub title: SharedString,
    pub doc: SharedString,
}

impl Pick {
    fn new(value: Option<Value>, title: impl Into<SharedString>, doc: &str) -> Pick {
        Pick {
            value,
            title: title.into(),
            doc: one_line(doc),
        }
    }
}

impl SearchableListItem for Pick {
    type Value = Option<Value>;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let doc = (!self.doc.is_empty()).then(|| {
            let muted = cx.theme().muted_foreground;
            div().text_xs().text_color(muted).child(self.doc.clone())
        });
        div().child(self.title.clone()).children(doc)
    }

    fn value(&self) -> &Option<Value> {
        &self.value
    }
}

/// The entries of the dropdown of `item`, which has `value`.
pub(super) fn picks(item: &Item, value: Option<&Value>) -> Vec<Pick> {
    let mut picks = Vec::new();
    if item.presence == Presence::Optional {
        picks.push(Pick::new(None, "Not set", ""));
    }
    if matches!(item.shape, Shape::Bool) {
        let both = [(true, "On"), (false, "Off")];
        picks.extend(both.map(|(on, title)| Pick::new(Some(Value::Bool(on)), title, "")));
    } else {
        picks.extend(choices(&item.shape).iter().map(|(choice, doc)| {
            let value = Value::Str((*choice).to_owned());
            Pick::new(Some(value), words(choice), doc)
        }));
    }
    // One that the shape doesn't list still shows.
    if let Some(value) = value
        && picks.iter().all(|pick| pick.value.as_ref() != Some(value))
    {
        let title = match value {
            Value::Str(text) => text.clone(),
            other => format!("{other:?}"),
        };
        picks.push(Pick::new(Some(value.clone()), title, ""));
    }
    // The list takes every row to be as high as the first.
    if picks.iter().any(|pick| !pick.doc.is_empty()) {
        for pick in picks.iter_mut().filter(|pick| pick.doc.is_empty()) {
            pick.doc = "\u{a0}".into();
        }
    }
    picks
}

pub(super) fn choices(shape: &Shape) -> &[(&'static str, String)] {
    match shape {
        Shape::Choice { choices, .. } => choices,
        _ => &[],
    }
}

pub(super) fn one_line(doc: &str) -> SharedString {
    doc.split_whitespace().collect::<Vec<_>>().join(" ").into()
}

/// The id of one choice's own element.
fn choice_id(field: &SettingField, choice: &str) -> ElementId {
    ElementId::Name(format!("control:{}:{choice}", field.item().path).into())
}

fn list_of(field: &SettingField, cx: &App) -> Vec<Value> {
    match field.value(cx) {
        Some(Value::List(list)) => list,
        _ => Vec::new(),
    }
}

/// A slider's value as the value of an `Int` or a `Float`, inside its range.
fn number(shape: &Shape, value: f32, step: f64) -> Value {
    match shape {
        Shape::Int(range) => Value::Int((value.round() as i64).clamp(*range.start(), *range.end())),
        Shape::Float(range) => {
            Value::Float(rounded(value, step, *range.start()).clamp(*range.start(), *range.end()))
        }
        _ => Value::Float(rounded(value, step, 0.0)),
    }
}

/// Where the slider stands for this value.
fn position(value: &Value) -> Option<f32> {
    match value {
        Value::Int(value) => Some(*value as f32),
        Value::Float(value) => Some(*value as f32),
        _ => None,
    }
}

/// `value` to the decimals of `step`, or of `start`, which the steps are counted from, if it has more. Through text:
/// a file is to get `0.3`, not `0.30000001192092896`.
fn rounded(value: f32, step: f64, start: f64) -> f64 {
    let decimals = |number| {
        let text = super::text::float_text(number);
        text.split_once('.').map_or(0, |(_, after)| after.len())
    };
    let decimals = decimals(step).max(decimals(start));
    let text = format!("{value:.decimals$}");
    text.parse().unwrap_or_else(|_| f64::from(value))
}

/// `#rrggbb`, without the alpha.
fn hex(colour: Hsla) -> String {
    let Rgba { r, g, b, .. } = colour.into();
    let [r, g, b] = [r, g, b].map(|part| (part * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn parse_colour(text: &str) -> Option<Hsla> {
    let digits = text.strip_prefix('#')?;
    let six = digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    let number = u32::from_str_radix(digits, 16).ok().filter(|_| six)?;
    Some(rgb(number).into())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use beals_config::{FileType, Shape, Value};
    use gpui_kit::component::color_picker::ColorPickerState;
    use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
    use gpui_kit::{ElementId, Entity, MouseButton, Pixels, Point, TestAppContext, point, px, rgb};

    use super::{Kept, colour, hex, kit_picker, number, rounded};
    #[cfg(feature = "widgets")]
    use crate::settings::SettingField;
    use crate::settings::testing::{Memory, Page, both};
    use crate::settings::{Controls, Form, SaveMode, key_path};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    enum Mode {
        #[default]
        Fast,
        Slow,
        Other,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Choices {
        on: bool,
        maybe: Option<bool>,
        mode: Mode,
        maybe_mode: Option<Mode>,
        #[file(custom = "segmented")]
        segmented: Mode,
        #[file(custom = "segmented")]
        maybe_segmented: Option<Mode>,
        modes: Vec<Mode>,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Level {
        #[file(custom = "slider", range = 0..=10)]
        level: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Colours {
        #[file(custom = "colour")]
        accent: String,
    }

    fn open(value: &Choices, mode: SaveMode, cx: &mut TestAppContext) -> Vec<Page> {
        let pages = both().into_iter();
        pages
            .map(|controls| Page::open(value, mode, controls, cx))
            .collect()
    }

    /// Clicks "Slow".
    fn segment(page: &Page, path: &str, cx: &mut TestAppContext) {
        let id = format!("control:{path}");
        let own = format!("{id}:slow");
        if page.has(&own, cx) {
            return page.click(&own, cx);
        }
        // A segment of `beals-widgets`.
        let id = ElementId::NamedChild(ElementId::Name(id.into()).into(), "Slow".into());
        page.update(cx, |window, cx| window.click(id, cx));
    }

    fn text(value: &str) -> Option<Value> {
        Some(Value::Str(value.to_owned()))
    }

    fn texts(values: &[&str]) -> Value {
        Value::List(values.iter().map(|v| Value::Str((*v).to_owned())).collect())
    }

    #[gpui_kit::test]
    fn a_click_flips_a_switch(cx: &mut TestAppContext) {
        for page in open(&Choices::default(), SaveMode::Draft, cx) {
            page.click("control:on", cx);
            assert_eq!(page.get("on", cx), Some(Value::Bool(true)));
            page.click("control:on", cx);
            assert_eq!(page.get("on", cx), Some(Value::Bool(false)));
        }
    }

    #[gpui_kit::test]
    fn a_dropdown_picks_and_clears(cx: &mut TestAppContext) {
        let value = Choices {
            maybe: Some(true),
            maybe_mode: Some(Mode::Slow),
            ..Choices::default()
        };
        for page in open(&value, SaveMode::Draft, cx) {
            let pick = |path: &str, keys: &[&str], cx: &mut TestAppContext| {
                page.click(path, cx);
                for key in keys {
                    page.press(key, cx);
                }
                page.press("enter", cx);
            };
            pick("control:mode", &["down"], cx);
            assert_eq!(page.get("mode", cx), text("slow"));
            assert_eq!(page.text("Mode", cx), "Slow");
            pick("control:maybe_mode", &["up", "up"], cx);
            assert_eq!(page.get("maybe_mode", cx), None);
            assert_eq!(page.text("Maybe mode", cx), "Not set");
            pick("control:maybe", &["down"], cx);
            assert_eq!(page.get("maybe", cx), Some(Value::Bool(false)));
            assert_eq!(page.text("Maybe", cx), "Off");
        }
    }

    #[gpui_kit::test]
    fn a_dropdown_follows_a_reset_without_a_write(cx: &mut TestAppContext) {
        let value = Choices {
            mode: Mode::Slow,
            ..Choices::default()
        };
        for page in open(&value, SaveMode::Each, cx) {
            assert_eq!(page.text("Mode", cx), "Slow");
            page.form
                .update(cx, |form, cx| form.reset(&key_path("mode"), cx));
            cx.run_until_parked();
            assert_eq!(page.text("Mode", cx), "Fast");
            assert_eq!(page.get("mode", cx), text("fast"));
            // The reset's own.
            assert_eq!(page.saves(), 1);
        }
    }

    #[gpui_kit::test]
    fn the_chosen_segment_stays_unless_the_setting_is_optional(cx: &mut TestAppContext) {
        for page in open(&Choices::default(), SaveMode::Draft, cx) {
            for _ in 0..2 {
                segment(&page, "segmented", cx);
                assert_eq!(page.get("segmented", cx), text("slow"));
            }
            segment(&page, "maybe_segmented", cx);
            assert_eq!(page.get("maybe_segmented", cx), text("slow"));
            segment(&page, "maybe_segmented", cx);
            assert_eq!(page.get("maybe_segmented", cx), None);
        }
    }

    #[gpui_kit::test]
    fn a_checkbox_keeps_the_order_of_the_others(cx: &mut TestAppContext) {
        let value = Choices {
            modes: vec![Mode::Other, Mode::Slow, Mode::Fast],
            ..Choices::default()
        };
        for page in open(&value, SaveMode::Draft, cx) {
            page.click("control:modes:slow", cx);
            assert_eq!(page.get("modes", cx), Some(texts(&["other", "fast"])));
            page.click("control:modes:slow", cx);
            assert_eq!(
                page.get("modes", cx),
                Some(texts(&["other", "fast", "slow"]))
            );
            let twice = texts(&["fast", "fast"]);
            page.form
                .update(cx, |form, cx| form.set(&key_path("modes"), twice, cx));
            assert!(!page.has("control:modes:fast", cx), "tags instead");
        }
    }

    #[gpui_kit::test]
    fn optional_checkboxes_say_that_they_are_not_set(cx: &mut TestAppContext) {
        for controls in both() {
            #[derive(Clone, Debug, Default, PartialEq, FileType)]
            struct Maybe {
                modes: Option<Vec<Mode>>,
            }
            let page = Page::open(&Maybe::default(), SaveMode::Draft, controls.clone(), cx);
            assert!(page.shows("Not set", cx));
            page.click("control:modes:slow", cx);
            assert!(!page.shows("Not set", cx));
        }
    }

    /// Presses the mouse at the right end of the slider, and says where.
    fn press_at_the_end(page: &Page, cx: &mut TestAppContext) -> Point<Pixels> {
        page.update(cx, |window, cx| {
            let bounds = window.find_by_label("Level").bounds();
            let end = point(bounds.right() - px(1.), bounds.center().y);
            window.pointer_down(end, MouseButton::Left, cx);
            end
        })
    }

    fn release(page: &Page, at: Point<Pixels>, cx: &mut TestAppContext) {
        page.update(cx, |window, cx| {
            window.pointer_up(at, MouseButton::Left, cx)
        });
    }

    #[gpui_kit::test]
    fn a_slider_saves_once_on_release(cx: &mut TestAppContext) {
        for controls in both() {
            let page = Page::open(&Level::default(), SaveMode::Each, controls.clone(), cx);
            let end = press_at_the_end(&page, cx);
            assert_eq!(page.get("level", cx), Some(Value::Int(0)));
            assert_eq!(page.saves(), 0);
            assert!(page.shows("10", cx), "follows the drag");
            release(&page, end, cx);
            assert_eq!(page.get("level", cx), Some(Value::Int(10)));
            assert_eq!(page.saves(), 1);
        }
    }

    #[gpui_kit::test]
    fn a_slider_writes_to_a_draft_while_held(cx: &mut TestAppContext) {
        for controls in both() {
            let page = Page::open(&Level::default(), SaveMode::Draft, controls.clone(), cx);
            let end = press_at_the_end(&page, cx);
            assert_eq!(page.get("level", cx), Some(Value::Int(10)));
            release(&page, end, cx);
            assert_eq!(page.saves(), 0);
        }
    }

    #[test]
    fn a_float_has_the_decimals_of_its_step() {
        assert_eq!(rounded(0.3, 0.1, 0.0), 0.3);
        assert_eq!(rounded(0.1 + 0.2, 0.01, 0.0), 0.3);
        assert_eq!(rounded(0.105, 0.007, 0.0), 0.105);
        assert_eq!(rounded(7.0, 1.0, 0.0), 7.0);
    }

    #[test]
    fn a_float_has_the_decimals_of_where_its_steps_start() {
        let stop = |range, value, step| number(&Shape::Float(range), value, step);
        assert_eq!(stop(0.5..=10.5, 1.5, 1.0), Value::Float(1.5));
        assert_eq!(stop(0.25..=1.25, 0.75, 0.5), Value::Float(0.75));
        // An `f32`'s range, without the digits that `f64` adds to it.
        let low = f64::from(0.1_f32);
        assert_eq!(stop(low..=1.0, 0.3, 0.1), Value::Float(0.3));
    }

    #[gpui_kit::test]
    fn a_slider_says_the_value_that_the_file_has(cx: &mut TestAppContext) {
        for controls in both() {
            let value = Level { level: 50 };
            let page = Page::open(&value, SaveMode::Draft, controls.clone(), cx);
            assert!(page.shows("50", cx));
        }
    }

    #[gpui_kit::test]
    fn a_colour_is_typed_or_picked(cx: &mut TestAppContext) {
        let seen: Rc<RefCell<Option<Entity<Kept<ColorPickerState>>>>> = Rc::default();
        let keep = seen.clone();
        let controls = Controls::new().at("accent", move |field, window, cx| {
            let drawn = colour(field, window, cx);
            // The same state as the control's: it has the same id.
            let kept = window.use_keyed_state(field.state_id("picker"), cx, |_, _| unreachable!());
            *keep.borrow_mut() = Some(kept);
            drawn
        });
        let page = Page::open(&Colours::default(), SaveMode::Draft, controls, cx);
        page.type_into("Accent", "#AABBCC", cx);
        assert_eq!(page.get("accent", cx), text("#AABBCC"));
        page.draw(cx);
        let kept = seen.borrow().clone().expect("the picker was drawn");
        let picker = kept.read_with(cx, |kept, _| kept.widget.clone());
        let shown = picker.read_with(cx, |picker, _| picker.value().map(hex));
        assert_eq!(shown.as_deref(), Some("#aabbcc"));
        page.update(cx, |window, cx| {
            picker.update(cx, |picker, cx| {
                picker.select_color(rgb(0x0011_2233).into(), window, cx);
            });
        });
        assert_eq!(page.get("accent", cx), text("#112233"));
    }

    /// The kit's picker, where a slider tells of its step before the input is told that it was left.
    #[gpui_kit::test]
    fn a_pick_is_newer_than_the_code_that_was_typed(cx: &mut TestAppContext) {
        for mode in [SaveMode::Draft, SaveMode::Each] {
            for is_read_only in [false, true] {
                let store = Memory::new(&Colours {
                    accent: "#ff0000".to_owned(),
                });
                let read_only = store.is_read_only.clone();
                let form = gpui_kit::AppContext::new(cx, |_| Form::new(store).save_mode(mode));
                let seen: Rc<RefCell<Option<Entity<ColorPickerState>>>> = Rc::default();
                let keep = seen.clone();
                let controls = Controls::new().at("accent", move |field, window, cx| {
                    let drawn = colour(field, window, cx);
                    *keep.borrow_mut() = Some(kit_picker(field, window, cx));
                    drawn
                });
                let page = Page::with_form(form, controls, cx);
                let picker = seen.borrow().clone().expect("the picker was drawn");
                page.update(cx, |_, cx| {
                    picker.update(cx, |picker, cx| picker.set_open(true, cx))
                });
                page.settle(cx);
                page.update(cx, |window, cx| {
                    let input = picker.read(cx).hex_input().clone();
                    input.update(cx, |input, cx| input.focus(window, cx));
                });
                page.press("ctrl-a", cx);
                page.update(cx, |window, cx| window.input("#0f0", cx));
                if is_read_only {
                    read_only.set(true);
                    page.form.update(cx, |form, cx| {
                        let same = form.saved().clone();
                        form.reload(same, cx);
                    });
                    page.draw(cx);
                }
                page.update(cx, |window, cx| {
                    picker.update(cx, |picker, cx| {
                        picker.update_color(rgb(0x0011_2233).into(), window, cx);
                    });
                });
                let now = if is_read_only { "#ff0000" } else { "#112233" };
                assert_eq!(page.get("accent", cx), text(now), "{mode:?}");
                page.update(cx, |window, cx| window.blur(cx));
                page.settle(cx);
                assert_eq!(page.get("accent", cx), text(now), "{mode:?}, left");
                let shown = picker.read_with(cx, |picker, _| picker.value().map(hex));
                assert_eq!(shown.as_deref(), Some(now), "{mode:?}");
            }
        }
    }

    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_picked_colour_is_saved_once(cx: &mut TestAppContext) {
        let controls = Controls::new().with_widgets();
        let page = Page::open(&Colours::default(), SaveMode::Each, controls, cx);
        page.type_into("Accent", "#ff0000", cx);
        page.press("enter", cx);
        let before = page.saves();
        page.click("picker:accent", cx);
        let id = |name: &str| {
            let picker = ElementId::Name("picker:accent".into());
            ElementId::NamedChild(picker.into(), name.to_owned().into())
        };
        let drag = |x: f32, down: bool, cx: &mut TestAppContext| {
            page.update(cx, |window, cx| {
                let hue = window.find(id("hue")).bounds();
                let at = point(hue.left() + hue.size.width * x, hue.center().y);
                match down {
                    true => window.pointer_down(at, MouseButton::Left, cx),
                    false => window.pointer_up(at, MouseButton::Left, cx),
                };
            });
        };
        drag(0.5, true, cx);
        assert_eq!(page.get("accent", cx), text("#ff0000"));
        assert_eq!(page.saves(), before);
        drag(0.5, false, cx);
        assert_ne!(page.get("accent", cx), text("#ff0000"));
        assert_eq!(page.saves(), before + 1);
    }

    /// Black is a colour like any other, and not the look of none.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_colour_that_is_not_set_is_not_black(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Maybe {
            #[file(custom = "colour")]
            accent: Option<String>,
        }
        for start in [None, Some("no colour".to_owned())] {
            for mode in [SaveMode::Draft, SaveMode::Each] {
                let controls = Controls::new().with_widgets();
                let value = Maybe {
                    accent: start.clone(),
                };
                let page = Page::open(&value, mode, controls, cx);
                page.update(cx, |window, _| window.find_by_label("Colour not set"));
                page.click("picker:accent", cx);
                let hex = ElementId::NamedChild(
                    ElementId::Name("picker:accent".into()).into(),
                    "hex".into(),
                );
                page.update(cx, |window, cx| window.click(hex, cx));
                page.press("ctrl-a", cx);
                page.update(cx, |window, cx| window.input("#000000", cx));
                page.press("enter", cx);
                assert_eq!(page.get("accent", cx), text("#000000"), "{mode:?}");
                page.update(cx, |window, _| window.find_by_label("Colour #000000"));
            }
        }
    }

    /// With the picker's panel still open: a slider that is held, a whole colour that is typed, and a short one.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_save_that_is_waited_for_has_the_colour_being_picked(cx: &mut TestAppContext) {
        for mode in [SaveMode::Draft, SaveMode::Each] {
            for (typed, wanted) in [
                (None, "#00ffff"),
                (Some("#00ff00"), "#00ff00"),
                (Some("#0f0"), "#00ff00"),
            ] {
                let value = Colours {
                    accent: "#ff0000".to_owned(),
                };
                let page = Page::open(&value, mode, Controls::new().with_widgets(), cx);
                page.click("picker:accent", cx);
                let id = |name: &str| {
                    let picker = ElementId::Name("picker:accent".into());
                    ElementId::NamedChild(picker.into(), name.to_owned().into())
                };
                page.update(cx, |window, cx| {
                    let part = if typed.is_some() { "hex" } else { "hue" };
                    let at = window.find(id(part)).bounds().center();
                    window.pointer_down(at, MouseButton::Left, cx);
                });
                if let Some(typed) = typed {
                    page.press("ctrl-a", cx);
                    page.update(cx, |window, cx| window.input(typed, cx));
                }
                let case = format!("{mode:?} typed: {typed:?}");
                assert_eq!(page.save_and_wait(cx), Some(Ok(())), "{case}");
                assert_eq!(page.get("accent", cx), text(wanted), "{case}");
                assert_eq!(page.saves(), 1, "{case}");
            }
        }
    }

    /// There is no release then, and no window for a handler.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_colour_is_kept_when_the_window_closes(cx: &mut TestAppContext) {
        for mode in [SaveMode::Draft, SaveMode::Each] {
            for typed in [false, true] {
                let controls = Controls::new().with_widgets();
                let value = Colours {
                    accent: "#ff0000".to_owned(),
                };
                let page = Page::open(&value, mode, controls, cx);
                page.click("picker:accent", cx);
                let id = |name: &str| {
                    let picker = ElementId::Name("picker:accent".into());
                    ElementId::NamedChild(picker.into(), name.to_owned().into())
                };
                page.update(cx, |window, cx| {
                    let part = window.find(id(if typed { "hex" } else { "hue" })).bounds();
                    window.pointer_down(part.center(), MouseButton::Left, cx);
                });
                if typed {
                    page.press("ctrl-a", cx);
                    page.update(cx, |window, cx| window.input("#00ff00", cx));
                }
                page.update(cx, |window, _| window.remove_window());
                cx.run_until_parked();
                let wanted = if typed { "#00ff00" } else { "#00ffff" };
                let case = format!("{mode:?} typed: {typed}");
                assert_eq!(page.get("accent", cx), text(wanted), "{case}");
                assert_eq!(page.saves(), usize::from(mode == SaveMode::Each), "{case}");
            }
        }
    }

    /// As with a text that is typed.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_colour_being_picked_stays_when_the_table_around_it_changes(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Look {
            #[file(custom = "colour")]
            accent: String,
            size: i64,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            look: Look,
        }
        let page = Page::open(
            &App::default(),
            SaveMode::Each,
            Controls::new().with_widgets(),
            cx,
        );
        page.click("picker:look.accent", cx);
        let picker = ElementId::Name("picker:look.accent".into());
        let hex = ElementId::NamedChild(picker.into(), "hex".into());
        page.update(cx, |window, cx| window.click(hex, cx));
        page.update(cx, |window, cx| window.input("#0f0", cx));
        let look = Look {
            size: 3,
            ..Look::default()
        };
        page.form.update(cx, |form, cx| {
            form.set(&key_path("look"), look.to_value(), cx);
        });
        page.draw(cx);
        assert_eq!(page.save_and_wait(cx), Some(Ok(())));
        assert_eq!(page.get("look.accent", cx), text("#00ff00"));
    }

    /// The picker is on for as long as its setting has pending input, also that of the text beside it.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_picker_shows_the_forms_colour_if_that_takes_none(cx: &mut TestAppContext) {
        let store = Memory::new(&Colours {
            accent: "#ff0000".to_owned(),
        });
        let is_read_only = store.is_read_only.clone();
        let form = gpui_kit::AppContext::new(cx, |_| Form::new(store).save_mode(SaveMode::Each));
        let page = Page::with_form(form, Controls::new().with_widgets(), cx);
        page.type_into("Accent", "#0000ff", cx);
        is_read_only.set(true);
        page.form.update(cx, |form, cx| {
            let same = form.saved().clone();
            form.reload(same, cx);
        });
        page.draw(cx);
        page.click("picker:accent", cx);
        let picker = ElementId::Name("picker:accent".into());
        let hex = ElementId::NamedChild(picker.into(), "hex".into());
        page.update(cx, |window, cx| window.click(hex, cx));
        page.press("ctrl-a", cx);
        page.update(cx, |window, cx| window.input("#00ff00", cx));
        page.press("enter", cx);
        page.draw(cx);
        page.update(cx, |window, _| window.find_by_label("Colour #FF0000"));
    }

    /// A draft takes a colour while it is typed, but not while the form is read-only.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_colour_typed_in_a_read_only_form_is_written_once_it_can_be(cx: &mut TestAppContext) {
        let store = Memory::new(&Colours {
            accent: "#ff0000".to_owned(),
        });
        let is_read_only = store.is_read_only.clone();
        let form = gpui_kit::AppContext::new(cx, |_| Form::new(store));
        let page = Page::with_form(form, Controls::new().with_widgets(), cx);
        let set_read_only = |on: bool, cx: &mut TestAppContext| {
            is_read_only.set(on);
            page.form.update(cx, |form, cx| {
                let same = form.saved().clone();
                form.reload(same, cx);
            });
            page.draw(cx);
        };
        page.click("picker:accent", cx);
        let picker = ElementId::Name("picker:accent".into());
        let hex = ElementId::NamedChild(picker.into(), "hex".into());
        page.update(cx, |window, cx| window.click(hex, cx));
        page.press("ctrl-a", cx);
        page.update(cx, |window, cx| window.input("#00ff0", cx));
        set_read_only(true, cx);
        page.update(cx, |window, cx| window.input("0", cx));
        assert_eq!(page.get("accent", cx), text("#ff0000"));
        set_read_only(false, cx);
        page.press("enter", cx);
        assert_eq!(page.get("accent", cx), text("#00ff00"));
    }

    /// Also if it is one that was picked here before, and that a discard or the file took away since.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_newer_colour_wins_over_one_being_picked(cx: &mut TestAppContext) {
        for mode in [SaveMode::Draft, SaveMode::Each] {
            let value = Colours {
                accent: "#0000ff".to_owned(),
            };
            let page = Page::open(&value, mode, Controls::new().with_widgets(), cx);
            page.click("picker:accent", cx);
            let type_in = |typed: &str, cx: &mut TestAppContext| {
                let picker = ElementId::Name("picker:accent".into());
                let hex = ElementId::NamedChild(picker.into(), "hex".into());
                page.update(cx, |window, cx| window.click(hex, cx));
                page.press("ctrl-a", cx);
                page.update(cx, |window, cx| window.input(typed, cx));
            };
            type_in("#ff0000", cx);
            page.press("enter", cx);
            assert_eq!(page.get("accent", cx), text("#ff0000"), "{mode:?}");
            page.form.update(cx, |form, cx| match mode {
                SaveMode::Draft => form.discard(cx),
                SaveMode::Each => {
                    let blue = Value::Str("#0000ff".to_owned());
                    form.reload(Value::Table(vec![("accent".to_owned(), blue)]), cx);
                }
            });
            page.draw(cx);
            assert_eq!(page.get("accent", cx), text("#0000ff"), "{mode:?}");
            type_in("#0f0", cx);
            page.form.update(cx, |form, cx| {
                form.set(&key_path("accent"), Value::Str("#ff0000".to_owned()), cx);
            });
            page.draw(cx);
            assert_eq!(page.save_and_wait(cx), Some(Ok(())), "{mode:?}");
            assert_eq!(page.get("accent", cx), text("#ff0000"), "{mode:?}");
        }
    }

    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_colour_that_was_given_up_does_not_come_back(cx: &mut TestAppContext) {
        #[derive(Clone, Copy, Debug)]
        enum By {
            Discard,
            Set,
            Reset,
        }
        for mode in [SaveMode::Draft, SaveMode::Each] {
            for by in [By::Discard, By::Set, By::Reset] {
                let typed = [None, Some("#00ff00"), Some("#0f0")];
                for (typed, at_once) in typed.into_iter().flat_map(|t| [(t, false), (t, true)]) {
                    let value = Colours {
                        accent: "#ff0000".to_owned(),
                    };
                    let page = Page::open(&value, mode, Controls::new().with_widgets(), cx);
                    page.click("picker:accent", cx);
                    let id = |name: &str| {
                        let picker = ElementId::Name("picker:accent".into());
                        ElementId::NamedChild(picker.into(), name.to_owned().into())
                    };
                    page.update(cx, |window, cx| {
                        let part = if typed.is_some() { "hex" } else { "hue" };
                        let at = window.find(id(part)).bounds().center();
                        window.pointer_down(at, MouseButton::Left, cx);
                    });
                    if let Some(typed) = typed {
                        page.press("ctrl-a", cx);
                        page.update(cx, |window, cx| window.input(typed, cx));
                    }
                    let form = page.form.clone();
                    let give_up = move |cx: &mut gpui_kit::App| {
                        form.update(cx, |form, cx| match by {
                            By::Discard => form.discard(cx),
                            By::Set => {
                                form.set(&key_path("accent"), Value::Str("#0000ff".into()), cx)
                            }
                            By::Reset => form.reset(&key_path("accent"), cx),
                        });
                    };
                    // No frame comes between.
                    if at_once {
                        page.update(cx, |window, cx| {
                            give_up(cx);
                            window.remove_window();
                        });
                    } else {
                        cx.update(give_up);
                        gpui_kit::AppContext::update_window(cx, page.handle(), |_, window, _| {
                            window.remove_window()
                        })
                        .unwrap();
                    }
                    cx.run_until_parked();
                    let wanted = match by {
                        By::Discard => "#ff0000",
                        By::Set => "#0000ff",
                        By::Reset => "",
                    };
                    let case = format!("{mode:?} {by:?} typed: {typed:?} at once: {at_once}");
                    assert_eq!(page.get("accent", cx), text(wanted), "{case}");
                }
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Writing {
        name: String,
        on: bool,
        maybe: Option<bool>,
        #[file(custom = "segmented")]
        segmented: Mode,
        modes: Vec<Mode>,
        #[file(custom = "slider", range = 0..=10)]
        level: i64,
        #[file(custom = "colour")]
        accent: String,
        words: Vec<String>,
        count: i64,
    }

    impl Default for Writing {
        fn default() -> Self {
            Writing {
                name: String::new(),
                on: false,
                maybe: None,
                segmented: Mode::Fast,
                modes: Vec::new(),
                level: 0,
                accent: "#ff0000".to_owned(),
                words: Vec::new(),
                count: 0,
            }
        }
    }

    /// A press on a control need not take the focus from an input, so the input would keep its text to itself.
    #[gpui_kit::test]
    fn pending_input_is_saved_with_the_next_change(cx: &mut TestAppContext) {
        type Act = fn(&Page, &mut TestAppContext);
        let acts: [(&str, Act); 7] = [
            ("on", |page, cx| page.click("control:on", cx)),
            ("maybe", |page, cx| {
                page.click("control:maybe", cx);
                page.press("down", cx);
                page.press("enter", cx);
            }),
            ("segmented", |page, cx| segment(page, "segmented", cx)),
            ("modes", |page, cx| page.click("control:modes:slow", cx)),
            ("level", |page, cx| {
                let end = press_at_the_end(page, cx);
                release(page, end, cx);
            }),
            ("words", |page, cx| page.click("remove:words:0", cx)),
            ("count", |page, cx| page.click("reset:count", cx)),
        ];
        let value = Writing {
            words: vec!["a".to_owned()],
            count: 5,
            ..Writing::default()
        };
        for (index, controls) in both().into_iter().enumerate() {
            for (path, act) in acts {
                let page = Page::open(&value, SaveMode::Each, controls.clone(), cx);
                let before = page.get(path, cx);
                page.type_into("Name", "typed", cx);
                assert_eq!(page.get("name", cx), text(""));
                act(&page, cx);
                let case = format!("{path}, set {index}");
                assert_ne!(page.get(path, cx), before, "{case}");
                assert_eq!(page.get("name", cx), text("typed"), "{case}");
                let sent = page.sent.borrow().last().cloned();
                let draft = page
                    .form
                    .read_with(cx, |form, _| form.get(&beals_config::KeyPath::default()));
                assert_eq!(sent, draft, "{case}");
            }
        }
    }

    /// The reset is about what is pending too.
    #[gpui_kit::test]
    fn a_reset_does_not_bring_back_pending_input(cx: &mut TestAppContext) {
        for controls in both() {
            let value = Writing {
                count: 5,
                ..Writing::default()
            };
            let page = Page::open(&value, SaveMode::Each, controls, cx);
            page.type_into("Count", "7", cx);
            page.click("reset:count", cx);
            assert_eq!(page.get("count", cx), Some(Value::Int(0)));
        }
    }

    /// An app with a form per profile draws each at the same place.
    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn another_form_at_the_same_place_has_its_own_controls(cx: &mut TestAppContext) {
        use gpui_kit::{
            AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div,
        };
        struct Shown(Rc<RefCell<Entity<Form>>>);
        impl Render for Shown {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let form = self.0.borrow().clone();
                let controls = Controls::new().with_widgets();
                let tree = controls.tree(form.read(cx).shape());
                let rows = tree.items().map(|(_, item)| {
                    let field = SettingField::new(&form, item, &controls);
                    crate::settings::row(&field, Default::default(), window, cx)
                });
                let rows: Vec<_> = rows.collect();
                div().size_full().children(rows)
            }
        }
        let mut make = |accent: &str| {
            let store = Memory::new(&Writing {
                accent: accent.to_owned(),
                ..Writing::default()
            });
            cx.new(|_| Form::new(store).save_mode(SaveMode::Each))
        };
        let (one, two) = (make("#ff0000"), make("#0000ff"));
        let shown = Rc::new(RefCell::new(one.clone()));
        let drawn = shown.clone();
        let (page, _) = Page::with_view(one.clone(), cx, move |_, cx| cx.new(|_| Shown(drawn)));
        page.click("picker:accent", cx);
        let hue = |cx: &mut TestAppContext| {
            page.update(cx, |window, _| {
                let picker = ElementId::Name("picker:accent".into());
                let id = ElementId::NamedChild(picker.into(), "hue".into());
                window.try_find(id).map(|hue| hue.bounds().center())
            })
        };
        let at = hue(cx).expect("the picker is open");
        page.update(cx, |window, cx| {
            window.pointer_down(at, MouseButton::Left, cx)
        });
        *shown.borrow_mut() = two.clone();
        page.draw(cx);
        assert_eq!(hue(cx), None, "the other form's is closed");
        page.update(cx, |window, cx| {
            window.pointer_up(at, MouseButton::Left, cx)
        });
        let accent = |form: &Entity<Form>, cx: &mut TestAppContext| {
            form.read_with(cx, |form, _| form.get(&key_path("accent")))
        };
        assert_eq!(accent(&two, cx), text("#0000ff"));
        // The dropdown too.
        page.click("control:maybe", cx);
        *shown.borrow_mut() = one.clone();
        page.draw(cx);
        page.press("down", cx);
        page.press("enter", cx);
        assert_eq!(page.get("maybe", cx), None);
    }

    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn an_apps_control_wins_over_the_widgets(cx: &mut TestAppContext) {
        use gpui_kit::{InteractiveElement, ParentElement, TestSupportExt};
        let own =
            |_: &crate::settings::SettingField, _: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
                gpui_kit::div().id("own").test_support().child("own")
            };
        let kind = crate::settings::ShapeKind::Bool;
        // In either order.
        for controls in [
            Controls::new().with_widgets().for_kind(kind, own),
            Controls::new().for_kind(kind, own).with_widgets(),
        ] {
            let page = Page::open(&Choices::default(), SaveMode::Draft, controls, cx);
            assert!(!page.has("control:on", cx));
            assert!(page.has("control:mode", cx));
        }
    }
}
