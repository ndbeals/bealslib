//! The gallery's page: a switch between the looks, and the sections below it.

mod buttons;
mod colours;
mod popups;
mod switches;

#[path = "../../looks/pcpanel.rs"]
pub mod pcpanel;
#[path = "../../looks/tavo.rs"]
pub mod tavo;

use beals_widgets::{Segment, Segmented, Style, set_style};
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{
    App, Context, Div, Entity, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative, rgb,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Tavo,
    PcPanel,
    Plain,
}

/// The look that is set, and its colours for what isn't a widget.
#[derive(Clone, Copy)]
pub struct Paper {
    pub look: Look,
    pub fill: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub line: Hsla,
}

pub struct Page {
    look: Look,
    note: Option<SharedString>,
    /// Of the kit's theme, before an app's was set.
    fonts: [SharedString; 2],
}

impl Page {
    /// `missing` are the apps whose fonts weren't found.
    pub fn new(missing: &[&str], cx: &mut App) -> Page {
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = cx.theme();
        let page = Page {
            look: Look::Tavo,
            note: (!missing.is_empty())
                .then(|| {
                    format!(
                        "Fonts not found: {}. Its text looks wrong.",
                        missing.join(", ")
                    )
                })
                .map(SharedString::from),
            fonts: [theme.font_family.clone(), theme.mono_font_family.clone()],
        };
        page.apply(cx);
        page
    }

    /// What each app sets for its whole window, then the widgets' style.
    fn apply(&self, cx: &mut App) {
        let [ui, mono] = self.fonts.clone();
        let (size, ui, mono) = match self.look {
            Look::Tavo => (14., "Inter".into(), "JetBrains Mono".into()),
            Look::PcPanel => (16., "IBM Plex Sans".into(), "IBM Plex Mono".into()),
            Look::Plain => (16., ui, mono),
        };
        Theme::update(cx, |theme| {
            theme.font_size = px(size);
            theme.font_family = ui;
            theme.mono_font_family = mono;
        });
        let style = match self.look {
            Look::Tavo => tavo::style(),
            Look::PcPanel => pcpanel::style(),
            Look::Plain => Style::plain(cx.theme()),
        };
        set_style(style, cx);
    }

    fn paper(&self, cx: &App) -> Paper {
        let look = self.look;
        match look {
            Look::Tavo => {
                let p = tavo::Palette::dark();
                Paper {
                    look,
                    fill: p.background,
                    text: p.text,
                    muted: p.muted_text,
                    line: p.border,
                }
            }
            Look::PcPanel => {
                let p = pcpanel::Palette::dark();
                Paper {
                    look,
                    // Its `canvas`, which no widget uses.
                    fill: rgb(0x0b0c0f).into(),
                    text: p.text_1,
                    muted: p.text_2,
                    line: p.line,
                }
            }
            Look::Plain => {
                let c = &cx.theme().colors;
                Paper {
                    look,
                    fill: c.background,
                    text: c.foreground,
                    muted: c.muted_foreground,
                    line: c.border,
                }
            }
        }
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let paper = self.paper(cx);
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
            .child(colours::section(paper, window, cx));
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(paper.fill)
            .text_color(paper.text)
            .child(top)
            .child(sections);
        match paper.look {
            // Its window's line height.
            Look::PcPanel => body.line_height(relative(1.3)),
            Look::Tavo | Look::Plain => body,
        }
    }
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
