//! The gallery's page: a switch between the looks, and the sections below it.

mod buttons;
mod colours;
mod editors;
mod fields;
mod messages;
mod popups;
mod settings;
mod switches;

// The test of the gallery doesn't use all of it.
#[allow(dead_code)]
#[path = "../../looks/apps.rs"]
pub mod looks;

use beals_widgets::{Segment, Segmented, with_middle_scroll};
use fields::Fields;
use gpui_kit::component::{ActiveTheme, ThemeMode};
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, SharedString, Styled, TestSupportExt, Window, div, px,
};
pub use looks::Look;
use looks::{pcpanel, tavo};
use settings::Settings;

/// The look that is set, and its colours for what isn't a widget.
#[derive(Clone, Copy)]
pub struct Paper {
    pub look: Look,
    pub text: Hsla,
    pub muted: Hsla,
    pub line: Hsla,
}

pub struct Page {
    pub look: Look,
    /// Dark in the window: only the pictures set another.
    pub mode: ThemeMode,
    /// The only section to show, for its picture.
    pub only: Option<&'static str>,
    note: Option<SharedString>,
    /// Of the kit's theme, before an app's was set.
    fonts: [SharedString; 2],
    pub fields: Fields,
    settings: Settings,
    pub scroll: ScrollHandle,
}

impl Page {
    /// `missing` are the apps whose checkouts weren't found.
    pub fn new(missing: &[&str], window: &mut Window, cx: &mut App) -> Page {
        let theme = cx.theme();
        let fonts = [theme.font_family.clone(), theme.mono_font_family.clone()];
        let missing = missing.join(", ");
        let page = Page {
            look: Look::Tavo,
            mode: ThemeMode::Dark,
            only: None,
            note: (!missing.is_empty()).then(|| {
                format!("No checkout beside this one: {missing}. Its fonts and icons are missing.")
                    .into()
            }),
            fonts,
            fields: Fields::new(window, cx),
            settings: Settings::new(window, cx),
            scroll: ScrollHandle::new(),
        };
        page.apply(cx);
        page
    }

    pub fn apply(&self, cx: &mut App) {
        looks::apply(self.look, self.mode, &self.fonts, cx);
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &cx.theme().colors;
        let fill = colors.background;
        let paper = Paper {
            look: self.look,
            text: colors.foreground,
            muted: colors.muted_foreground,
            line: colors.border,
        };
        let page = cx.entity();
        let looks = [
            Segment::new(Look::Tavo, "tavo"),
            Segment::new(Look::PcPanel, "PCPanel-rs"),
            Segment::new(Look::Plain, "Plain"),
        ];
        let looks = Segmented::new("look", looks, Some(self.look)).on_change(move |look, _, cx| {
            page.update(cx, |page, cx| {
                page.look = look;
                page.apply(cx);
                cx.notify();
            });
        });
        let top = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .p(px(16.))
            .border_b_1()
            .border_color(paper.line)
            .child(looks)
            .children(self.note.clone());
        let all = [
            (
                "buttons",
                buttons::section(paper, window, cx).into_any_element(),
            ),
            (
                "switches",
                switches::section(paper, window, cx).into_any_element(),
            ),
            (
                "popups",
                popups::section(paper, window, cx).into_any_element(),
            ),
            (
                "colours",
                colours::section(paper, window, cx).into_any_element(),
            ),
            (
                "fields",
                self.fields.section(paper, window, cx).into_any_element(),
            ),
            (
                "editors",
                editors::section(paper, window, cx).into_any_element(),
            ),
            ("messages", messages::section(paper).into_any_element()),
            ("settings", self.settings.section(paper).into_any_element()),
        ];
        let only = self.only;
        let shown = all
            .into_iter()
            .filter_map(move |(name, section)| match only {
                None => Some(section),
                // Wrapped, so that its picture can be measured.
                Some(only) => (only == name).then(|| {
                    let wrapped = div().id("only").test_support().child(section);
                    wrapped.into_any_element()
                }),
            });
        let sections = div()
            .id("sections")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(28.))
            .p(px(24.))
            .children(shown);
        let sections = with_middle_scroll(sections, &self.scroll, window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(fill)
            .text_color(paper.text)
            .child(top)
            .child(sections)
    }
}

/// Before the window opens.
pub fn init(cx: &mut App) {
    looks::init(cx);
}

/// Rows under a title.
fn group(title: &'static str) -> Div {
    let title = div().font_weight(FontWeight::SEMIBOLD).child(title);
    div().flex().flex_col().gap(px(12.)).child(title)
}

/// Widgets side by side, after what they are.
fn row(paper: Paper, name: impl Into<SharedString>) -> Div {
    let name = div()
        .w(px(130.))
        .flex_none()
        .text_size(px(12.))
        .text_color(paper.muted)
        .child(name.into());
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(name)
}

/// Beside what PCPanel-rs's look couldn't take from the app: the owner decides on it.
fn judge(paper: Paper, why: &'static str) -> Option<Div> {
    let note = div().text_size(px(12.)).text_color(paper.text);
    (paper.look == Look::PcPanel).then(|| note.child(format!("Please judge: {why}")))
}

/// A value that stays from frame to frame.
fn state<T: 'static>(
    id: impl Into<SharedString>,
    start: T,
    window: &mut Window,
    cx: &mut App,
) -> Entity<T> {
    window.use_keyed_state(id.into(), cx, |_, _| start)
}

/// Puts a new value there: a widget's `on_change`.
fn set<T: 'static>(state: &Entity<T>) -> impl Fn(T, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |new, _, cx| {
        state.update(cx, |value, cx| {
            *value = new;
            cx.notify();
        });
    }
}
