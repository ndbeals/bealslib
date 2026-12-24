//! Inputs for texts and numbers.

use std::rc::Rc;

use beals_config::{Presence, Shape, Value};
use gpui_kit::base::step_value;
use gpui_kit::component::input::{
    InputMode, InputState, MaskPattern, NumberInput, NumberInputEvent, NumberStep, Textarea,
};
use gpui_kit::component::{ActiveTheme, Disableable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{AnyElement, App, AppContext, IntoElement, ParentElement, Styled, Window, div};

use super::SettingField;
use crate::settings::Item;
use crate::settings::parts::Field;
use crate::settings::pending::TextInput;

pub fn text(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    line(field, false, window, cx)
}

pub fn password(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    line(field, true, window, cx)
}

pub fn multiline(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let input = field.text_area("input", reader(field.item()), shown, window, cx);
    #[cfg(feature = "widgets")]
    if field.controls.draws_widgets() {
        return beals_widgets::TextArea::new(&input)
            .name(field.item().title.clone())
            .disabled(field.read_only(cx))
            .into_any_element();
    }
    Textarea::new(&input)
        .aria_label(field.item().title.clone())
        .disabled(field.read_only(cx))
        .w_full()
        .into_any_element()
}

pub fn number(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let item = field.item();
    let (min, max) = limits(&item.shape);
    let step = step(item);
    let state = window.use_keyed_state(field.state_id("input"), cx, |window, cx| {
        let input = cx.new(|cx| {
            // No number mask: it would swallow what isn't a number instead of saying why, and change a number
            // outside the range on leaving. The bounds then only stop the steps.
            let mut input = InputState::new(window, cx).mask_pattern(MaskPattern::None);
            // Without a step of its own, the input reports each one: a step is written at once.
            input.set_step(None::<NumberStep>, window, cx);
            input.set_min(min, window, cx);
            input.set_max(max, window, cx);
            input
        });
        let steps = cx.subscribe_in(
            &input,
            window,
            move |this: &mut TextInput<InputMode>,
                  _,
                  NumberInputEvent::Step(action): &NumberInputEvent,
                  window,
                  cx| {
                if let Some(next) = step_value(&this.text, *action, step, min, max) {
                    this.enter(next, window, cx);
                }
            },
        );
        let mut input = TextInput::of_value(field, input, reader(item), shown, window, cx);
        input.subscriptions.push(steps);
        input
    });
    #[cfg(feature = "widgets")]
    if field.controls.draws_widgets() {
        // For the arrow keys and what a screen reader is told. Neither app has buttons for the steps.
        let input = &state.read(cx).input;
        let shown = beals_widgets::NumberField::new(input)
            .disabled(field.read_only(cx))
            .when_some(item.hints.unit, beals_widgets::NumberField::unit);
        return gpui_kit::base::NumberInput::new(input)
            .accessibility_label(item.title.clone())
            .disabled(field.read_only(cx))
            .stepper(false)
            .input(shown)
            .w_40()
            .max_w_full()
            .into_any_element();
    }
    let muted = cx.theme().muted_foreground;
    NumberInput::new(&state.read(cx).input)
        .accessibility_label(item.title.clone())
        .disabled(field.read_only(cx))
        .when_some(item.hints.unit, |input, unit| {
            input.suffix(div().text_sm().text_color(muted).child(unit))
        })
        .w_40()
        .max_w_full()
        .into_any_element()
}

/// The number or text that `text` is for this shape, or why it is none.
pub(super) fn parse(shape: &Shape, text: &str) -> Result<Value, String> {
    match shape {
        Shape::Str(_) => Ok(Value::Str(text.to_owned())),
        Shape::Int(_) => {
            let number = text.trim().parse().map(Value::Int);
            number.map_err(|_| "not a whole number".to_owned())
        }
        Shape::Float(_) => {
            let number = text.trim().parse().ok().filter(|n: &f64| n.is_finite());
            number
                .map(Value::Float)
                .ok_or_else(|| "not a number".to_owned())
        }
        _ => Err("not a text or a number".to_owned()),
    }
}

fn line(field: &SettingField, password: bool, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = window.use_keyed_state(field.state_id("input"), cx, |window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx).masked(password));
        TextInput::of_value(field, input, reader(field.item()), shown, window, cx)
    });
    let title = field.item().title.clone();
    let input = Field::new(
        field.id("control"),
        title,
        &state.read(cx).input,
        &field.controls,
    )
    .disabled(field.read_only(cx))
    .password(password);
    div().w_64().max_w_full().child(input).into_any_element()
}

/// What one step adds or takes away.
pub(super) fn step(item: &Item) -> f64 {
    let step = item.hints.step.unwrap_or_else(|| match &item.shape {
        Shape::Float(range) => {
            let width = range.end() - range.start();
            if width > 0.0 && width <= 1e6 {
                // Without the digits that an `f32`'s range or the division add, or each step shows them.
                let step = width / 100.0;
                format!("{step:.5e}").parse().unwrap_or(step)
            } else {
                0.1
            }
        }
        _ => 1.0,
    });
    match item.shape {
        Shape::Int(_) => step.round().max(1.0),
        _ => step,
    }
}

/// Where the steps stop. A type's own limits are no range that anyone chose.
fn limits(shape: &Shape) -> (Option<f64>, Option<f64>) {
    let (min, max) = match shape {
        Shape::Int(range) => (*range.start() as f64, *range.end() as f64),
        Shape::Float(range) => (*range.start(), *range.end()),
        _ => return (None, None),
    };
    let real = |limit: &f64| limit.abs() < 1e15;
    (Some(min).filter(real), Some(max).filter(real))
}

/// The shortest form, without an exponent. An `f32`'s value shows as the `f32`: `0.1`, not `0.10000000149`.
pub(super) fn float_text(number: f64) -> String {
    let short = number as f32;
    // Not for whole numbers: a large one as an `f32` shows other digits.
    if number.fract() != 0.0 && f64::from(short) == number {
        short.to_string()
    } else {
        number.to_string()
    }
}

/// What makes the setting's value of an input's text.
fn reader(item: &Rc<Item>) -> impl Fn(&str) -> Result<Option<Value>, String> + 'static {
    let item = item.clone();
    move |text| {
        let is_number = matches!(item.shape, Shape::Int(_) | Shape::Float(_));
        let is_empty = text.is_empty() || is_number && text.trim().is_empty();
        if is_empty && item.presence == Presence::Optional {
            return Ok(None);
        }
        if is_empty && is_number {
            return Err("enter a number".to_owned());
        }
        parse(&item.shape, text).map(Some)
    }
}

/// What the input shows of a value.
fn shown(value: Option<&Value>) -> String {
    match value {
        Some(Value::Str(text)) => text.clone(),
        Some(Value::Int(number)) => number.to_string(),
        Some(Value::Float(number)) => float_text(*number),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use beals_config::{FileType, Shape, StrRule, Value};
    use gpui_kit::test::{TestQueryExt, TestWindowExt};
    use gpui_kit::{
        AppContext, Context, Entity, IntoElement, Render, Role, TestAppContext, Window,
    };

    use super::{float_text, limits, parse, step};
    use crate::settings::testing::{Memory, Page, both};
    use crate::settings::{
        Controls, Descriptions, Form, SaveMode, SettingField, Tree, key_path, row,
    };

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Settings {
        name: String,
        #[file(range = 1..=50)]
        delay: i64,
        size: Option<i64>,
    }

    impl Default for Settings {
        fn default() -> Self {
            Settings {
                name: "me".into(),
                delay: 5,
                size: None,
            }
        }
    }

    /// One number, so that there is one input and one button of each kind.
    #[derive(Clone, Debug, PartialEq, FileType)]
    struct One {
        #[file(range = 1..=50)]
        delay: i64,
    }

    impl Default for One {
        fn default() -> Self {
            One { delay: 5 }
        }
    }

    fn open(controls: Controls, mode: SaveMode, cx: &mut TestAppContext) -> Page {
        Page::open(&Settings::default(), mode, controls, cx)
    }

    fn name(text: &str) -> Option<Value> {
        Some(Value::Str(text.into()))
    }

    /// The text of the only input. A number's has no label of its own.
    fn only_input(page: &Page, cx: &mut TestAppContext) -> String {
        page.update(cx, |window, _| {
            let inputs = window.find_all_by_role(Role::TextInput);
            assert_eq!(inputs.len(), 1);
            inputs[0].value().unwrap_or_default().to_owned()
        })
    }

    #[test]
    fn a_text_is_a_value_of_its_shape_or_it_says_why_not() {
        let int = Shape::Int(1..=50);
        // The form checks the range.
        assert_eq!(parse(&int, " 99 "), Ok(Value::Int(99)));
        for bad in ["1,5", "1.5", "abc", "", "9223372036854775808"] {
            assert_eq!(parse(&int, bad), Err("not a whole number".into()), "{bad}");
        }
        let float = Shape::Float(0.0..=1.0);
        assert_eq!(parse(&float, "2.5"), Ok(Value::Float(2.5)));
        for bad in ["1,5", "inf", "nan", "1e400", "-"] {
            assert_eq!(parse(&float, bad), Err("not a number".into()), "{bad}");
        }
        let text = Shape::Str(StrRule::default());
        assert_eq!(parse(&text, " a "), Ok(Value::Str(" a ".into())));
    }

    #[test]
    fn a_step_fits_the_number() {
        let tree = Tree::new(&One::shape());
        let mut item = (**tree.items().next().unwrap().1).clone();
        assert_eq!(step(&item), 1.0);
        item.hints.step = Some(0.4);
        assert_eq!(step(&item), 1.0);
        item.hints.step = Some(2.6);
        assert_eq!(step(&item), 3.0);
        item.shape = Shape::Float(0.0..=2.0);
        assert_eq!(step(&item), 2.6);
        item.hints.step = None;
        assert_eq!(step(&item), 0.02);
        item.shape = Shape::Float(f64::from(0.1_f32)..=f64::from(0.7_f32));
        assert_eq!(step(&item), 0.006);
        item.shape = Shape::Float(f64::MIN..=f64::MAX);
        assert_eq!(step(&item), 0.1);
    }

    #[test]
    fn a_types_own_limits_do_not_stop_steps() {
        assert_eq!(limits(&Shape::Int(1..=50)), (Some(1.0), Some(50.0)));
        assert_eq!(limits(&Shape::Int(i64::MIN..=i64::MAX)), (None, None));
        let whole = f64::from(f32::MIN)..=f64::from(f32::MAX);
        assert_eq!(limits(&Shape::Float(whole)), (None, None));
    }

    #[test]
    fn a_float_shows_in_its_shortest_form() {
        assert_eq!(float_text(f64::from(0.1_f32)), "0.1");
        assert_eq!(float_text(0.1), "0.1");
        assert_eq!(float_text(2.0), "2");
        assert_eq!(float_text(1_073_741_824.0), "1073741824");
        assert_eq!(float_text(1e-7), "0.0000001");
    }

    #[gpui_kit::test]
    fn typing_changes_a_draft_at_once(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, SaveMode::Draft, cx);
            page.type_into("Name", "you", cx);
            assert_eq!(page.get("name", cx), name("you"));
            page.type_into("Delay", "99", cx);
            assert_eq!(page.get("delay", cx), Some(Value::Int(99)));
            page.blur(cx);
            // Out of the range stays as typed, with the message.
            assert_eq!(page.get("delay", cx), Some(Value::Int(99)));
            assert!(page.shows("Must be 1 to 50", cx));
        }
    }

    #[gpui_kit::test]
    fn another_window_in_front_does_not_rewrite_a_typed_number(cx: &mut TestAppContext) {
        for controls in both() {
            #[derive(Clone, Debug, Default, PartialEq, FileType)]
            struct Ratio {
                ratio: f32,
            }
            let page = Page::open(&Ratio::default(), SaveMode::Draft, controls.clone(), cx);
            page.type_into("Ratio", "1.", cx);
            page.switch_away(cx);
            assert_eq!(only_input(&page, cx), "1.");
            page.update(cx, |window, cx| window.input("5", cx));
            assert_eq!(page.get("ratio", cx), Some(Value::Float(1.5)));
        }
    }

    /// The name's row, of the form that is in there.
    struct Profile(Rc<RefCell<Entity<Form>>>);

    impl Render for Profile {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let form = self.0.borrow().clone();
            let tree = Tree::new(form.read(cx).shape());
            let (_, item) = tree.items().next().unwrap();
            let field = SettingField::new(&form, item, &Controls::new());
            row(&field, Descriptions::Below, window, cx)
        }
    }

    /// An app's control can add a button that writes to the same setting.
    #[gpui_kit::test]
    fn a_button_beside_an_input_wins_over_what_was_typed_before(cx: &mut TestAppContext) {
        use gpui_kit::ParentElement;
        use gpui_kit::component::button::Button;
        for controls in crate::settings::testing::both() {
            let controls = controls.at("name", |field, window, cx| {
                let control = field.default_control(window, cx);
                let field = field.clone();
                let button = Button::new("suggest");
                let button = button.on_click(move |_, _, cx| field.write(&"Desk".to_owned(), cx));
                gpui_kit::div().child(button).child(control)
            });
            let page = Page::open(&Settings::default(), SaveMode::Each, controls, cx);
            page.type_into("Name", "typed", cx);
            page.click("suggest", cx);
            assert_eq!(page.get("name", cx), name("Desk"));
            assert_eq!(page.text("Name", cx), "Desk");
            page.blur(cx);
            assert_eq!(page.get("name", cx), name("Desk"));
        }
    }

    /// An app with a form per profile draws each at the same place.
    #[gpui_kit::test]
    fn another_form_at_the_same_place_has_its_own_text(cx: &mut TestAppContext) {
        let make = |name: &str, cx: &mut TestAppContext| {
            let store = Memory::new(&Settings {
                name: name.into(),
                ..Settings::default()
            });
            cx.new(|_| Form::new(store))
        };
        let (one, two) = (make("one", cx), make("two", cx));
        let shown = Rc::new(RefCell::new(one.clone()));
        let drawn = shown.clone();
        let (page, _) = Page::with_view(one.clone(), cx, move |_, cx| cx.new(|_| Profile(drawn)));
        assert_eq!(page.text("Name", cx), "one");
        *shown.borrow_mut() = two.clone();
        page.draw(cx);
        assert_eq!(page.text("Name", cx), "two");
        page.type_into("Name", "three", cx);
        let name_of = |form: &Entity<Form>, cx: &mut TestAppContext| {
            form.read_with(cx, |form, _| form.get(&key_path("name")))
        };
        assert_eq!(name_of(&one, cx), name("one"));
        assert_eq!(name_of(&two, cx), name("three"));
    }

    #[gpui_kit::test]
    fn a_reload_leaves_a_focused_input_alone_and_a_reset_does_not(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, SaveMode::Draft, cx);
            page.click_label("Name", cx);
            let new = Settings {
                name: "they".into(),
                ..Settings::default()
            };
            page.form
                .update(cx, |form, cx| form.reload(new.to_value(), cx));
            page.draw(cx);
            assert_eq!(page.text("Name", cx), "me");
            page.blur(cx);
            assert_eq!(page.text("Name", cx), "they");
            assert_eq!((page.get("name", cx), page.saves()), (name("they"), 0));
            page.type_into("Name", "you", cx);
            page.form
                .update(cx, |form, cx| form.reset(&key_path("name"), cx));
            page.draw(cx);
            assert_eq!(page.text("Name", cx), "me");
        }
    }

    #[gpui_kit::test]
    fn emptying_an_optional_number_clears_it(cx: &mut TestAppContext) {
        for controls in both() {
            let value = Settings {
                size: Some(3),
                ..Settings::default()
            };
            let page = Page::open(&value, SaveMode::Draft, controls.clone(), cx);
            page.type_into("Size", "", cx);
            assert_eq!(page.get("size", cx), None);
            assert!(!page.has("problem:size", cx));
        }
    }

    #[gpui_kit::test]
    fn a_step_is_written_at_once(cx: &mut TestAppContext) {
        for controls in both() {
            let page = Page::open(&One::default(), SaveMode::Each, controls.clone(), cx);
            // `beals-widgets` has the keys only.
            if page.has("increment", cx) {
                page.click("increment", cx);
            } else {
                page.click_label("Delay", cx);
                page.press("up", cx);
            }
            assert_eq!(
                (page.get("delay", cx), page.saves()),
                (Some(Value::Int(6)), 1)
            );
            page.press("up", cx);
            assert_eq!(
                (page.get("delay", cx), page.saves()),
                (Some(Value::Int(7)), 2)
            );
            assert_eq!(only_input(&page, cx), "7");
        }
    }

    #[gpui_kit::test]
    fn a_password_and_several_lines_are_typed(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Texts {
            #[file(custom = "password")]
            secret: String,
            #[file(custom = "multiline")]
            notes: String,
        }
        for controls in both() {
            let page = Page::open(&Texts::default(), SaveMode::Draft, controls, cx);
            page.type_into("Secret", "abc", cx);
            assert_eq!(page.get("secret", cx), name("abc"));
            page.type_into("Notes", "one", cx);
            page.press("enter", cx);
            page.update(cx, |window, cx| window.input("two", cx));
            assert_eq!(page.get("notes", cx), name("one\ntwo"));
        }
    }
}
