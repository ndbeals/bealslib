//! Cards, banners, notices and dialogs.

use beals_widgets::{
    Banner, Button, Card, Confirm, Dialog, Kind, Notice, NoticeAction, notice, open_dialog,
};
use gpui_kit::{Div, IntoElement, ParentElement, Styled, div, px};

use super::{Look, Paper, group, judge, pcpanel, row};

pub fn section(paper: Paper) -> impl IntoElement {
    let card = Card::new().title("A card").child("What is in it");
    let banner = Banner::new("A banner")
        .detail("More about it")
        .action(Button::new("banner button").label("Do it"));
    group("Cards, banners, notices and dialogs")
        .child(
            row(paper, "card, banner")
                .child(wide(card))
                .child(wide(banner)),
        )
        .child(notices(paper))
        .child(
            row(paper, "dialogs")
                .child(dialog(paper, "dialog", "Save", None))
                .child(dialog(paper, "danger dialog", "Delete", Some(Kind::DANGER))),
        )
}

fn wide(element: impl IntoElement) -> Div {
    div().w(px(380.)).child(element)
}

fn notices(paper: Paper) -> Div {
    let kinds: &[Kind] = match paper.look {
        Look::Tavo => &[Kind::DEFAULT, Kind::WARNING, Kind::DANGER],
        Look::PcPanel => &[Kind::DEFAULT, Kind::SUCCESS, Kind::DANGER],
        Look::Plain => &[Kind::DEFAULT, Kind::SUCCESS, Kind::WARNING, Kind::DANGER],
    };
    let buttons = kinds.iter().map(|&kind| {
        Button::new(format!("{} notice", kind.0))
            .label(kind.0)
            .on_click(move |_, window, cx| {
                let mut what = Notice::new(kind, "A notice");
                what.detail = Some("More about it".into());
                what.action = Some(NoticeAction {
                    label: "Do it".into(),
                    on_click: std::rc::Rc::new(|_, _| {}),
                });
                notice(what, window, cx);
            })
    });
    let note = "their shadow is the kit's, not the app's stronger one";
    row(paper, "notices")
        .children(buttons)
        .children(judge(paper, note))
}

/// A button that opens one.
fn dialog(paper: Paper, id: &'static str, confirm: &'static str, kind: Option<Kind>) -> Button {
    Button::new(id)
        .label(confirm)
        .on_click(move |_, window, cx| {
            let mut dialog = Dialog::new(format!("{confirm} it?"), |_, _| {
                div().child("What happens then, in a line or two.")
            });
            let mut confirm = Confirm::new(confirm);
            confirm.kind = kind;
            dialog.confirm = Some(confirm);
            if paper.look == Look::PcPanel {
                dialog.look = Some(std::rc::Rc::new(pcpanel::narrow_dialog));
            }
            open_dialog(dialog, window, cx).detach();
        })
}
