//! What is unsaved, and what is in its way.

use gpui_kit::base::TestTextExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div};

use super::{SaveMode, SettingsView, Status};

/// Nothing, while there is nothing to save and nothing went wrong. With [`SaveMode::Each`] only a failure shows it.
pub(super) fn save_bar(view: &SettingsView, cx: &mut Context<SettingsView>) -> Option<AnyElement> {
    let form = view.form.read(cx);
    let blocking: Vec<_> = form
        .problems()
        .iter()
        .filter(|problem| problem.blocks)
        .collect();
    let failure = match form.status() {
        Status::Failed(message) => Some(message.clone()),
        _ => None,
    };
    let bar = h_flex()
        .flex_none()
        .w_full()
        .px_4()
        .py_2()
        .gap_3()
        .border_t_1()
        .border_color(cx.theme().border);
    let line = |text: SharedString| div().child(text.clone()).test_text(text);
    let failed = |message: SharedString| {
        let text = line(format!("Not saved: {message}").into());
        div().text_color(cx.theme().danger).child(text)
    };
    if form.mode() == SaveMode::Each {
        return failure.map(|message| bar.child(failed(message)).into_any_element());
    }
    if !form.is_dirty() && blocking.is_empty() && failure.is_none() {
        return None;
    }
    let unsaved = form.unsaved().len();
    let saving = *form.status() == Status::Saving;
    let first = blocking.first().map(|problem| problem.path.clone());
    let left = if let Some(path) = first {
        let text = match blocking.len() {
            1 => "1 setting needs fixing".to_owned(),
            count => format!("{count} settings need fixing"),
        };
        Button::new("settings:first-problem")
            .link()
            .small()
            .label(text)
            .on_click(cx.listener(move |view, _, window, cx| view.show(&path, window, cx)))
            .into_any_element()
    } else if let Some(message) = failure {
        failed(message).into_any_element()
    } else {
        let text = match unsaved {
            1 => "1 unsaved change".to_owned(),
            count => format!("{count} unsaved changes"),
        };
        line(text.into()).into_any_element()
    };
    let discard = Button::new("settings:discard")
        .small()
        .label("Discard")
        .on_click(cx.listener(|view, _, _, cx| view.form.update(cx, |form, cx| form.discard(cx))));
    let save = Button::new("settings:save")
        .primary()
        .small()
        .label("Save")
        .disabled(!blocking.is_empty() || unsaved == 0 || saving)
        .on_click(cx.listener(|view, _, window, cx| view.save(window, cx)));
    Some(
        bar.child(div().flex_1().min_w_0().child(left))
            .child(discard)
            .child(save)
            .into_any_element(),
    )
}
