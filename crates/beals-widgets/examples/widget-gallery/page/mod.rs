//! The gallery's page: a switch between the looks, and the sections below it.

mod buttons;
mod colours;
mod fields;
mod messages;
mod popups;
mod settings;
mod switches;

#[path = "../../looks/pcpanel.rs"]
pub mod pcpanel;
#[path = "../../looks/tavo.rs"]
pub mod tavo;

use beals_widgets::{Segment, Segmented, Style, set_style};
use fields::Fields;
use gpui_kit::base::{Root, RootPlugin};
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, Global, Hsla, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    px, relative, rgb,
};
use settings::Settings;

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Tavo,
    PcPanel,
    Plain,
}

impl Global for Look {}

/// The look that is set, and its colours for what isn't a widget.
#[derive(Clone, Copy)]
pub struct Paper {
    pub look: Look,
    pub text: Hsla,
    pub muted: Hsla,
    pub line: Hsla,
}

pub struct Page {
    look: Look,
    note: Option<SharedString>,
    /// Of the kit's theme, before an app's was set.
    fonts: [SharedString; 2],
    fields: Fields,
    settings: Settings,
}

impl Page {
    /// `missing` are the apps whose checkouts weren't found.
    pub fn new(missing: &[&str], window: &mut Window, cx: &mut App) -> Page {
        let theme = cx.theme();
        let fonts = [theme.font_family.clone(), theme.mono_font_family.clone()];
        let missing = missing.join(", ");
        let page = Page {
            look: Look::Tavo,
            note: (!missing.is_empty()).then(|| {
                format!("No checkout beside this one: {missing}. Its fonts and icons are missing.")
                    .into()
            }),
            fonts,
            fields: Fields::new(window, cx),
            settings: Settings::new(window, cx),
        };
        page.apply(cx);
        page
    }

    /// What each app sets for its whole window, then the widgets' style.
    fn apply(&self, cx: &mut App) {
        // The font size, the fonts, and the colours of the page, its text, dimmed text and lines.
        let app = match self.look {
            Look::Tavo => {
                let p = tavo::Palette::dark();
                let colors = [p.background, p.text, p.muted_text, p.border];
                Some((14., ["Inter", "JetBrains Mono"], colors))
            }
            Look::PcPanel => {
                let p = pcpanel::Palette::dark();
                // The first is its `canvas`, which no widget uses.
                let colors = [rgb(0x0b0c0f).into(), p.text_1, p.text_2, p.line];
                Some((16., ["IBM Plex Sans", "IBM Plex Mono"], colors))
            }
            Look::Plain => None,
        };
        Theme::change(ThemeMode::Dark, None, cx);
        Theme::update(cx, |theme| {
            theme.font_size = px(16.);
            [theme.font_family, theme.mono_font_family] = self.fonts.clone();
            if let Some((size, [ui, mono], [fill, text, muted, line])) = app {
                theme.font_size = px(size);
                theme.font_family = ui.into();
                theme.mono_font_family = mono.into();
                theme.colors.background = fill;
                theme.colors.foreground = text;
                theme.colors.muted_foreground = muted;
                theme.colors.border = line;
            }
        });
        let style = match self.look {
            Look::Tavo => tavo::style(),
            Look::PcPanel => pcpanel::style(),
            Look::Plain => Style::plain(cx.theme()),
        };
        set_style(style, cx);
        cx.set_global(self.look);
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
        let sections = div()
            .id("sections")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(28.))
            .p(px(24.))
            .child(buttons::section(paper, window, cx))
            .child(switches::section(paper, window, cx))
            .child(popups::section(paper, window, cx))
            .child(colours::section(paper, window, cx))
            .child(self.fields.section(paper, window, cx))
            .child(messages::section(paper))
            .child(self.settings.section(paper));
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

/// What PCPanel-rs sets for its whole window. Dialogs and notices aren't in the page.
struct Lines;

impl Render for Lines {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl RootPlugin for Lines {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, cx: &mut App) {
        if cx.try_global::<Look>() == Some(&Look::PcPanel) {
            surface.style().text.line_height = Some(relative(1.3));
        }
    }
}

/// Before the window opens.
pub fn init(cx: &mut App) {
    Root::register_plugin::<Lines>(cx, |_, _| Lines);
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
