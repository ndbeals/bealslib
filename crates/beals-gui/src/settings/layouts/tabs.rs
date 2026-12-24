//! A tab for each top section.

use std::rc::Rc;

use gpui_kit::component::{Sizable, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, ScrollHandle, Styled, div};

use super::super::parts::{self, NavEntry};
use super::super::row::named_icon;
use super::super::view::top_index;
use super::super::{Page, SettingsView};

/// The bar of tabs above `content`.
pub(super) fn above(
    page: &Page,
    scroll: &ScrollHandle,
    content: AnyElement,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let current = top_index(&page.sections, &page.at).unwrap_or_default();
    let entries = page.sections.iter().enumerate();
    let entries = entries.map(|(index, section)| NavEntry {
        id: section.id.clone(),
        title: section.title.clone().into(),
        icon: section.icon.map(|icon| named_icon(icon).small()),
        problem: page.mark(section, cx).problem,
        chosen: index == current,
        badge: None,
        inside: Vec::new(),
    });
    let entries = entries.collect();
    let view = cx.weak_entity();
    let go_to = Rc::new(move |id: &str, window: &mut _, cx: &mut _| {
        let _ = view.update(cx, |view, cx| view.go_to(id, window, cx));
    });
    let bar = parts::tabs(entries, scroll, go_to, &page.controls, cx);
    v_flex()
        .size_full()
        .size_full()
        .child(bar)
        .child(div().flex_1().min_h_0().w_full().child(content))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use beals_config::Value;
    use gpui_kit::TestAppContext;

    use super::super::super::view::tests::{current, go_to, open, shown};
    use super::super::super::{Controls, Preset, key_path};

    #[gpui_kit::test]
    fn a_tab_shows_its_section_and_what_is_inside(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), Preset::Compact, cx);
        assert_eq!(shown(&bench, cx), ["group:"]);
        bench.click_label("Look", cx);
        bench.settle(cx);
        assert_eq!(shown(&bench, cx), ["look", "look.colours"]);
        assert_eq!(current(&view, cx), "look");
        go_to(&bench, &view, "shell.inner", cx);
        assert_eq!(shown(&bench, cx), ["shell", "shell.inner"]);
    }

    #[gpui_kit::test]
    fn a_problem_marks_its_tab(cx: &mut TestAppContext) {
        let (bench, _) = open(Controls::new(), Preset::Compact, cx);
        bench.click_label("Look", cx);
        bench.settle(cx);
        assert!(!bench.has("mark:group:", cx));
        let delay = key_path("delay");
        bench
            .form
            .update(cx, |form, cx| form.set(&delay, Value::Int(51), cx));
        assert!(bench.has("mark:group:", cx) && !bench.has("mark:look", cx));
        bench.click_label("General, needs attention", cx);
        bench.settle(cx);
        assert_eq!(shown(&bench, cx), ["group:"]);
    }

    #[gpui_kit::test]
    fn arrow_keys_move_between_tabs(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), Preset::Compact, cx);
        bench.click_label("Look", cx);
        bench.press("right", cx);
        bench.press("enter", cx);
        bench.settle(cx);
        assert_eq!(current(&view, cx), "shell");
    }
}
