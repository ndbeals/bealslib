//! What is unsaved, and what is in its way.

use beals_config::KeyPath;
use gpui_kit::base::TestTextExt;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, Size, h_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div};

use super::parts::{Button, Kind};
use super::row::sentence;
use super::{SaveMode, SettingsView, Status};

/// Nothing, while there is nothing to save and nothing went wrong. With [`SaveMode::Each`] only a failure shows it,
/// and a problem whose row isn't there or is hidden.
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
        .text_sm()
        .border_t_1()
        .border_color(cx.theme().border);
    let line = |text: SharedString| div().child(text.clone()).test_text(text);
    let failed = |message: SharedString| {
        let text = line(format!("Not saved: {message}").into());
        div().text_color(cx.theme().danger).child(text)
    };
    let problem = |message: &str| {
        let text = line(sentence(message).into());
        div().text_color(cx.theme().danger).child(text)
    };
    let needs_fixing = |count| match count {
        1 => "1 setting needs fixing".to_owned(),
        count => format!("{count} settings need fixing"),
    };
    let link = |path: &KeyPath, text: String| {
        let path = path.clone();
        let icon = Icon::new(IconName::TriangleAlert).text_color(cx.theme().danger);
        Button::new("settings:first-problem", Kind::Ghost, view.controls())
            .with_size(Size::Medium)
            // Its icon is in line with the other texts here.
            .ml_neg_2p5()
            .icon(icon)
            .label(text)
            .on_click(cx.listener(move |view, _, window, cx| view.show(&path, window, cx)))
            .into_any_element()
    };
    if form.mode() == SaveMode::Each {
        // What it holds up isn't saved, and nothing else would say so.
        let unseen: Vec<_> = blocking
            .into_iter()
            .filter(|found| !view.is_shown(&found.path))
            .collect();
        let unseen = unseen
            .first()
            .map(|first| match view.can_show(&first.path) {
                true => link(&first.path, needs_fixing(unseen.len())),
                false => problem(&first.message).into_any_element(),
            });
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
            let text = needs_fixing(blocking.len());
            // Ctrl+S fails with the same words.
            failure = failure.filter(|message| &**message != text.as_str());
            Some(link(&first.path, text))
        }
        // No row to go to, so its message is all there is.
        Some(first) => Some(problem(&first.message).into_any_element()),
        None if failure.is_none() => {
            let text = match unsaved {
                1 => "1 unsaved change".to_owned(),
                count => format!("{count} unsaved changes"),
            };
            let line = line(text.into()).text_color(cx.theme().muted_foreground);
            Some(line.into_any_element())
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
    let discard = Button::new("settings:discard", Kind::Outline, view.controls())
        .with_size(Size::Medium)
        .label("Discard")
        .on_click(cx.listener(|view, _, _, cx| view.form.update(cx, |form, cx| form.discard(cx))));
    let save = Button::new("settings:save", Kind::Primary, view.controls())
        .with_size(Size::Medium)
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

    use crate::settings::testing::{Memory, Page, both, open_store, open_view};
    use crate::settings::{
        Controls, Failure, Options, Preset, Problem, SearchStyle, Store, Stored,
    };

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
            assert!(page.shows("These don't fit together", cx), "{preset:?}");
            assert!(!page.has("settings:first-problem", cx), "{preset:?}");
            if preset == Preset::Desktop {
                // The keys go to what has the focus.
                page.update(cx, |window, cx| {
                    window.focus(&view.focus_handle(cx), cx);
                });
                page.press("ctrl-s", cx);
                page.settle(cx);
                assert!(page.shows("These don't fit together", cx));
                assert!(page.shows("Not saved: 1 setting needs fixing", cx));
            }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Expert {
        #[file(advanced, range = 0..=10)]
        depth: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Hiding {
        start: bool,
        expert: Expert,
    }

    /// A row has its problem beside it, but this one has no row, and its section no heading.
    #[gpui_kit::test]
    fn a_problem_that_is_hidden_is_said_with_each_change_saved(cx: &mut TestAppContext) {
        type Hide = fn(&Page, &mut TestAppContext);
        let ends_search: Hide = |page, cx| page.press("escape", cx);
        let searches: Hide = |page, cx| page.type_into("Search settings", "start", cx);
        for controls in both() {
            for (style, hide) in [
                (SearchStyle::Filter, ends_search),
                (SearchStyle::Filter, searches),
                (SearchStyle::Results, searches),
            ] {
                let options = Options {
                    search: Some(style),
                    ..Preset::Live.into()
                };
                let size = (1000., 600.);
                let (page, _) = open_view(&Hiding::default(), size, controls.clone(), options, cx);
                page.type_into("Search settings", "depth", cx);
                page.settle(cx);
                page.type_into("Depth", "99", cx);
                page.press("enter", cx);
                page.settle(cx);
                assert!(!page.has("settings:first-problem", cx), "its row says it");
                page.type_into("Search settings", "depth", cx);
                hide(&page, cx);
                page.settle(cx);
                assert!(!page.has("setting:expert.depth", cx));
                page.click("settings:first-problem", cx);
                page.settle(cx);
                assert!(page.has("setting:expert.depth", cx));
                assert!(!page.has("settings:first-problem", cx));
            }
        }
    }
}
