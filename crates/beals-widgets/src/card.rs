//! The card.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement, Pixels, Refineable, RenderOnce,
    SharedString, StyleRefinement, Styled, Window, div,
};

use crate::style::Drawn;
use crate::{Font, Kind, Surface, style};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardLook {
    pub surface: Surface,
    /// Stacks the title row and the children, this far apart. Else the card is a plain block.
    pub gap: Option<Pixels>,
    pub title: Font,
    pub title_color: Option<Hsla>,
    /// Between the title and what is beside it.
    pub title_gap: Pixels,
}

/// A box around a part of a page. Its own `Styled` calls win over the look.
#[derive(IntoElement)]
pub struct Card {
    kind: Kind,
    title: Option<SharedString>,
    suffix: Option<AnyElement>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Card {
    pub fn new() -> Self {
        Card {
            kind: Kind::DEFAULT,
            title: None,
            suffix: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Beside the title, over the rest of its line.
    #[must_use]
    pub fn header_suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }
}

impl Default for Card {
    fn default() -> Self {
        Card::new()
    }
}

impl ParentElement for Card {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Card {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Card {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = style(cx).card.get(self.kind);
        let header = (self.title.is_some() || self.suffix.is_some()).then(|| {
            let row = || div().flex().items_center().gap(look.title_gap);
            let title = self.title.map(|title| {
                let line = div().draw_font(&look.title).child(title);
                line.when_some(look.title_color, Styled::text_color)
            });
            let suffix = self
                .suffix
                .map(|suffix| row().flex_1().min_w_0().child(suffix));
            row().children(title).children(suffix)
        });
        let mut card = div()
            .when_some(look.gap, |card, gap| card.flex().flex_col().gap(gap))
            .draw_surface(&look.surface);
        card.style().refine(&self.style);
        card.children(header).children(self.children)
    }
}

#[cfg(test)]
mod tests {
    // No glob: it would bring gpui's `test` in over the standard one.
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Context, IntoElement, ParentElement, Render, Styled, TestAppContext, Window,
        blue, div, green, px, red,
    };

    use super::{Card, CardLook};
    use crate::{Looks, Style, Surface, set_style};

    struct Page;

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let card = Card::new().w(px(100.)).h(px(40.));
            div().child(card.bg(green()).border_color(blue()))
        }
    }

    #[gpui_kit::test]
    fn a_callers_fill_and_border_win(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let mut style = Style::plain(cx.theme());
            style.card = Looks::new(CardLook {
                surface: Surface {
                    fill: Some(red().into()),
                    border: Some(red()),
                    border_width: px(1.),
                    ..Surface::default()
                },
                ..CardLook::default()
            });
            set_style(style, cx);
        });
        let window = cx.add_window(|_, _| Page);
        let quads = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.painted_quads()
        });
        let quads = quads.expect("the window is open");
        assert!(quads.iter().any(|q| q.background == green().into()));
        assert!(quads.iter().any(|q| q.border_color == blue()));
        assert!(!quads.iter().any(|q| q.background == red().into()));
        assert!(!quads.iter().any(|q| q.border_color == red()));
    }
}
