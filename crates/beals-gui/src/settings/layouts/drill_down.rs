//! A page for each section, opened from the one that it is in.

use std::rc::Rc;

use gpui_kit::base::{ElementExt, TestTextExt};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, Context, ElementId, Focusable, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, div,
};

use super::super::parts;
use super::super::row::icon_slot;
use super::super::view::find;
use super::super::{Controls, Page, Section, SettingsView};
use super::collapsible::{changed_text, problem_icon, spoken};
use super::{scrolled, with_pane};

impl SettingsView {
    /// The current section's settings, then a row for each section inside it. The first page has only rows.
    pub(super) fn drill_down(
        &mut self,
        sections: &Rc<Vec<Section>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.jumped = false;
        let page = self.page(sections.clone(), cx);
        let current = find(sections, &self.at);
        let inside = current.map_or(&**sections, |section| &section.sections);
        let mut children = Vec::new();
        if let Some(section) = current {
            children.push(page.section(section, false, window, cx));
        }
        let first_row = children.len();
        for section in inside {
            children.push(self.row_of(&page, section, inside, window, cx));
        }
        let width = page.options.content_width;
        let children = children.into_iter().enumerate().map(|(index, child)| {
            let child = div().w_full().max_w(width).mx_auto().child(child);
            let child = div().w_full().flex_none().px_6().child(child);
            match index > first_row {
                true => child.pt_2(),
                false => child.pt_6(),
            }
        });
        let column = scrolled(&page, children, window, cx);
        let way = current.map(|section| way(&page, section, self.controls(), cx));
        with_pane(&page, way, column, window, cx)
    }

    /// What was clicked goes with its page, so the focus goes to the view: else its keys would do nothing.
    fn open_page(&mut self, section: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle(cx), cx);
        self.go_to(section, window, cx);
    }

    /// What opens a section, one of `siblings`.
    fn row_of(
        &self,
        page: &Page,
        section: &Section,
        siblings: &[Section],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mark = page.mark(section, cx);
        let title = SharedString::from(section.title.clone());
        let doc = section.doc.lines().next().unwrap_or_default().trim();
        let doc = (!doc.is_empty()).then(|| {
            let doc = SharedString::from(doc.to_owned());
            let line = div().w_full().truncate().text_sm().font_normal();
            let line = line.text_color(cx.theme().muted_foreground);
            line.child(doc.clone()).test_text(doc)
        });
        let id = section.id.clone();
        let words = v_flex().flex_1().min_w_0().items_start().child(
            div()
                .w_full()
                .truncate()
                .text_base()
                .font_medium()
                .child(title.clone())
                .test_text(title.clone()),
        );
        let content = h_flex()
            .w_full()
            .gap_3()
            .children(icon_slot(section, siblings))
            .child(words.children(doc))
            .children(changed_text(mark.changed, cx))
            .children(mark.problem.then(|| problem_icon(&section.id, cx)))
            .children(page.badge(section, window, cx))
            .child(Icon::new(IconName::ChevronRight).small());
        let button = parts::Filled {
            id: ElementId::Name(format!("open:{id}").into()),
            kind: parts::Kind::Outline,
            name: spoken(&title, mark.changed, mark.problem),
            expanded: None,
        };
        let on_click = cx.listener(move |view, _, window, cx| view.open_page(&id, window, cx));
        let button = button.draw(content, &page.controls, cx, on_click);
        let button = div().w_full().flex().child(button);
        let returned = self.returned.as_ref();
        let Some(returned) = returned.filter(|returned| returned.section == section.id) else {
            return button.into_any_element();
        };
        let view = cx.weak_entity();
        div()
            .relative()
            .w_full()
            .track_focus(&returned.focus)
            .child(button)
            .on_prepaint(move |_, window, cx| {
                // The focus can only go to what has been drawn.
                window.defer(cx, move |window, cx| {
                    let _ = view.update(cx, |view, cx| {
                        if let Some(returned) = view.returned.take() {
                            window.focus(&returned.focus, cx);
                            // On to the button inside.
                            window.focus_next(cx);
                            cx.notify();
                        }
                    });
                });
            })
            .into_any_element()
    }
}

/// The way to a section: a button back, and one for each section that it is in.
fn way(
    page: &Page,
    section: &Section,
    controls: &Controls,
    cx: &mut Context<SettingsView>,
) -> AnyElement {
    let back = parts::Button::new("settings:back", parts::Kind::Ghost, controls)
        .icon(IconName::ArrowLeft)
        .label("Back")
        .on_click(cx.listener(|view, _, window, cx| {
            view.back(window, cx);
        }));
    let muted = cx.theme().muted_foreground;
    let mut steps = Vec::new();
    for step in page.path_to(&section.id) {
        if step.id == section.id {
            break;
        }
        if !steps.is_empty() {
            let arrow = Icon::new(IconName::ChevronRight).small();
            steps.push(arrow.text_color(muted).into_any_element());
        }
        let id = step.id.clone();
        let way = ElementId::Name(format!("way:{id}").into());
        let button = parts::Button::new(way, parts::Kind::Ghost, controls)
            .label(step.title.clone())
            .on_click(cx.listener(move |view, _, window, cx| view.open_page(&id, window, cx)));
        steps.push(button.into_any_element());
    }
    // A button without a border has its icon in line with the page, else its border.
    #[cfg(feature = "widgets")]
    let is_bordered = controls.draws_widgets() && parts::ghost_reach(cx).is_none();
    #[cfg(not(feature = "widgets"))]
    let is_bordered = false;
    let line = h_flex()
        .w_full()
        .max_w(page.options.content_width)
        .mx_auto()
        .flex_wrap()
        .gap_1()
        .child(div().when(!is_bordered, Styled::ml_neg_2).child(back))
        .children(steps);
    let line = div().flex_none().w_full().px_6().pt_2().child(line);
    line.into_any_element()
}

#[cfg(test)]
mod tests {
    use beals_config::{FileType, Value};
    use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
    use gpui_kit::{
        ElementId, MouseButton, NavigationDirection, ScrollDelta, TestAppContext, point, px,
    };

    use super::super::super::testing::{Page as Bench, both, open_view};
    use super::super::super::view::tests::{View, current, go_to, open, show, shown};
    use super::super::super::{Controls, Layout, Options, SearchStyle, key_path};

    fn drill(cx: &mut TestAppContext) -> (Bench, View) {
        drill_with(Controls::new(), cx)
    }

    fn drill_with(controls: Controls, cx: &mut TestAppContext) -> (Bench, View) {
        let options = Options {
            layout: Layout::DrillDown,
            ..Options::default()
        };
        open(controls, options, cx)
    }

    /// The sections that have a row on the page.
    fn rows(bench: &Bench, cx: &mut TestAppContext) -> Vec<&'static str> {
        let mut ids = vec!["group:", "look", "look.colours", "shell", "shell.inner"];
        ids.retain(|id| bench.has(&format!("open:{id}"), cx));
        ids
    }

    fn click(bench: &Bench, id: &str, cx: &mut TestAppContext) {
        bench.click(id, cx);
        bench.settle(cx);
    }

    fn press(bench: &Bench, key: &str, cx: &mut TestAppContext) {
        bench.press(key, cx);
        bench.settle(cx);
    }

    #[gpui_kit::test]
    fn the_first_page_lists_the_top_sections(cx: &mut TestAppContext) {
        let (bench, view) = drill(cx);
        assert_eq!(rows(&bench, cx), ["group:", "look", "shell"]);
        assert_eq!(shown(&bench, cx), [""; 0]);
        assert_eq!(current(&view, cx), "");
        assert!(bench.shows("How it looks.", cx));
        assert!(!bench.has("settings:back", cx) && !bench.has("setting:start", cx));
    }

    #[gpui_kit::test]
    fn a_long_text_stays_in_its_row(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Part {
            on: bool,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            /// So long a sentence that a narrow window has no room for all of it in one line.
            long: Part,
            short: Part,
        }
        for controls in both() {
            let options = Options {
                layout: Layout::DrillDown,
                ..Options::default()
            };
            let (bench, _) = open_view(&App::default(), (360., 400.), controls, options, cx);
            let right = |id: &'static str, cx: &mut TestAppContext| {
                bench.update(cx, |window, _| {
                    window.find(ElementId::Name(id.into())).bounds().right()
                })
            };
            assert_eq!(right("open:long", cx), right("open:short", cx));
        }
    }

    #[gpui_kit::test]
    fn a_row_opens_a_page_and_the_way_leads_back(cx: &mut TestAppContext) {
        for controls in both() {
            a_row_and_back(controls, cx);
        }
    }

    fn a_row_and_back(controls: Controls, cx: &mut TestAppContext) {
        let (bench, view) = drill_with(controls, cx);
        click(&bench, "open:look", cx);
        assert_eq!(shown(&bench, cx), ["look"]);
        assert!(bench.has("setting:look.size", cx));
        assert_eq!(rows(&bench, cx), ["look.colours"]);
        go_to(&bench, &view, "look.colours", cx);
        assert_eq!(shown(&bench, cx), ["look.colours"]);
        // The heading says the page's own title.
        assert_eq!(bench.texts("Colours", cx).len(), 1);
        assert!(!bench.has("way:look.colours", cx));
        click(&bench, "way:look", cx);
        assert_eq!(current(&view, cx), "look");
        assert!(!bench.has("way:look", cx));
        click(&bench, "settings:back", cx);
        assert_eq!(current(&view, cx), "");
        go_to(&bench, &view, "look.colours", cx);
        go_to(&bench, &view, "", cx);
        assert_eq!(rows(&bench, cx), ["group:", "look", "shell"]);
    }

    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn a_button_with_a_border_starts_in_line_with_the_page(cx: &mut TestAppContext) {
        use beals_widgets::{Kind, set_style, style};
        let options = Options {
            layout: Layout::DrillDown,
            ..Options::default()
        };
        let (bench, view) = open(Controls::new().with_widgets(), options, cx);
        go_to(&bench, &view, "look", cx);
        let left = |cx: &mut TestAppContext| {
            bench.update(cx, |window, _| {
                let heading = window.find("section:look").bounds();
                window.find("settings:back").bounds().left() - heading.left()
            })
        };
        assert_eq!(left(cx), px(-8.));
        bench.update(cx, |window, cx| {
            let mut style = style(cx).clone();
            let mut ghost = style.button.get(Kind::GHOST).clone();
            ghost.shape.border = gpui_kit::Edges::all(px(1.));
            style.button = style.button.with(Kind::GHOST, ghost);
            set_style(style, cx);
            window.refresh();
        });
        assert_eq!(left(cx), px(0.));
    }

    /// It has nothing of its own, but skipping its page would make "back" surprising.
    #[gpui_kit::test]
    fn a_section_with_only_another_inside_has_its_page(cx: &mut TestAppContext) {
        let (bench, _) = drill(cx);
        click(&bench, "open:shell", cx);
        assert_eq!(rows(&bench, cx), ["shell.inner"]);
    }

    #[gpui_kit::test]
    fn keys_and_the_mouse_go_back(cx: &mut TestAppContext) {
        let (bench, view) = drill(cx);
        for how in ["alt-left", "escape", "mouse"] {
            go_to(&bench, &view, "look.colours", cx);
            // From the page itself, not from an input.
            bench.update(cx, |window, cx| {
                let focus = gpui_kit::Focusable::focus_handle(view.read(cx), cx);
                window.focus(&focus, cx);
            });
            if how == "mouse" {
                bench.update(cx, |window, cx| {
                    let button = MouseButton::Navigate(NavigationDirection::Back);
                    let at = window.find("section:look.colours").bounds().center();
                    window.pointer_down(at, button, cx);
                    window.pointer_up(at, button, cx);
                });
                bench.settle(cx);
            } else {
                press(&bench, how, cx);
            }
            assert_eq!(current(&view, cx), "look", "{how}");
        }
        press(&bench, "escape", cx);
        press(&bench, "escape", cx);
        assert_eq!(current(&view, cx), "");
        let went = bench.update(cx, |window, cx| {
            view.update(cx, |view, cx| view.back(window, cx))
        });
        assert!(!went, "the first page has no way back");
    }

    #[gpui_kit::test]
    fn escape_ends_a_search_first_and_leaves_an_input_alone(cx: &mut TestAppContext) {
        let (bench, view) = drill(cx);
        go_to(&bench, &view, "look", cx);
        bench.type_into("Search settings", "front", cx);
        bench.settle(cx);
        assert!(bench.has("place:look.colours.front", cx));
        press(&bench, "escape", cx);
        assert_eq!(current(&view, cx), "look");
        // In the search field still.
        press(&bench, "escape", cx);
        assert_eq!(current(&view, cx), "look");
    }

    #[gpui_kit::test]
    fn going_back_finds_the_page_as_it_was(cx: &mut TestAppContext) {
        let (bench, view) = drill(cx);
        go_to(&bench, &view, "look", cx);
        bench.update(cx, |window, cx| {
            let down = ScrollDelta::Pixels(point(px(0.), px(-5000.)));
            window.scroll("setting:look.size", down, cx);
        });
        bench.settle(cx);
        let offset = |cx: &mut TestAppContext| view.read_with(cx, |view, _| view.scroll.offset());
        let before = offset(cx);
        assert!(before.y < px(0.));
        click(&bench, "open:look.colours", cx);
        assert_eq!(offset(cx).y, px(0.));
        press(&bench, "alt-left", cx);
        assert_eq!(offset(cx), before);
        // The row has the focus.
        press(&bench, "enter", cx);
        assert_eq!(current(&view, cx), "look.colours");
    }

    #[gpui_kit::test]
    fn a_result_or_a_shown_setting_has_the_whole_way(cx: &mut TestAppContext) {
        let (bench, view) = drill(cx);
        bench.type_into("Search settings", "front", cx);
        bench.settle(cx);
        // One list, though the options say to filter.
        let style = view.read_with(cx, |view, _| view.options().search);
        assert_eq!(style, Some(SearchStyle::Filter));
        click(&bench, "place:look.colours.front", cx);
        assert_eq!(current(&view, cx), "look.colours");
        click(&bench, "settings:back", cx);
        assert_eq!(current(&view, cx), "look");
        show(&bench, &view, &key_path("shell.inner.back"), cx);
        click(&bench, "way:shell", cx);
        assert_eq!(current(&view, cx), "shell");
    }

    #[gpui_kit::test]
    fn a_row_says_what_is_in_it(cx: &mut TestAppContext) {
        let (bench, _) = drill(cx);
        let set = |path: &str, value, cx: &mut TestAppContext| {
            let path = key_path(path);
            bench.form.update(cx, |form, cx| form.set(&path, value, cx));
        };
        set("look.colours.back", Value::Str("red".into()), cx);
        set("delay", Value::Int(51), cx);
        assert!(bench.has("mark:group:", cx) && !bench.has("mark:look", cx));
        let label = bench.update(cx, |window, _| {
            let id = ElementId::Name("open:look".into());
            window.find(id).label().map(str::to_owned)
        });
        assert_eq!(label.as_deref(), Some("Look, 1 changed"));
    }

    #[gpui_kit::test]
    fn a_long_title_ends_before_what_is_after_it(cx: &mut TestAppContext) {
        const TITLE: &str = "Everything about how the windows of this app look and move";
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Look {
            size: i64,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            #[file(title = "Everything about how the windows of this app look and move")]
            look: Look,
        }
        let app = App {
            look: Look { size: 1 },
        };
        let options = Options {
            layout: Layout::DrillDown,
            ..Options::default()
        };
        let (bench, _) = open_view(&app, (360., 600.), Controls::new(), options, cx);
        assert!(bench.texts(TITLE, cx)[0].right() <= bench.texts("1 changed", cx)[0].left());
        bench.update(cx, |window, _| {
            window.find_by_label(&format!("{TITLE}, 1 changed"));
        });
    }

    #[gpui_kit::test]
    fn only_changed_keeps_the_page_or_goes_up(cx: &mut TestAppContext) {
        let (bench, view) = drill(cx);
        let size = key_path("look.size");
        bench
            .form
            .update(cx, |form, cx| form.set(&size, Value::Int(1), cx));
        go_to(&bench, &view, "look.colours", cx);
        click(&bench, "settings:only-changed", cx);
        assert_eq!(current(&view, cx), "look");
        assert_eq!(rows(&bench, cx), [""; 0]);
        click(&bench, "settings:back", cx);
        assert_eq!(rows(&bench, cx), ["look"]);
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Expert {
        #[file(advanced)]
        volume: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Hiding {
        start: bool,
        expert: Expert,
    }

    /// Back from a page that was only there for what was asked for.
    #[gpui_kit::test]
    fn going_back_from_a_hidden_page_keeps_the_keys(cx: &mut TestAppContext) {
        for controls in both() {
            let options = Options {
                layout: Layout::DrillDown,
                advanced_switch: false,
                ..Options::default()
            };
            let (bench, view) = open_view(&Hiding::default(), (1000., 350.), controls, options, cx);
            show(&bench, &view, &key_path("expert.volume"), cx);
            assert_eq!(current(&view, cx), "expert");
            click(&bench, "settings:back", cx);
            assert_eq!(current(&view, cx), "");
            assert!(!bench.has("open:expert", cx));
            press(&bench, "ctrl-f", cx);
            bench.update(cx, |window, cx| window.input("start", cx));
            bench.settle(cx);
            assert_eq!(bench.text("Search settings", cx), "start");
            press(&bench, "escape", cx);
            // Nothing takes the focus when the row is there again.
            assert!(view.read_with(cx, |view, _| view.returned.is_none()));
        }
    }
}
