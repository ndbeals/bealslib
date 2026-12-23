//! Popovers, selects, menus and right-click menus.

use beals_widgets::{
    Button, Entry, Kind, Menu, MenuEntry, MenuItem, Popover, Row, Select, Side, with_context_menu,
};
use gpui_kit::assets::IconName;
use gpui_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, TestSupportExt,
    Window, div, px,
};

use super::{Look, Paper, group, pcpanel, row, set, state, tavo};

pub fn section(paper: Paper, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let popover = |id: &'static str, label: &'static str| {
        Popover::new(id)
            .trigger(Button::new(format!("{id} button")).label(label))
            .content(|_, _| div().w(px(200.)).p(px(12.)).child("Any content"))
    };
    let area = div()
        .id("area")
        .test_support()
        .p(px(16.))
        .border_1()
        .border_color(paper.line)
        .child("Right-click here");

    group("Popovers, selects and menus")
        .child(
            row(paper, "popover")
                .child(popover("popover", "Below"))
                .child(popover("above", "Above").side(Side::Above).at_end()),
        )
        .child(kinds(paper, window, cx))
        .child(contents(paper, window, cx))
        .child(menus(paper))
        .child(row(paper, "right-click menu").child(with_context_menu(area, |_| entries())))
}

/// Every kind of select, the same list in each.
fn kinds(paper: Paper, window: &mut Window, cx: &mut App) -> Div {
    let kinds: &[Kind] = match paper.look {
        Look::Tavo => &[Kind::DEFAULT, tavo::SUNKEN, tavo::FLAT, tavo::MINI],
        Look::PcPanel | Look::Plain => &[Kind::DEFAULT],
    };
    let mut selects = row(paper, "selects");
    for &kind in kinds {
        let picked = state(format!("{} picked", kind.0), None, window, cx);
        let change = set(&picked);
        let options = ["One", "Two", "Three"].map(|name| Entry::new(name, name));
        let select = Select::new(format!("{} select", kind.0), options, *picked.read(cx))
            .kind(kind)
            .placeholder(kind.0)
            .on_change(move |name, window, cx| change(Some(name), window, cx));
        selects = selects.child(select);
    }
    let options = [Entry::new(1, "One")];
    selects.child(Select::new("dead select", options, Some(1)).disabled(true))
}

/// What a list can hold.
fn contents(paper: Paper, window: &mut Window, cx: &mut App) -> Div {
    let rich = state("rich picked", "speakers", window, cx);
    let mut speakers = Row::new("speakers", "Speakers");
    speakers.icon = Some(IconName::Volume2.into());
    speakers.badge = Some("DEFAULT".into());
    let mut headset = Row::new("headset", "Headset");
    headset.dot = Some(paper.text);
    headset.detail = Some("48 kHz".into());
    headset.doc = Some("A line about it".into());
    let mut line_in = Row::new("line", "Line in");
    line_in.off = true;
    let rows = [
        Entry::Heading("Outputs".into()),
        speakers.into(),
        headset.into(),
        Entry::Line,
        line_in.into(),
    ];
    let rich = Select::new("rich select", rows, Some(*rich.read(cx)))
        .prefix("DEVICE")
        .on_change(set(&rich));

    let typed = state("typed picked", SharedString::from("Item 3"), window, cx);
    let items = (1..=30).map(|n| SharedString::from(format!("Item {n}")));
    let items = items.map(|name| Entry::new(name.clone(), name));
    let long = Select::new("long select", items, Some(typed.read(cx).clone()))
        .searchable(true)
        .custom(std::convert::identity)
        .footer("Add one", Some(IconName::Plus.into()), |_, _| {})
        .on_change(set(&typed));
    row(paper, "lists").child(rich).child(long)
}

fn menus(paper: Paper) -> Div {
    let button = |id: &'static str| Button::new(id).end_icon(IconName::ChevronDown);
    let mut menus = row(paper, "menus").child(Menu::new(
        "menu",
        button("menu button").label("Menu"),
        |_| entries(),
    ));
    // As the app has them.
    let own = match paper.look {
        Look::Tavo => Some(Button::new("own button").label("Chip").kind(tavo::CHIP)),
        Look::PcPanel => Some(
            Button::icon_only("own button", IconName::EllipsisVertical)
                .name("More")
                .kind(pcpanel::MORE),
        ),
        Look::Plain => None,
    };
    if let Some(own) = own {
        menus = menus.child(Menu::new("own menu", own, |_| entries()));
    }
    menus
}

fn entries() -> Vec<MenuEntry> {
    let item = |label| MenuItem::new(label, |_, _| {});
    vec![
        item("Copy").icon(IconName::Copy).into(),
        item("Paste").off(true).into(),
        MenuEntry::sub("More", vec![item("Rename").into(), item("Move").into()]),
        MenuEntry::Line,
        item("Delete")
            .icon(IconName::Trash)
            .kind(Kind::DANGER)
            .into(),
    ]
}
