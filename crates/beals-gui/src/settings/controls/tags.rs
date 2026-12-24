//! Short lists, and what has no control.

use beals_config::{Presence, Shape, Value};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext, ElementId, IntoElement, ParentElement, Styled, Window, div,
};

use super::SettingField;
use crate::settings::parts::{Button, Field, Kind, tag};
use crate::settings::pending::TextInput;
use crate::settings::values::resolved;

fn entries(field: &SettingField, cx: &App) -> Vec<Value> {
    match field.value(cx) {
        Some(Value::List(entries)) => entries,
        _ => Vec::new(),
    }
}

/// Adds `text` to the end of the list, or says why it can't be in it. A blank one is none.
fn add(field: &SettingField, text: &str, cx: &mut App) -> Result<(), String> {
    let text = text.trim();
    let Shape::List { item, .. } = &field.item().shape else {
        return Ok(());
    };
    if text.is_empty() {
        return Ok(());
    }
    let value = match resolved(item).0 {
        Shape::Choice { .. } => Value::Str(text.to_owned()),
        shape => super::text::parse(&shape, text)?,
    };
    let mut list = entries(field, cx);
    list.push(value);
    field.set(Value::List(list), cx);
    Ok(())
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
        let input = cx.new(|cx| InputState::new(window, cx));
        let own = field.clone();
        let take = move |text: &str, _: bool, cx: &mut App| add(&own, text, cx);
        TextInput::of_entry(field, input, take, |_| String::new(), window, cx)
    });
    let disabled = field.read_only(cx);
    let item = field.item();
    // An optional list that isn't set is not an empty one, and a reset or an entry changes which it is.
    let placeholder = match field.value(cx) {
        None if item.presence == Presence::Optional => "Not set",
        _ => item.hints.placeholder.unwrap_or("Add"),
    };
    let input = entry.update(cx, |entry, cx| {
        entry.set_placeholder(placeholder, window, cx);
        entry.input.clone()
    });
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
                let refused = field.refused(cx);
                field.set(Value::List(list), cx);
                // It isn't about this entry, so it stays.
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
            .medium()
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
    fn a_refused_entry_that_is_deleted_holds_nothing_up(cx: &mut TestAppContext) {
        for controls in both() {
            let page = open(controls, &[], cx);
            page.type_into(NUMBERS, "x", cx);
            page.press("enter", cx);
            assert!(page.shows("Not a whole number", cx));
            page.type_into(NUMBERS, "", cx);
            page.press("enter", cx);
            assert!(!page.shows("Not a whole number", cx));
            assert!(!page.form.read_with(cx, |form, _| form.is_dirty()));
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
