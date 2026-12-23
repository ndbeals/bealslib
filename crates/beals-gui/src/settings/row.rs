//! A setting's row: what is around every control, whoever draws it.

use beals_config::KeyPath;
use gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use super::SettingField;
use super::controls::{Controls, Row};
use super::parts::{Button, Kind};

/// Where a page shows the descriptions of its settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Descriptions {
    /// Under the title.
    #[default]
    Below,
    /// Over an icon beside the title.
    Tooltip,
    Hidden,
}

/// A setting's row: its title, description and control, what is wrong with it, and a button to reset it.
///
/// Its parts have the ids `setting:<path>`, `problem:<path>` and `reset:<path>`.
pub fn row(
    field: &SettingField,
    descriptions: Descriptions,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let around = Around {
        descriptions,
        ..Around::default()
    };
    row_with(field, around, window, cx)
}

/// What a row has besides its field.
#[derive(Default)]
pub(super) struct Around<'a> {
    pub descriptions: Descriptions,
    /// Goes around the control, to focus the control from outside.
    pub focus: Option<&'a FocusHandle>,
    /// Whether to say that the setting is an advanced one.
    pub advanced: bool,
    /// In place of the setting's control.
    pub control: Option<AnyElement>,
}

pub(super) fn row_with(
    field: &SettingField,
    around: Around,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Around {
        descriptions,
        focus,
        advanced,
        control,
    } = around;
    let mut field = field.clone();
    field.look.descriptions = descriptions;
    let item = field.item();
    let is_wide = control.is_none() && field.is_wide();
    let control = control.unwrap_or_else(|| field.control(window, cx));
    let control = match focus {
        Some(focus) => div().track_focus(focus).child(control).into_any_element(),
        None => control,
    };
    let problem = field.problem(cx).map(|problem| {
        let colour = if problem.blocks {
            cx.theme().danger
        } else {
            cx.theme().warning
        };
        // One inside a list or a table says where.
        let inside = KeyPath(
            problem
                .path
                .0
                .get(item.path.0.len()..)
                .unwrap_or_default()
                .to_vec(),
        );
        let message = match inside.0.is_empty() {
            true => problem.message,
            false => format!("{inside}: {}", problem.message),
        };
        let message = SharedString::from(message);
        div()
            .id(field.id("problem"))
            .test_support()
            .text_sm()
            .text_color(colour)
            .child(div().child(message.clone()).test_text(message))
    });
    let reset = field.can_reset(cx).then(|| {
        let field = field.clone();
        Button::new(field.id("reset"), Kind::Ghost, &field.controls)
            .smaller()
            .icon(IconName::Undo2)
            .tooltip("Reset to the default")
            .name(format!("Reset {}", item.title))
            .on_click(move |_, _, cx| field.reset(cx))
    });
    let icon = item.icon.map(named_icon);
    let title = Title {
        text: item.title.clone().into(),
        icon,
        doc: paragraphs(&item.doc).into(),
        descriptions,
        advanced,
    };
    frame(
        field.id("setting"),
        title,
        reset,
        control,
        is_wide,
        &field.controls,
        cx,
    )
    .children(problem)
    .into_any_element()
}

/// The row of something that isn't a setting.
pub(super) fn extra_row(
    row: &Row,
    controls: &Controls,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let title = Title {
        text: row.title.clone(),
        icon: None,
        doc: SharedString::default(),
        descriptions: Descriptions::Hidden,
        advanced: false,
    };
    let id = ElementId::Name(format!("row:{}:{}", row.section, row.id).into());
    let control = (row.draw)(window, cx);
    frame(id, title, None, control, false, controls, cx).into_any_element()
}

/// The icon in the app's assets with this name: `icons/<name>.svg`.
pub(super) fn named_icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}

struct Title {
    text: SharedString,
    icon: Option<Icon>,
    doc: SharedString,
    descriptions: Descriptions,
    advanced: bool,
}

fn frame(
    id: ElementId,
    title: Title,
    reset: Option<Button>,
    control: AnyElement,
    wide: bool,
    #[cfg_attr(not(feature = "widgets"), expect(unused))] controls: &Controls,
    cx: &App,
) -> impl ParentElement + IntoElement {
    let Title {
        text,
        icon,
        doc,
        descriptions,
        advanced,
    } = title;
    let shown = |descriptions_of| descriptions == descriptions_of && !doc.is_empty();
    let muted = cx.theme().muted_foreground;
    let tooltip = shown(Descriptions::Tooltip).then(|| {
        let doc = doc.clone();
        div()
            .id("description")
            .text_color(muted)
            .child(Icon::new(IconName::Info).small())
            .map(|icon| {
                #[cfg(feature = "widgets")]
                if controls.draws_widgets() {
                    return icon.tooltip(beals_widgets::tooltip(doc));
                }
                icon.tooltip(move |window, cx| Tooltip::new(doc.clone()).build(window, cx))
            })
    });
    let row = v_flex().id(id).test_support().w_full();
    #[cfg(feature = "widgets")]
    if controls.draws_widgets() {
        use beals_widgets::{Kind, SettingRow, Tag, style};
        let words = SettingRow::new(text)
            .when_some(icon, SettingRow::icon)
            .when_some(tooltip, SettingRow::beside)
            .when(advanced, |words| {
                let mark = Tag::new(Kind::DEFAULT, "Advanced").test_text("Advanced");
                words.beside(mark)
            })
            .when_some(reset, SettingRow::beside)
            .when(shown(Descriptions::Below), |words| words.hint(doc));
        let padding = style(cx).row.padding;
        // Such a look leaves the space between rows to what they are in. PCPanel-rs's are 14 apart.
        let row = row.when(padding.top + padding.bottom == gpui_kit::px(0.), |row| {
            row.py(gpui_kit::px(7.))
        });
        if !wide {
            return row.child(words.control(control));
        }
        let control = div().w_full().child(control);
        let control = control.pl(padding.left).pr(padding.right);
        return row.child(words).child(control.pb(padding.bottom));
    }
    let words = v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .children(icon.map(|icon| icon.small().flex_none()))
                .child(div().min_w_0().child(text.clone()).test_text(text))
                .children(tooltip)
                .when(advanced, |line| {
                    let mark = Tag::secondary().small().child("Advanced");
                    line.child(mark.test_text("Advanced"))
                })
                .children(reset),
        )
        .when(shown(Descriptions::Below), |words| {
            let doc = div()
                .text_sm()
                .text_color(muted)
                .child(doc.clone())
                .test_text(doc);
            words.child(doc)
        });
    let row = row.py_2().gap_1();
    if wide {
        row.child(words).child(div().w_full().child(control))
    } else {
        row.child(
            h_flex()
                .w_full()
                .gap_4()
                .child(words)
                .child(div().flex_none().child(control)),
        )
    }
}

/// A doc comment for a page: its lines joined, with its paragraphs apart.
pub(super) fn paragraphs(doc: &str) -> String {
    let paragraphs = doc.split("\n\n");
    let joined = paragraphs.map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
    joined.collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use beals_config::{ConfigFile, FileType, Value};
    use gpui_kit::component::button::Button;
    use gpui_kit::{AppContext, TestAppContext};

    use super::paragraphs;
    use crate::settings::testing::Page;
    use crate::settings::{Controls, FileStore, Form, SaveMode, key_path};

    #[derive(Clone, Debug, PartialEq, FileType)]
    struct Settings {
        /// How long to wait.
        #[file(range = 1..=50)]
        delay: i64,
        names: Vec<String>,
    }

    impl Default for Settings {
        fn default() -> Self {
            Settings {
                delay: 5,
                names: Vec::new(),
            }
        }
    }

    impl ConfigFile for Settings {}

    /// A control of the app's own, which sets the delay to 9, and then to 99.
    fn stepper() -> Controls {
        Controls::new().at("delay", |field, _, _| {
            let field = field.clone();
            Button::new(field.id("control")).on_click(move |_, _, cx| {
                let new = if field.read(cx) == Some(5) { 9 } else { 99 };
                field.write::<i64>(&new, cx);
            })
        })
    }

    #[gpui_kit::test]
    fn a_replaced_control_keeps_its_problem_and_reset(cx: &mut TestAppContext) {
        let page = Page::open(&Settings::default(), SaveMode::Draft, stepper(), cx);
        assert!(!page.has("reset:delay", cx) && !page.has("problem:delay", cx));
        page.click("control:delay", cx);
        assert!(page.has("reset:delay", cx) && !page.has("problem:delay", cx));
        page.click("control:delay", cx);
        assert!(page.shows("must be 1 to 50", cx));
        page.click("reset:delay", cx);
        assert_eq!(page.get("delay", cx), Some(Value::Int(5)));
        assert!(!page.has("reset:delay", cx) && !page.has("problem:delay", cx));
    }

    #[gpui_kit::test]
    fn a_control_changes_the_file_and_its_comments_stay(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, "# mine\ndelay = 5 # seconds\n").unwrap();
        let store = FileStore::<Settings>::open("test", &path).unwrap();
        let form = cx.new(|_| Form::new(store).save_mode(SaveMode::Each));
        let page = Page::with_form(form, stepper(), cx);
        page.click("control:delay", cx);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "# mine\ndelay = 9 # seconds\n");
    }

    #[gpui_kit::test]
    fn a_row_shows_its_title_and_description(cx: &mut TestAppContext) {
        let page = Page::open(&Settings::default(), SaveMode::Draft, Controls::new(), cx);
        assert!(page.shows("Delay", cx) && page.shows("How long to wait.", cx));
    }

    #[gpui_kit::test]
    fn a_problem_inside_a_list_says_where(cx: &mut TestAppContext) {
        let page = Page::open(&Settings::default(), SaveMode::Draft, Controls::new(), cx);
        let numbers = Value::List(vec![Value::Str("a".into()), Value::Int(1)]);
        page.form
            .update(cx, |form, cx| form.set(&key_path("names"), numbers, cx));
        assert!(page.shows("[1]: expected a string, found a whole number", cx));
    }

    #[test]
    fn a_doc_comments_lines_are_joined() {
        assert_eq!(paragraphs("One\ntwo.\n\nThree."), "One two.\n\nThree.");
        assert_eq!(paragraphs(""), "");
    }
}
