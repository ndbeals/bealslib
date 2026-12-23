//! Short lists, and what has no control.

use beals_config::{Presence, Shape, Value};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, Size, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext, Context, ElementId, Entity, Focusable, IntoElement, ParentElement,
    Styled, Subscription, Window, div,
};

use super::SettingField;
use crate::settings::FormEvent;
use crate::settings::form::WriteTyped;
use crate::settings::parts::{Button, Field, Kind, tag};
use crate::settings::values::resolved;

/// The input for a new entry.
struct NewEntry {
    input: Entity<InputState>,
    /// What the input was last given.
    placeholder: &'static str,
    _subscriptions: [Subscription; 4],
}

impl NewEntry {
    fn new(field: &SettingField, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // A refused text comes back when the row was off the page meanwhile.
        let refused = field.problem(cx).and_then(|problem| problem.text);
        let input =
            cx.new(|cx| InputState::new(window, cx).default_value(refused.unwrap_or_default()));
        let own = field.clone();
        let typed = cx.subscribe_in(
            &input,
            window,
            move |_, input, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => enter(&own, input, window, cx),
                // Another app coming to the front blurs too, but the input keeps the focus then.
                InputEvent::Blur if !input.read(cx).focus_handle(cx).is_focused(window) => {
                    enter(&own, input, window, cx);
                }
                _ => {}
            },
        );
        let own = field.clone();
        let restored = cx.subscribe_in(
            field.form(),
            window,
            move |entry: &mut Self, _, event: &FormEvent, window, cx| {
                if let FormEvent::Restored(path) = event
                    && own.is_in(path, cx)
                {
                    let input = &entry.input;
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            },
        );
        let own = field.clone();
        let asked = cx.subscribe_in(
            field.form(),
            window,
            move |entry: &mut Self, _, _: &WriteTyped, window, cx| {
                enter(&own, &entry.input, window, cx);
            },
        );
        let own = field.clone();
        // The page changed or the window closed under it, which is no blur that counts above.
        let dropped = cx.on_release(move |entry: &mut Self, cx| {
            let text = entry.input.read(cx).value().to_string();
            add(&own, &text, cx);
        });
        NewEntry {
            input,
            placeholder: "",
            _subscriptions: [typed, restored, asked, dropped],
        }
    }
}

fn entries(field: &SettingField, cx: &App) -> Vec<Value> {
    match field.value(cx) {
        Some(Value::List(entries)) => entries,
        _ => Vec::new(),
    }
}

/// Adds what is typed. A text that is no value stays, with the reason.
fn enter(field: &SettingField, input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    let text = input.read(cx).value().to_string();
    if add(field, &text, cx) {
        input.update(cx, |input, cx| input.set_value("", window, cx));
    }
}

/// Adds `text` to the end of the list, or keeps it as a refused one. Whether it was added.
fn add(field: &SettingField, text: &str, cx: &mut App) -> bool {
    if field.read_only(cx) {
        return false;
    }
    let text = text.trim().to_owned();
    if text.is_empty() {
        // A refused text that was deleted takes its problem with it, or it would hold up saving.
        if field.problem(cx).is_some_and(|p| p.text.is_some()) {
            match field.value(cx) {
                Some(value) => field.set(value, cx),
                None => field.clear(cx),
            }
        }
        return false;
    }
    let Shape::List { item, .. } = &field.item().shape else {
        return false;
    };
    let value = match resolved(item).0 {
        Shape::Choice { .. } => Ok(Value::Str(text.clone())),
        shape => super::text::parse(&shape, &text),
    };
    match value {
        Ok(value) => {
            let mut list = entries(field, cx);
            list.push(value);
            field.set(Value::List(list), cx);
            true
        }
        Err(message) => {
            field.refuse(text, message, cx);
            false
        }
    }
}

/// An entry's text. A wrong file can have entries that have none.
fn shown(value: &Value) -> String {
    match value {
        Value::Str(text) => text.clone(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => super::text::float_text(*number),
        _ => "?".to_owned(),
    }
}

pub fn tags(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let entry = window.use_keyed_state(field.state_id("input"), cx, |window, cx| {
        NewEntry::new(field, window, cx)
    });
    let input = entry.read(cx).input.clone();
    let disabled = field.read_only(cx);
    let item = field.item();
    // An optional list that isn't set is not an empty one, and a reset or an entry changes which it is.
    let placeholder = match field.value(cx) {
        None if item.presence == Presence::Optional => "Not set",
        _ => item.hints.placeholder.unwrap_or("Add"),
    };
    if entry.read(cx).placeholder != placeholder {
        input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
        });
        entry.update(cx, |entry, _| entry.placeholder = placeholder);
    }
    let tags = entries(field, cx).into_iter().enumerate();
    let tags = tags.map(|(index, value)| {
        let text = shown(&value);
        let id = ElementId::Name(format!("remove:{}:{index}", item.path).into());
        let (field, controls) = (field.clone(), field.controls.clone());
        tag(id, text, disabled, &controls, move |cx| {
            // Read now: leaving the input for this button may have added an entry.
            let mut list = entries(&field, cx);
            if index < list.len() {
                list.remove(index);
                let refused = field.problem(cx);
                field.set(Value::List(list), cx);
                // The refused text is still in the input, so it keeps its reason: without one, it would be
                // refused again when the row leaves the page, and hold up saving unseen.
                if let Some(problem) = refused
                    && let Some(text) = problem.text
                {
                    field.refuse(text, problem.message, cx);
                }
            }
        })
    });
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_2()
        .children(tags)
        .child(
            div().w_64().max_w_full().child(
                Field::new(
                    field.id("control"),
                    format!("Add to {}", item.title),
                    &input,
                    &field.controls,
                )
                .disabled(disabled),
            ),
        )
        .into_any_element()
}

pub fn in_file(field: &SettingField, _: &mut Window, cx: &mut App) -> AnyElement {
    let note = div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child("Edited in the file");
    // Not disabled when read-only: the file is then the place to change it.
    let button = field.open_file().cloned().map(|open| {
        let item = field.item().clone();
        Button::new(field.id("open"), Kind::Outline, &field.controls)
            .with_size(Size::Medium)
            .label("Open file")
            .name(item.title.clone())
            .on_click(move |_, window, cx| open(&item.path, window, cx))
    });
    h_flex()
        .flex_wrap()
        .gap_2()
        .child(note)
        .children(button)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use beals_config::{FileType, Value};
    use gpui_kit::TestAppContext;
    use gpui_kit::test::{TestQueryExt, TestWindowExt};

    use crate::settings::testing::{Page, both};
    use crate::settings::{Controls, SaveMode, key_path};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Settings {
        words: Vec<String>,
        numbers: Vec<i64>,
        #[file(fixed)]
        pair: Vec<i64>,
        spare: Option<Vec<String>>,
    }

    const WORDS: &str = "Add to Words";
    const NUMBERS: &str = "Add to Numbers";

    fn open(controls: Controls, words: &[&str], cx: &mut TestAppContext) -> Page {
        let settings = Settings {
            words: words.iter().map(|&word| word.to_owned()).collect(),
            ..Settings::default()
        };
        Page::open(&settings, SaveMode::Draft, controls, cx)
    }

    fn list(words: &[&str]) -> Option<Value> {
        let words = words.iter().map(|&word| Value::Str(word.to_owned()));
        Some(Value::List(words.collect()))
    }

    #[gpui_kit::test]
    fn enter_adds_an_entry_and_keeps_the_focus(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &[], cx);
            page.type_into(WORDS, " a ", cx);
            page.press("enter", cx);
            assert_eq!(page.get("words", cx), list(&["a"]));
            assert_eq!(page.text(WORDS, cx), "");
            // Without a click: the input still has the focus. A repeated entry is added.
            page.update(cx, |window, cx| window.input("a", cx));
            page.press("enter", cx);
            assert_eq!(page.get("words", cx), list(&["a", "a"]));
        }
    }

    #[gpui_kit::test]
    fn leaving_the_input_adds_the_entry(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &["a"], cx);
            page.type_into(WORDS, "b", cx);
            page.blur(cx);
            assert_eq!(page.get("words", cx), list(&["a", "b"]));
            assert_eq!(page.text(WORDS, cx), "");
        }
    }

    #[gpui_kit::test]
    fn an_entry_is_added_when_the_page_changes_or_the_window_closes(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &["a"], cx);
            page.type_into(WORDS, "b", cx);
            page.show(false, cx);
            assert_eq!(page.get("words", cx), list(&["a", "b"]));
            page.show(true, cx);
            page.type_into(WORDS, "c", cx);
            page.update(cx, |window, _| window.remove_window());
            assert_eq!(page.get("words", cx), list(&["a", "b", "c"]));
        }
    }

    #[gpui_kit::test]
    fn an_entry_is_removed(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &["a", "b"], cx);
            page.click("remove:words:0", cx);
            assert_eq!(page.get("words", cx), list(&["b"]));
            page.click_label("Remove b", cx);
            assert_eq!(page.get("words", cx), list(&[]));
        }
    }

    /// The id is the button's, and not the whole tag's.
    #[gpui_kit::test]
    fn a_long_entry_is_removed_by_its_buttons_id(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &["a rather long entry", "b"], cx);
            page.click("remove:words:0", cx);
            assert_eq!(page.get("words", cx), list(&["b"]));
        }
    }

    #[gpui_kit::test]
    fn removing_an_entry_keeps_the_refused_one_and_its_reason(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &[], cx);
            page.type_into(NUMBERS, "7", cx);
            page.press("enter", cx);
            page.type_into(NUMBERS, "x", cx);
            page.press("enter", cx);
            page.click("remove:numbers:0", cx);
            assert_eq!(page.get("numbers", cx), Some(Value::List(Vec::new())));
            assert_eq!(page.text(NUMBERS, cx), "x");
            assert!(page.shows("Not a whole number", cx));
        }
    }

    #[gpui_kit::test]
    fn an_optional_list_says_that_it_is_not_set(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &[], cx);
            let placeholder = |label: &str, cx: &mut TestAppContext| {
                page.update(cx, |window, _| {
                    let input = window.find_by_label(label);
                    input.placeholder().map(str::to_owned)
                })
            };
            let spare = "Add to Spare";
            assert_eq!(placeholder(spare, cx).as_deref(), Some("Not set"));
            assert_eq!(placeholder(WORDS, cx).as_deref(), Some("Add"));
            page.type_into(spare, "a", cx);
            page.press("enter", cx);
            assert_eq!(placeholder(spare, cx).as_deref(), Some("Add"));
        }
    }

    #[gpui_kit::test]
    fn an_empty_entry_adds_nothing(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &["a"], cx);
            page.type_into(WORDS, "  ", cx);
            page.press("enter", cx);
            page.blur(cx);
            assert_eq!(page.get("words", cx), list(&["a"]));
        }
    }

    #[gpui_kit::test]
    fn a_number_list_refuses_what_is_no_number(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &[], cx);
            let refused = |cx: &mut TestAppContext| {
                page.form.read_with(cx, |form, _| {
                    let problem = form.problem(&key_path("numbers"));
                    problem.and_then(|problem| problem.text.clone())
                })
            };
            let seven = Some(Value::List(vec![Value::Int(7)]));
            page.type_into(NUMBERS, "7", cx);
            page.press("enter", cx);
            assert_eq!(page.get("numbers", cx), seven);
            page.type_into(NUMBERS, "x", cx);
            page.press("enter", cx);
            assert_eq!(refused(cx).as_deref(), Some("x"));
            assert_eq!(page.get("numbers", cx), seven);
            assert_eq!(page.text(NUMBERS, cx), "x");
            // Deleting it ends the problem.
            page.type_into(NUMBERS, "", cx);
            page.press("enter", cx);
            assert_eq!(refused(cx), None);
            // A discard empties the input, even a focused one.
            page.type_into(NUMBERS, "8", cx);
            page.form.update(cx, |form, cx| form.discard(cx));
            assert_eq!(page.text(NUMBERS, cx), "");
        }
    }

    #[gpui_kit::test]
    fn the_button_of_what_has_no_control_gives_its_path(cx: &mut TestAppContext) {
        for controls in both() {
            let opened = Rc::new(RefCell::new(Vec::new()));
            let seen = opened.clone();
            let controls = controls
                .clone()
                .on_open_file(move |path, _, _| seen.borrow_mut().push(path.clone()));
            let page = Page::open(&Settings::default(), SaveMode::Draft, controls, cx);
            page.click("open:pair", cx);
            assert_eq!(*opened.borrow(), [key_path("pair")]);
        }
    }

    #[gpui_kit::test]
    fn there_is_no_button_without_something_to_do(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &[], cx);
            assert!(!page.has("open:pair", cx));
        }
    }
}
