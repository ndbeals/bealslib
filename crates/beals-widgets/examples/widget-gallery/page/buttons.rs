//! Buttons of every kind and size, the spinner, and what is dimmed as a whole.

use beals_widgets::{Button, Dimmed, Kind, Spinner};
use gpui_kit::assets::IconName;
use gpui_kit::{App, Div, IntoElement, ParentElement, Styled, Window, div};

use super::{Look, Paper, group, pcpanel, row, set, state, tavo};

pub fn section(paper: Paper, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let kinds: &[Kind] = match paper.look {
        Look::Tavo => &[
            Kind::DEFAULT,
            Kind::PRIMARY,
            Kind::GHOST,
            Kind::DANGER,
            Kind::DANGER_GHOST,
            Kind::LINK,
            tavo::QUIET,
            tavo::ACCENT_GHOST,
            tavo::CHIP,
            tavo::PLAIN_CHIP,
        ],
        Look::PcPanel => &[
            Kind::DEFAULT,
            Kind::PRIMARY,
            Kind::GHOST,
            Kind::DANGER,
            Kind::DANGER_GHOST,
        ],
        Look::Plain => &[
            Kind::DEFAULT,
            Kind::PRIMARY,
            Kind::GHOST,
            Kind::DANGER,
            Kind::DANGER_GHOST,
            Kind::LINK,
        ],
    };
    let icons: &[Kind] = match paper.look {
        Look::Tavo => &[Kind::ICON, tavo::LIGHTS, tavo::COMPACT, tavo::MARKED],
        Look::PcPanel => &[Kind::ICON, pcpanel::MORE],
        Look::Plain => &[Kind::ICON],
    };
    let mut buttons = group("Buttons");
    for &kind in kinds {
        buttons = buttons.child(states(paper, kind, false, window, cx));
    }
    for &kind in icons {
        buttons = buttons.child(states(paper, kind, true, window, cx));
    }

    let sizes = match paper.look {
        Look::Tavo => vec![
            Button::new("wide").label("Wide").size(tavo::WIDE),
            Button::new("mono").label("reset").size(tavo::MONO),
        ],
        Look::PcPanel => vec![
            Button::icon_only("small", IconName::Settings)
                .name("Small")
                .size(pcpanel::SMALL),
            Button::new("square")
                .icon(IconName::Settings)
                .name("Square")
                .size(pcpanel::SQUARE),
        ],
        Look::Plain => Vec::new(),
    };
    let more = row(paper, "sizes and more")
        .children(sizes)
        .child(
            Button::new("end")
                .label("End icon")
                .end_icon(IconName::ChevronDown),
        )
        .child(Button::new("dot").label("Dot").dot(paper.text))
        .child(Spinner::new("spinner"));

    let off = |id: &'static str| Button::new(id).label("Disabled").disabled(true);
    let dimmed = row(paper, "disabled, dimmed")
        .child(off("off"))
        .child(div().opacity(0.5).child(Dimmed::new(off("dimmed"))));
    buttons.child(more).child(dimmed)
}

/// A kind of button at rest, chosen (a click changes it), disabled and busy.
fn states(paper: Paper, kind: Kind, icon_only: bool, window: &mut Window, cx: &mut App) -> Div {
    let name = kind.0;
    let on = state(format!("{name} on"), true, window, cx);
    let button = |state: &str| {
        let id = format!("{name} {state}");
        if icon_only {
            Button::icon_only(id, IconName::Settings).tooltip(state.to_owned())
        } else {
            Button::new(id).label(state.to_owned())
        }
        .kind(kind)
    };
    let chosen = *on.read(cx);
    let change = set(&on);
    let row = row(paper, name)
        .child(button("Normal"))
        .child(
            button("Chosen")
                .toggled(chosen)
                .on_click(move |_, window, cx| change(!chosen, window, cx)),
        )
        .child(button("Disabled").disabled(true))
        .child(button("Busy").loading(true));
    if icon_only {
        return row;
    }
    row.child(button("Icon").icon(IconName::Plus))
        .child(button("Busy icon").icon(IconName::Plus).loading(true))
}
