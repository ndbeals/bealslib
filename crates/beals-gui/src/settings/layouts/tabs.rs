//! A tab for each top section.

use std::rc::Rc;

use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Sizable, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, ScrollHandle, Styled, div};

use super::super::row::named_icon;
use super::super::view::top_index;
use super::super::{Page, SettingsView};
use super::collapsible::{problem_icon, spoken};

/// The bar of tabs above `content`.
pub(super) fn above(
    page: &Page,
    scroll: &ScrollHandle,
    content: AnyElement,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let tabs = page.sections.iter().map(|section| {
        let mark = page.mark(section, cx);
        let mut tab = Tab::new().label(section.title.clone()).aria_label(spoken(
            &section.title,
            0,
            mark.problem,
        ));
        // The kit pads only the title, at both sides.
        if let Some(icon) = section.icon {
            tab = tab.prefix(div().pl_3().mr_neg_2().child(named_icon(icon).small()));
        }
        if mark.problem {
            tab = tab.suffix(div().pr_3().child(problem_icon(&section.id, cx)));
        }
        tab
    });
    let tabs: Vec<_> = tabs.collect();
    let sections = Rc::clone(&page.sections);
    let bar = TabBar::new("settings:tabs")
        .w_full()
        .menu(true)
        .track_scroll(scroll)
        .selected_index(top_index(&page.sections, &page.at).unwrap_or_default())
        .children(tabs)
        .on_click(cx.listener(move |view, index: &usize, window, cx| {
            if let Some(section) = sections.get(*index) {
                view.go_to(&section.id, window, cx);
            }
        }));
    v_flex()
        .size_full()
        .child(bar.flex_none())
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
