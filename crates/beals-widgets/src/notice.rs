//! Notices: the kit's notifications (stacking, the slide-in, gone after 5 s) with our content.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme, Icon, Theme, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, App, BoxShadow, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window, div, point, px, rems,
};

use crate::{Kind, Surface, TextLook, style};

type OnClick = Rc<dyn Fn(&mut Window, &mut App)>;

/// Of one kind: [`Kind::DEFAULT`] is for information, and [`Kind::SUCCESS`], [`Kind::WARNING`] and [`Kind::DANGER`].
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeLook {
    /// Not its shadow: the kit's animation sets its own on every frame.
    pub surface: Surface,
    pub mark: NoticeMark,
    /// Between the mark and the text.
    pub gap: Pixels,
    /// Whether the mark is at the middle of the text, or at its top.
    pub centered: bool,
    pub detail: TextLook,
    pub action: TextLook,
    /// Of an x that is always there. The kit's own shows only under the pointer.
    pub close: Option<Hsla>,
    pub place: Anchor,
    /// The kit has one width, its theme's: a notice sets it to this.
    pub width: Pixels,
}

/// What is before the text.
#[derive(Clone, Debug, PartialEq)]
pub enum NoticeMark {
    /// Its path where the notice brings none, and its colour. 16 large, 1 under the top.
    Icon(SharedString, Hsla),
    /// 8 large, with a glow.
    Dot(Hsla),
}

/// A link under the text. A click on it closes the notice too.
#[derive(Clone)]
pub struct NoticeAction {
    pub label: SharedString,
    pub on_click: OnClick,
}

/// What [`notice`] shows.
#[derive(Clone)]
pub struct Notice {
    pub kind: Kind,
    pub title: SharedString,
    pub detail: Option<SharedString>,
    /// Instead of the look's.
    pub icon: Option<Icon>,
    pub action: Option<NoticeAction>,
    /// Until it is closed.
    pub stays: bool,
}

impl Notice {
    #[must_use]
    pub fn new(kind: Kind, title: impl Into<SharedString>) -> Self {
        Notice {
            kind,
            title: title.into(),
            detail: None,
            icon: None,
            action: None,
            stays: false,
        }
    }
}

/// Shows a notice over the window, as [`Style::notice`](crate::Style::notice) says.
pub fn notice(notice: Notice, window: &mut Window, cx: &mut App) {
    let look = style(cx).notice.get(notice.kind).clone();
    if cx.theme().notification.width != look.width {
        Theme::update(cx, |theme| theme.notification.width = look.width);
    }
    let surface = look.surface.clone();
    let note = Notification::new()
        .p_0()
        .border(surface.border_width)
        .rounded(surface.radius)
        .placement(look.place)
        .autohide(!notice.stays)
        .when_some(surface.fill, Styled::bg)
        .when_some(surface.border, Styled::border_color);
    // It can still be pressed while it slides away.
    let acted = Rc::new(Cell::new(false));
    let note = note.content(move |_, _, cx| {
        let Notice {
            title,
            detail,
            icon,
            action,
            ..
        } = notice.clone();
        let mark = match &look.mark {
            NoticeMark::Icon(path, color) => {
                let icon = icon.unwrap_or_else(|| Icon::empty().path(path.clone()));
                let icon = icon.size(px(16.)).flex_none().text_color(*color);
                div().flex_none().pt(px(1.)).child(icon)
            }
            NoticeMark::Dot(color) => {
                let glow = BoxShadow {
                    color: *color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(6.),
                    spread_radius: px(0.),
                    inset: false,
                };
                let dot = div().flex_none().size(px(8.)).rounded_full();
                dot.bg(*color).shadow(vec![glow])
            }
        };
        let detail = detail.map(|detail| {
            let line = look.detail.around().id("notice-detail").test_support();
            line.aria_label(detail.clone()).child(detail)
        });
        let action = action.map(|NoticeAction { label, on_click }| {
            let link = look.action.around().id("notice-action").test_support();
            let acted = acted.clone();
            link.role(Role::Button)
                .aria_label(label.clone())
                .cursor_pointer()
                .hover(Styled::underline)
                .focusable()
                .tab_index(0)
                .focus_visible(Styled::underline)
                // A click leaves the focus where it is.
                .on_any_mouse_down(|_, window, _| window.prevent_default())
                .on_click(cx.listener(move |note, _, window, cx| {
                    if acted.replace(true) {
                        return;
                    }
                    on_click(window, cx);
                    note.dismiss(window, cx);
                }))
                .child(label)
        });
        // Under the kit's, which shows over it: it has that one's place and size.
        let close = look.close.map(|color| {
            div()
                .absolute()
                .top(rems(0.25))
                .right(rems(0.25))
                .size(rems(1.25))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::empty()
                        .path("icons/close.svg")
                        .size(px(14.))
                        .text_color(color),
                )
        });
        let title_look = TextLook {
            font: surface.font.clone(),
            ..TextLook::default()
        };
        let text = div()
            .flex_1()
            .min_w_0()
            // Clear of the x.
            .when(look.close.is_some(), |text| text.pr(px(16.)))
            .child(title_look.around().child(title.clone()))
            .children(detail)
            .children(action);
        div()
            .id("notice")
            .test_support()
            .role(Role::Status)
            .aria_label(title)
            .relative()
            .w_full()
            .flex()
            .map(|row| match look.centered {
                true => row.items_center(),
                false => row.items_start(),
            })
            .gap(look.gap)
            .pt(surface.padding.top)
            .pr(surface.padding.right)
            .pb(surface.padding.bottom)
            .pl(surface.padding.left)
            .when_some(surface.text, Styled::text_color)
            .child(mark)
            .child(text)
            .children(close)
            .into_any_element()
    });
    window.push_notification(note, cx);
}
