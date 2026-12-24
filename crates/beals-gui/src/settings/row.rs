//! A setting's row: what is around every control, whoever draws it.

use beals_config::KeyPath;
use gpui_kit::base::{TestSupportExt, TestTextExt};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, Window, div,
};

use super::controls::{Controls, Row};
use super::parts::{Button, Kind, Title, frame};
use super::{Section, SettingField};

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

/// A problem's text as a sentence. It starts in lower case, as it can go after a path.
pub(super) fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
}

/// The theme's colour of what is wrong, or its darker red where that can't be read: the kit's light theme.
pub(super) fn danger_text(cx: &App) -> Hsla {
    let theme = cx.theme();
    crate::readable(theme.danger, theme.background, theme.red)
}

/// The same for a problem that doesn't block. The kit has no yellow that reads on white.
fn warning_text(cx: &App) -> Hsla {
    let theme = cx.theme();
    crate::readable(theme.warning, theme.background, theme.foreground)
}

/// The next row of a column, with a line above it if what is above it is a row too.
pub(super) fn next_row(row: AnyElement, is_after_row: &mut bool, cx: &App) -> AnyElement {
    let has_line = std::mem::replace(is_after_row, true);
    div()
        .w_full()
        .when(has_line, |row| {
            row.border_t_1().border_color(cx.theme().border)
        })
        .child(row)
        .into_any_element()
}

/// Lucide's `trash`, which isn't among gpui-kit's default icons.
const BIN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 11v6"/><path d="M14 11v6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>"#;

pub(super) fn bin() -> Icon {
    Icon::empty().data(BIN.as_bytes())
}

/// What a row has besides its field.
#[derive(Default)]
pub(super) struct Around<'a> {
    pub descriptions: Descriptions,
    /// Goes around the control, to focus the control from outside.
    pub focus: Option<&'a FocusHandle>,
    /// Whether to say that the setting is an advanced one.
    pub advanced: bool,
    /// Whether the heading above says the title already.
    pub untitled: bool,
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
        untitled,
        control,
    } = around;
    let mut field = field.clone();
    let said_around = std::mem::take(&mut field.said);
    field.look.descriptions = descriptions;
    let item = field.item();
    let is_wide = control.is_none() && field.is_wide();
    let control = control.unwrap_or_else(|| field.control(window, cx));
    let control = match focus {
        Some(focus) => div().track_focus(focus).child(control).into_any_element(),
        None => control,
    };
    // Not again what a row inside the control says.
    let problem = field.problem(cx);
    let mut said = field.said.take();
    let problem = problem.filter(|problem| !said.contains(&problem.path));
    said.extend(problem.as_ref().map(|problem| problem.path.clone()));
    let mut said_around = said_around.borrow_mut();
    said.retain(|path| !said_around.contains(path));
    said_around.append(&mut said);
    let problem = problem.map(|problem| {
        let colour = if problem.blocks {
            danger_text(cx)
        } else {
            warning_text(cx)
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
            true => sentence(&problem.message),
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
            .color(cx.theme().muted_foreground)
            .icon(IconName::Undo2)
            .tooltip("Reset to the default")
            .name(format!("Reset {}", item.title))
            .on_click(move |_, _, cx| field.reset(cx))
    });
    let title = Title {
        text: (!untitled).then(|| item.title.clone().into()),
        icon: item.icon.filter(|_| !untitled).map(named_icon),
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
        text: Some(row.title.clone()),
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

/// A section's icon, or an empty place of the same size if only another of its `siblings` has one, so that their titles
/// are in line.
pub(super) fn icon_slot(section: &Section, siblings: &[Section]) -> Option<Icon> {
    let icon = match section.icon {
        Some(name) => named_icon(name),
        None if siblings.iter().any(|sibling| sibling.icon.is_some()) => Icon::empty(),
        None => return None,
    };
    Some(icon.small())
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
    use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
    #[cfg(feature = "widgets")]
    use gpui_kit::px;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, TestAppContext};

    use super::{danger_text, paragraphs, warning_text};
    use crate::settings::testing::{Page, both};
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
        assert!(page.shows("Must be 1 to 50", cx));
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
        // Not with a capital: a path comes first.
        assert!(page.shows("[1]: expected a string, found a whole number", cx));
    }

    #[gpui_kit::test]
    fn the_text_of_a_problem_can_be_read(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                Theme::change(mode, None, cx);
                let page = cx.theme().background;
                for colour in [danger_text(cx), warning_text(cx)] {
                    assert!(crate::contrast(colour, page) >= 4.5, "{mode:?}: {colour}");
                }
            }
            // Dark, both are the theme's own.
            assert_eq!(danger_text(cx), cx.theme().danger);
            assert_eq!(warning_text(cx), cx.theme().warning);
        });
    }

    #[gpui_kit::test]
    fn the_reset_button_covers_no_text(cx: &mut TestAppContext) {
        for controls in both() {
            let page = Page::open(&Settings::default(), SaveMode::Draft, controls, cx);
            #[cfg(feature = "widgets")]
            page.update(cx, |_, cx| {
                // As large as in PCPanel-rs's look.
                let mut style = beals_widgets::style(cx).clone();
                fn large(shape: &mut beals_widgets::Shape) {
                    (shape.width, shape.height) = (Some(px(30.)), Some(px(30.)));
                }
                style.sizes = beals_widgets::Looks::new(large as fn(&mut _));
                beals_widgets::set_style(style, cx);
            });
            page.form.update(cx, |form, cx| {
                form.set(&key_path("delay"), Value::Int(9), cx);
            });
            let hint = page.texts("How long to wait.", cx)[0];
            let reset = page.update(cx, |window, _| window.find("reset:delay").bounds());
            assert!(reset.bottom() <= hint.top(), "{reset:?} over {hint:?}");
        }
    }

    #[test]
    fn a_doc_comments_lines_are_joined() {
        assert_eq!(paragraphs("One\ntwo.\n\nThree."), "One two.\n\nThree.");
        assert_eq!(paragraphs(""), "");
    }
}
