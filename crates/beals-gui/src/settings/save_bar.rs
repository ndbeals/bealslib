//! What is unsaved, and what is in its way.

use gpui_kit::base::TestTextExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div};

use super::{SaveMode, SettingsView, Status};

/// Nothing, while there is nothing to save and nothing went wrong. With [`SaveMode::Each`] only a failure shows it,
/// and a problem that no row can show.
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
    let problem = |message: &str| {
        let text = line(message.to_owned().into());
        div().text_color(cx.theme().danger).child(text)
    };
    if form.mode() == SaveMode::Each {
        // What it holds up isn't saved, and nothing else would say so.
        let unseen = blocking.iter().find(|found| !view.can_show(&found.path));
        let unseen = unseen.map(|found| problem(&found.message));
        if unseen.is_none() && failure.is_none() {
            return None;
        }
        let failure = failure.map(failed);
        return Some(
            bar.flex_wrap()
                .children(unseen)
                .children(failure)
                .into_any_element(),
        );
    }
    if !form.is_dirty() && blocking.is_empty() && failure.is_none() {
        return None;
    }
    let unsaved = form.unsaved().len();
    let saving = *form.status() == Status::Saving;
    let mut failure = failure;
    let left = match blocking.first() {
        Some(first) if view.can_show(&first.path) => {
            let path = first.path.clone();
            let text = match blocking.len() {
                1 => "1 setting needs fixing".to_owned(),
                count => format!("{count} settings need fixing"),
            };
            // Ctrl+S fails with the same words.
            failure = failure.filter(|message| &**message != text.as_str());
            let link = Button::new("settings:first-problem")
                .link()
                .small()
                .label(text)
                .on_click(cx.listener(move |view, _, window, cx| view.show(&path, window, cx)));
            Some(link.into_any_element())
        }
        // No row to go to, so its message is all there is.
        Some(first) => Some(problem(&first.message).into_any_element()),
        None if failure.is_none() => {
            let text = match unsaved {
                1 => "1 unsaved change".to_owned(),
                count => format!("{count} unsaved changes"),
            };
            Some(line(text.into()).into_any_element())
        }
        None => None,
    };
    let left = h_flex()
        .flex_1()
        .min_w_0()
        .flex_wrap()
        .gap_3()
        .children(left)
        .children(failure.map(failed));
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
        bar.child(left)
            .child(discard)
            .child(save)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use beals_config::{FileType, KeyPath, Shape, Value};
    use gpui_kit::{App, Focusable, Task, TestAppContext};

    use crate::settings::testing::{Memory, open_store};
    use crate::settings::{Controls, Failure, Preset, Problem, Store, Stored};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Settings {
        start: bool,
    }

    /// Something is wrong with the whole of it, which has no row.
    struct Rootless(Memory);

    impl Store for Rootless {
        fn value(&self) -> Value {
            self.0.value()
        }

        fn shape(&self) -> Shape {
            self.0.shape()
        }

        fn check(&self, _: &Value) -> Vec<Problem> {
            vec![Problem {
                path: KeyPath::default(),
                message: "these don't fit together".into(),
                text: None,
                blocks: true,
            }]
        }

        fn save(
            &mut self,
            saved: &Value,
            draft: &Value,
            cx: &mut App,
        ) -> Task<Result<Stored, Failure>> {
            self.0.save(saved, draft, cx)
        }
    }

    #[gpui_kit::test]
    fn a_problem_without_a_row_is_said_and_not_linked(cx: &mut TestAppContext) {
        for preset in [Preset::Desktop, Preset::Live] {
            let store = Rootless(Memory::new(&Settings::default()));
            let (page, view) = open_store(store, (1000., 600.), Controls::new(), preset, cx);
            page.click("control:start", cx);
            page.settle(cx);
            assert!(page.shows("these don't fit together", cx), "{preset:?}");
            assert!(!page.has("settings:first-problem", cx), "{preset:?}");
            if preset == Preset::Desktop {
                // The keys go to what has the focus.
                page.update(cx, |window, cx| {
                    window.focus(&view.focus_handle(cx), cx);
                });
                page.press("ctrl-s", cx);
                page.settle(cx);
                assert!(page.shows("these don't fit together", cx));
                assert!(page.shows("Not saved: 1 setting needs fixing", cx));
            }
        }
    }
}
