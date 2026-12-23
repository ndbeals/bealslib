//! The banner: a message across a page, or a note box.

use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement, Pixels, Refineable, RenderOnce,
    SharedString, StyleRefinement, Styled, Window, div,
};

use crate::style::Drawn;
use crate::{Button, Font, Kind, Surface, style};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BannerLook {
    /// The box, and the text's font and colour.
    pub surface: Surface,
    /// Between the icon, the text and the action.
    pub gap: Pixels,
    /// The side of the icon.
    pub icon_size: Pixels,
    /// Else the text's.
    pub icon_color: Option<Hsla>,
    pub detail: Font,
    /// Else the text's.
    pub detail_color: Option<Hsla>,
}

/// As wide as what holds it. Its own `Styled` calls win over the look; its children go under the text.
#[derive(IntoElement)]
pub struct Banner {
    kind: Kind,
    text: SharedString,
    detail: Option<SharedString>,
    icon: Option<Icon>,
    action: Option<Button>,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl Banner {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Banner {
            kind: Kind::DEFAULT,
            text: text.into(),
            detail: None,
            icon: None,
            action: None,
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// A second line under the text.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Before the text.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// After the text.
    #[must_use]
    pub fn action(mut self, action: Button) -> Self {
        self.action = Some(action);
        self
    }
}

impl ParentElement for Banner {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Banner {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Banner {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = style(cx).banner.get(self.kind);
        let icon = self.icon.map(|icon| {
            let icon = icon.size(look.icon_size).flex_none();
            icon.when_some(look.icon_color, Styled::text_color)
        });
        let detail = self.detail.map(|detail| {
            div()
                .draw_font(&look.detail)
                .when_some(look.detail_color, Styled::text_color)
                .child(detail)
        });
        // A block, so that children stack as in a plain box.
        let text = div()
            .flex_1()
            .min_w_0()
            .child(self.text)
            .children(detail)
            .children(self.children);
        let mut banner = div()
            .w_full()
            .flex()
            .items_center()
            .gap(look.gap)
            .draw_surface(&look.surface);
        banner.style().refine(&self.style);
        banner.children(icon).child(text).children(self.action)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    // No glob: it would bring gpui's `test` in over the standard one.
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Context, IntoElement, ParentElement, Render, TestAppContext, Window, div,
    };

    use super::Banner;
    use crate::{Button, Style, set_style};

    struct Page(Rc<Cell<u32>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.0.clone();
            let open = Button::new("open")
                .label("Open file")
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1));
            let banner = Banner::new("It's read-only here.").detail("line 14");
            div().child(banner.action(open))
        }
    }

    #[gpui_kit::test]
    fn the_action_clicks(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let style = Style::plain(cx.theme());
            set_style(style, cx);
        });
        let clicks = Rc::<Cell<u32>>::default();
        let to = clicks.clone();
        let window = cx.add_window(move |_, _| Page(to));
        let clicked = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("open", cx);
        });
        clicked.expect("the window is open");
        cx.run_until_parked();
        assert_eq!(clicks.get(), 1);
    }
}
