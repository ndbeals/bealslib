//! Switches, segmented controls and tooltips.

use beals_widgets::{Kind, Segment, Segmented, Switch, tooltip};
use gpui_kit::assets::IconName;
use gpui_kit::{
    App, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px,
};

use super::{Look, Paper, group, pcpanel, row, set, state, tavo};

pub fn section(paper: Paper, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let (switches, segmented): (&[Kind], &[Kind]) = match paper.look {
        Look::Tavo => (
            &[Kind::DEFAULT],
            &[Kind::DEFAULT, tavo::VALUES, tavo::SMALL],
        ),
        Look::PcPanel => (
            &[Kind::DEFAULT, pcpanel::SMALL, pcpanel::LARGE],
            &[Kind::DEFAULT],
        ),
        Look::Plain => (&[Kind::DEFAULT], &[Kind::DEFAULT]),
    };
    let mut rows = group("Switches, segments and tooltips");
    for &kind in switches {
        rows = rows.child(switch(paper, kind, window, cx));
    }
    for &kind in segmented {
        rows = rows.child(segments(paper, kind, window, cx));
    }
    let hint = div()
        .id("hint")
        .p(px(8.))
        .border_1()
        .border_color(paper.line)
        .child("Point here")
        .tooltip(tooltip("A tooltip"));
    rows.child(row(paper, "tooltip").child(hint))
}

fn switch(paper: Paper, kind: Kind, window: &mut Window, cx: &mut App) -> Div {
    let name = kind.0;
    let on = state(format!("{name} switch"), true, window, cx);
    let switch = |id: &str, on| Switch::new(format!("{name} {id}"), on).kind(kind);
    let change = set(&on);
    row(paper, format!("switch, {name}"))
        .child(
            switch("switch", *on.read(cx))
                .label("Label")
                .on_change(move |on, window, cx| change(*on, window, cx)),
        )
        .child(switch("off", false).name("Off"))
        .child(
            switch("dead off", false)
                .name("Disabled, off")
                .disabled(true),
        )
        .child(switch("dead on", true).name("Disabled, on").disabled(true))
}

fn segments(paper: Paper, kind: Kind, window: &mut Window, cx: &mut App) -> Div {
    let name = kind.0;
    let picked = state(format!("{name} segment"), 1, window, cx);
    let mut parts =
        [(1, "One"), (2, "Two"), (3, "Refused")].map(|(n, label)| Segment::new(n, label));
    parts[1].icon = Some(IconName::Sun.into());
    parts[2].refused = Some("Why it can't be chosen".into());
    let control = |id: &str, picked| {
        Segmented::new(format!("{name} {id}"), parts.clone(), Some(picked)).kind(kind)
    };
    row(paper, format!("segments, {name}"))
        .child(control("segments", *picked.read(cx)).on_change(set(&picked)))
        .child(control("muted", 1).muted(true))
        .child(control("dead", 1).disabled(true))
}
