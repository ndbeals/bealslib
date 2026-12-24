//! Top sections that fold.

use gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Focusable, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use super::super::parts::{Filled, Kind};
use super::super::row::{danger_text, icon_slot};
use super::super::{Page, Section, SettingsView};

impl SettingsView {
    /// Opens a top section, or closes it.
    fn fold(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.is_narrowed() {
            return;
        }
        if let Some(index) = self.open.iter().position(|open| open == id) {
            self.open.remove(index);
            if let Some(last) = self.open.last() {
                self.at.clone_from(last);
            }
        } else {
            id.clone_into(&mut self.at);
            self.unfold();
        }
        cx.notify();
    }
}

/// A top section's heading, which folds it, and its own settings if it is open.
pub(super) fn section(
    page: &Page,
    section: &Section,
    is_open: bool,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let mark = page.mark(section, cx);
    let title = SharedString::from(section.title.clone());
    // What an open one has can be seen.
    let changed = if is_open { 0 } else { mark.changed };
    let problem = mark.problem && !is_open;
    let count = changed_text(changed, cx);
    let arrow = match is_open {
        true => IconName::ChevronDown,
        false => IconName::ChevronRight,
    };
    let id = section.id.clone();
    let button_id = ElementId::Name(format!("fold:{id}").into());
    let name = spoken(&title, changed, problem);
    let content = h_flex()
        .w_full()
        .gap_2()
        .child(Icon::new(arrow).small())
        .children(icon_slot(section, &page.sections))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xl()
                .font_semibold()
                .child(title.clone())
                .test_text(title.clone()),
        )
        .children(count)
        .children(problem.then(|| problem_icon(&section.id, cx)));
    let on_click = cx.listener(move |view, event: &ClickEvent, window, cx| {
        // A click leaves the focus where it was, maybe on what now goes, and then no key would do anything.
        // From the keyboard it is on this button, which stays.
        if !event.is_keyboard() {
            window.focus(&view.focus_handle(cx), cx);
        }
        view.fold(&id, cx);
    });
    let fold = Filled {
        id: button_id,
        kind: Kind::Ghost,
        name,
        expanded: Some(is_open),
    };
    let button = fold.draw(content, &page.controls, cx, on_click);
    let heading = h_flex()
        .id(ElementId::Name(format!("section:{}", section.id).into()))
        .role(Role::Heading)
        .aria_label(title)
        .test_support()
        .w_full()
        .child(button)
        .children(page.badge(section, window, cx));
    v_flex()
        .w_full()
        .child(heading)
        .children(is_open.then(|| page.body(section, false, window, cx)))
        .into_any_element()
}

/// How many settings of a section aren't at their default, if any.
pub(super) fn changed_text(changed: usize, cx: &App) -> Option<AnyElement> {
    let text = SharedString::from(format!("{changed} changed"));
    let line = div().flex_none().text_sm().font_normal();
    let line = line.text_color(cx.theme().muted_foreground);
    (changed > 0).then(|| line.child(text.clone()).test_text(text).into_any_element())
}

/// The mark of a section that has a problem in it.
pub(in crate::settings) fn problem_icon(section: &str, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(format!("mark:{section}").into()))
        .test_support()
        .text_color(danger_text(cx))
        .child(Icon::new(IconName::TriangleAlert).small())
        .into_any_element()
}

/// A heading or tab as a screen reader says it, with its marks.
pub(in crate::settings) fn spoken(title: &str, changed: usize, problem: bool) -> SharedString {
    let mut text = title.to_owned();
    if changed > 0 {
        text += &format!(", {changed} changed");
    }
    if problem {
        text += ", needs attention";
    }
    text.into()
}

#[cfg(test)]
mod tests {
    use beals_config::{FileType, Value};
    use gpui_kit::base::TestTextExt;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{ElementId, ParentElement, TestAppContext, div};

    use super::super::super::testing::{Page as Bench, both, open_view};
    use super::super::super::view::tests::{View, current, go_to, in_sight, open, show, shown};
    use super::super::super::{Controls, Layout, Open, Options, key_path};

    fn folded(start: Open, cx: &mut TestAppContext) -> (Bench, View) {
        let options = Options {
            layout: Layout::Collapsible { open: start },
            ..Options::default()
        };
        open(Controls::new(), options, cx)
    }

    /// Whether General, Look and Shell are open.
    fn are_open(bench: &Bench, cx: &mut TestAppContext) -> [bool; 3] {
        [
            bench.has("setting:start", cx),
            bench.has("setting:look.size", cx),
            bench.has("section:shell.inner", cx),
        ]
    }

    fn fold(bench: &Bench, id: &str, cx: &mut TestAppContext) {
        bench.click(&format!("fold:{id}"), cx);
        bench.settle(cx);
    }

    #[gpui_kit::test]
    fn titles_are_in_line_with_and_without_an_icon(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Part {
            on: bool,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            #[file(icon = "bell")]
            sound: Part,
            window: Part,
        }
        for layout in [Layout::Collapsible { open: Open::None }, Layout::DrillDown] {
            let options = Options {
                layout,
                ..Options::default()
            };
            let size = (1000., 600.);
            for controls in both() {
                let options = options.clone();
                let (bench, _) = open_view(&App::default(), size, controls, options, cx);
                let left = |title, cx: &mut TestAppContext| bench.texts(title, cx)[0].left();
                assert_eq!(left("Sound", cx), left("Window", cx));
            }
        }
    }

    #[gpui_kit::test]
    fn a_badge_is_in_the_column(cx: &mut TestAppContext) {
        for controls in both() {
            let controls = controls.badge("look", |_, _, _| div().child("3").test_text("3"));
            let options = Options {
                layout: Layout::Collapsible { open: Open::None },
                ..Options::default()
            };
            let (bench, _) = open(controls, options, cx);
            let badge = bench.texts("3", cx)[0];
            let heading = bench.update(cx, |window, _| {
                window.find(ElementId::Name("section:look".into())).bounds()
            });
            assert!(badge.left() > heading.left() && badge.right() <= heading.right());
        }
    }

    #[gpui_kit::test]
    fn it_starts_as_asked(cx: &mut TestAppContext) {
        for (start, open) in [
            (Open::First, [true, false, false]),
            (Open::All, [true, true, true]),
            (Open::None, [false, false, false]),
            (Open::One, [true, false, false]),
        ] {
            let (bench, _) = folded(start, cx);
            assert_eq!(are_open(&bench, cx), open, "{start:?}");
        }
    }

    #[gpui_kit::test]
    fn a_heading_folds_its_section(cx: &mut TestAppContext) {
        let (bench, view) = folded(Open::First, cx);
        assert_eq!(shown(&bench, cx), ["group:", "look", "shell"]);
        fold(&bench, "look", cx);
        assert_eq!(are_open(&bench, cx), [true, true, false]);
        assert_eq!(
            shown(&bench, cx),
            ["group:", "look", "look.colours", "shell"]
        );
        assert_eq!(current(&view, cx), "look");
        fold(&bench, "look", cx);
        assert_eq!(are_open(&bench, cx), [true, false, false]);
        assert_eq!(current(&view, cx), "group:");
    }

    #[gpui_kit::test]
    fn the_keys_work_after_folding_away_the_focused_input(cx: &mut TestAppContext) {
        let (bench, _) = folded(Open::First, cx);
        bench.click("control:start", cx);
        bench.click("control:names", cx);
        fold(&bench, "group:", cx);
        bench.press("ctrl-s", cx);
        bench.settle(cx);
        assert_eq!(bench.saves(), 1);
    }

    #[gpui_kit::test]
    fn one_at_a_time_closes_the_others(cx: &mut TestAppContext) {
        let (bench, view) = folded(Open::One, cx);
        go_to(&bench, &view, "look.colours", cx);
        assert_eq!(are_open(&bench, cx), [false, true, false]);
        assert_eq!(current(&view, cx), "look.colours");
        show(&bench, &view, &key_path("delay"), cx);
        assert_eq!(are_open(&bench, cx), [true, false, false]);
    }

    #[gpui_kit::test]
    fn what_a_search_finds_is_open_and_folds_again_after_it(cx: &mut TestAppContext) {
        let (bench, _) = folded(Open::None, cx);
        bench.type_into("Search settings", "size", cx);
        bench.settle(cx);
        assert_eq!(are_open(&bench, cx), [false, true, false]);
        assert_eq!(shown(&bench, cx), ["look"]);
        // A click doesn't fold it: that would only show after the search.
        fold(&bench, "look", cx);
        assert_eq!(are_open(&bench, cx), [false, true, false]);
        bench.press("escape", cx);
        bench.settle(cx);
        assert_eq!(shown(&bench, cx), ["group:", "look", "shell"]);
        assert_eq!(are_open(&bench, cx), [false; 3]);
    }

    #[gpui_kit::test]
    fn what_is_changed_is_open_while_only_that_is_shown(cx: &mut TestAppContext) {
        let (bench, _) = folded(Open::None, cx);
        let size = key_path("look.size");
        bench
            .form
            .update(cx, |form, cx| form.set(&size, Value::Int(1), cx));
        bench.click("settings:only-changed", cx);
        bench.settle(cx);
        assert_eq!(are_open(&bench, cx), [false, true, false]);
        bench.click("settings:only-changed", cx);
        bench.settle(cx);
        assert_eq!(are_open(&bench, cx), [false; 3]);
    }

    #[gpui_kit::test]
    fn the_last_section_comes_to_the_top(cx: &mut TestAppContext) {
        let (bench, view) = folded(Open::All, cx);
        go_to(&bench, &view, "shell", cx);
        assert!(in_sight(&bench, &view, "section:shell", cx));
        assert!(in_sight(&bench, &view, "section:shell.inner", cx));
    }

    #[gpui_kit::test]
    fn a_folded_heading_says_what_is_in_it(cx: &mut TestAppContext) {
        for controls in both() {
            a_heading_says(controls, cx);
        }
    }

    fn a_heading_says(controls: Controls, cx: &mut TestAppContext) {
        let options = Options {
            layout: Layout::Collapsible { open: Open::None },
            ..Options::default()
        };
        let (bench, _) = open(controls, options, cx);
        assert!(!bench.shows("2 changed", cx));
        let set = |path: &str, value, cx: &mut TestAppContext| {
            let path = key_path(path);
            bench.form.update(cx, |form, cx| form.set(&path, value, cx));
        };
        set("look.size", Value::Int(1), cx);
        set("look.colours.back", Value::Str("red".into()), cx);
        assert!(bench.shows("2 changed", cx));
        assert!(!bench.has("mark:group:", cx));
        set("delay", Value::Int(51), cx);
        assert!(bench.has("mark:group:", cx) && !bench.has("mark:look", cx));
        // Open, both can be seen.
        fold(&bench, "look", cx);
        fold(&bench, "group:", cx);
        assert!(!bench.has("mark:group:", cx) && !bench.shows("2 changed", cx));
    }
}
