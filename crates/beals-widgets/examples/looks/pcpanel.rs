//! PCPanel-rs's look, which is the original Java app's, from the numbers in its widgets and its dark palette.

use beals_widgets::{
    BannerLook, CardLook, CheckboxFace, CheckboxLook, ColourLook, Columns, DiagramLook,
    DialogFooter, DialogHeader, DialogLook, DotLook, Face, FocusRing, Font, InputLook, Kind,
    LineLook, Look, Looks, MenuLook, NoticeLook, NoticeMark, PickerLook, PopoverLook, RecorderLook,
    RowLook, SearchLook, SegmentedLook, SelectLook, Shape, SliderLook, SpinnerDraw, SpinnerLook,
    Style, Surface, SwitchFace, SwitchLook, TagLook, TextLook,
};
use gpui_kit::component::Theme;
use gpui_kit::{
    Anchor, Background, BoxShadow, CursorStyle, Edges, FontWeight, Hsla, linear_color_stop,
    linear_gradient, point, px, rgb, size, transparent_black,
};

/// A size: an icon button of 30 instead of 34. Also the smallest switch.
pub const SMALL: Kind = Kind("small");
/// A size: any kind with only an icon, 34 square.
pub const SQUARE: Kind = Kind("square");

/// The button of a menu: three dots.
pub const MORE: Kind = Kind("more");

/// The largest switch.
pub const LARGE: Kind = Kind("large");

const UI_FONT: &str = "IBM Plex Sans";
const MONO_FONT: &str = "IBM Plex Mono";

const DISPLAY_FONT: &str = "Space Grotesk";

/// A chip or a text field for paths, ports and numbers.
pub const MONO: Kind = Kind("mono");
/// A text field with its label inside the box.
pub const FIELD: Kind = Kind("field");
/// A chip that is dragged, with a grip for its icon.
pub const DRAG: Kind = Kind("drag");
/// A chip that adds one.
pub const ADD: Kind = Kind("add");
/// A chip that is on or off.
pub const TOGGLE: Kind = Kind("toggle");

pub struct Palette {
    pub input: Hsla,
    pub inset: Hsla,
    pub accent_glow: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub line: Hsla,
    pub line_2: Hsla,
    pub text_1: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    pub text_soft: Hsla,
    pub popover: Hsla,
    pub raised_line: Hsla,
    pub accent: Hsla,
    /// For text. The light palette has another.
    pub accent_fg: Hsla,
    pub accent_deep: Hsla,
    pub accent_ink: Hsla,
    pub accent_text: Hsla,
    pub accent_tint: Hsla,
    pub err: Hsla,
    pub err_text: Hsla,
    pub danger_text: Hsla,
    pub danger_ink: Hsla,
    pub accent_press: Hsla,
    pub accent_border_2: Hsla,
    pub accent_tint_soft: Hsla,
    pub hint_text: Hsla,
    pub ok: Hsla,
    pub scrim: Hsla,
}

impl Palette {
    pub fn dark() -> Palette {
        let color = |hex| -> Hsla { rgb(hex).into() };
        let accent: Hsla = color(0xffb020);
        Palette {
            input: color(0x0e0f12),
            inset: color(0x121419),
            accent_glow: accent.opacity(0.35),
            panel: color(0x14161b),
            raised: color(0x1b1e24),
            line: color(0x23262e),
            line_2: color(0x3a3f4b),
            text_1: color(0xe9ebf0),
            text_2: color(0x9ca3af),
            text_3: color(0x5f6671),
            text_soft: color(0xc7ccd4),
            popover: color(0x16181d),
            raised_line: color(0x2a2e37),
            accent,
            accent_fg: accent,
            accent_deep: color(0xe8870e),
            accent_ink: color(0x1a1206),
            accent_text: color(0xffd089),
            accent_tint: accent.opacity(0.1),
            err: color(0xf25268),
            err_text: color(0xff8a9a),
            danger_text: color(0xff9aa8),
            danger_ink: color(0x1a0608),
            accent_press: color(0xc77e12),
            accent_border_2: accent.opacity(0.4),
            accent_tint_soft: accent.opacity(0.06),
            hint_text: color(0xc7a86b),
            ok: color(0x43c08a),
            scrim: gpui_kit::black().opacity(0.55),
        }
    }
}

pub fn style() -> Style {
    let p = &Palette::dark();
    let mut style = Style::plain(&Theme::default());
    style.button = buttons(p);
    style.sizes = Looks::new(no_change as fn(&mut Shape))
        .with(SMALL, |shape| {
            shape.width = Some(px(30.));
            shape.height = Some(px(30.));
        })
        .with(SQUARE, |shape| {
            shape.width = Some(px(34.));
            shape.height = Some(px(34.));
            shape.padding = Edges::default();
        });
    style.spinner = ring(p, 22., 2.5);
    style.switch = Looks::new(switch(p, 34., 19., 15.))
        .with(SMALL, switch(p, 30., 17., 13.))
        .with(LARGE, switch(p, 38., 22., 18.));
    style.segmented = Looks::new(segmented(p));
    style.tooltip = tooltip(p);
    style.popover = PopoverLook {
        surface: panel(p),
        gap: px(6.),
        blocks: true,
    };
    style.press_moves_focus = true;
    style.select = Looks::new(select(p));
    style.menu = menu(p);
    style.colour = colour(p);
    style.context_menu = menu(p);
    style.slider = slider(p);
    style.checkbox = Looks::new(checkbox(p));
    style.tag = tags(p);
    style.row = row(p);
    style.input = inputs(p);
    style.recorder = Looks::new(recorder(p));
    style.card = Looks::new(card(p));
    style.banner = Looks::new(hint(p));
    style.notice = toasts(p);
    style.dialog = dialog(p);
    style.picker = picker(p);
    style.diagram = diagram(p, style.diagram);
    style
}

fn colour(p: &Palette) -> ColourLook {
    let pad = |vertical: f32, side: f32| Edges {
        top: px(vertical),
        right: px(side),
        bottom: px(vertical),
        left: px(side),
    };
    let mono = |size: f32| Font {
        family: Some(MONO_FONT.into()),
        size: Some(px(size)),
        ..Font::default()
    };
    let boxed = |height: Option<f32>, radius: f32, border: Option<Hsla>| {
        let mut look = Look::default();
        look.shape.height = height.map(px);
        look.shape.radius = px(radius);
        if border.is_some() {
            look.shape.border = Edges::all(px(1.));
        }
        look.rest.border = border;
        look
    };
    let swatch = |side: f32, radius| {
        let mut look = boxed(Some(side), radius, Some(p.raised_line));
        look.shape.width = Some(px(side));
        look.shape.focus = focus(p);
        look.rest.cursor = Some(CursorStyle::PointingHand);
        look.rest.shadow = Some(vec![BoxShadow {
            inset: true,
            ..shadow(gpui_kit::black().opacity(0.2), 0., 0., 1.)
        }]);
        look.disabled.opacity = Some(0.5);
        look.disabled.cursor = Some(CursorStyle::Arrow);
        look
    };
    let mut row = boxed(None, 6., Some(p.line));
    row.shape.padding = pad(8., 11.);
    row.shape.focus = focus(p);
    row.shape.font = Font {
        family: Some(UI_FONT.into()),
        size: Some(px(11.5)),
        ..Font::default()
    };
    row.rest.fill = Some(p.inset.into());
    row.rest.text = Some(p.text_2);
    row.rest.cursor = Some(CursorStyle::PointingHand);
    row.hover.border = Some(p.line_2);
    row.disabled.opacity = Some(0.5);
    row.disabled.cursor = Some(CursorStyle::Arrow);
    let mut preview = boxed(Some(34.), 6., None);
    preview.rest.shadow = Some(vec![shadow(gpui_kit::black().opacity(0.4), 0., 14., 0.)]);
    let mut hex = boxed(None, 7., Some(p.raised_line));
    hex.shape.padding = pad(6., 9.);
    hex.shape.gap = px(6.);
    hex.shape.font = mono(12.);
    hex.rest.fill = Some(p.input.into());
    hex.rest.text = Some(p.text_1);
    let mut channel = boxed(None, 6., Some(p.raised_line));
    channel.shape.padding = pad(5., 0.);
    channel.shape.font = mono(11.);
    channel.rest.fill = Some(p.input.into());
    channel.rest.text = Some(p.text_1);
    let mut preset = boxed(Some(18.), 5., None);
    preset.rest.cursor = Some(CursorStyle::PointingHand);
    preset.shape.focus = focus(p);
    let hues = [
        0xff4d4d, 0xffb020, 0x3be06a, 0x28c8e8, 0x3b6bff, 0xa06bff, 0xff4d4d,
    ];
    ColourLook {
        swatch: swatch(30., 6.),
        row,
        row_swatch: swatch(22., 5.),
        panel: Surface {
            padding: Edges::all(px(14.)),
            ..panel(p)
        },
        gap: px(6.),
        width: px(280.),
        fields_width: px(96.),
        column_gap: px(16.),
        parts_gap: px(9.),
        fields_gap: px(8.),
        square: boxed(Some(108.), 9., Some(p.line)),
        strip: boxed(Some(11.), 6., None),
        // The app's can't be moved by keys.
        focus: p.accent,
        hues: hues.map(|hex| rgb(hex).into()).to_vec(),
        checks: [p.line, p.line_2],
        preview,
        hex,
        short_hex: true,
        hex_sign: Some(TextLook {
            font: mono(11.),
            color: Some(p.text_3),
            ..TextLook::default()
        }),
        channel,
        channel_gap: px(5.),
        preset,
        preset_columns: 3,
        preset_gap: px(5.),
    }
}

fn menu(p: &Palette) -> MenuLook {
    let mut row = Look::default();
    row.shape.padding = Edges {
        top: px(7.),
        right: px(10.),
        bottom: px(7.),
        left: px(10.),
    };
    row.shape.radius = px(6.);
    row.shape.gap = px(9.);
    row.shape.font.size = Some(px(12.5));
    row.shape.icon = px(14.);
    row.rest.text = Some(p.text_soft);
    row.rest.icon = Some(p.text_2);
    row.rest.cursor = Some(CursorStyle::PointingHand);
    row.hover.fill = Some(p.line.into());
    row.hover.text = Some(p.text_1);
    // The app has no menu with an item that is off: as in its selects.
    row.disabled.opacity = Some(0.4);
    row.disabled.cursor = Some(CursorStyle::OperationNotAllowed);
    let mut danger = row.clone();
    danger.rest.text = Some(p.err_text);
    danger.hover.text = None;
    MenuLook {
        list: Surface {
            radius: px(9.),
            shadow: vec![shadow(gpui_kit::black().opacity(0.6), 16., 40., 0.)],
            padding: Edges::all(px(5.)),
            font: Font {
                family: Some(UI_FONT.into()),
                ..Font::default()
            },
            ..panel(p)
        },
        gap: px(6.),
        min_width: px(188.),
        max_width: Some(px(188.)),
        row: Looks::new(row).with(Kind::DANGER, danger),
        row_gap: px(0.),
        line: LineLook {
            color: p.line,
            margin: Edges {
                top: px(4.),
                right: px(6.),
                bottom: px(4.),
                left: px(6.),
            },
        },
        max_height: None,
        long: None,
        scrollbar: false,
        icon_column: false,
        // The app has no menus in menus.
        chevron: ("icons/chevron-right.svg".into(), px(13.), Some(p.text_2)),
        chevron_gap: px(9.),
        sub_gap: px(6.),
    }
}

fn select(p: &Palette) -> SelectLook {
    let pad = |vertical: f32, side: f32| Edges {
        top: px(vertical),
        right: px(side),
        bottom: px(vertical),
        left: px(side),
    };
    let ui = |size: f32| Font {
        family: Some(UI_FONT.into()),
        size: Some(px(size)),
        ..Font::default()
    };
    let mono = |size: f32| Font {
        family: Some(MONO_FONT.into()),
        ..ui(size)
    };
    let dim = |font| TextLook {
        font,
        color: Some(p.text_3),
        ..TextLook::default()
    };
    let mut trigger = Look::default();
    trigger.shape.padding = pad(9., 13.);
    trigger.shape.border = Edges::all(px(1.));
    trigger.shape.radius = px(9.);
    trigger.shape.gap = px(9.);
    trigger.shape.font = ui(13.);
    trigger.shape.icon = px(13.);
    trigger.shape.focus = focus(p);
    trigger.rest = Face {
        fill: Some(p.panel.into()),
        text: Some(p.text_1),
        icon: Some(p.text_2),
        border: Some(p.raised_line),
        cursor: Some(CursorStyle::PointingHand),
        ..Face::default()
    };
    trigger.hover.border = Some(p.line_2);
    trigger.disabled.opacity = Some(0.5);
    trigger.disabled.cursor = Some(CursorStyle::OperationNotAllowed);

    let mut row = Look::default();
    row.shape.padding = pad(9., 11.);
    row.shape.radius = px(7.);
    row.shape.gap = px(9.);
    row.shape.icon = px(13.);
    row.rest.text = Some(p.text_soft);
    row.rest.cursor = Some(CursorStyle::PointingHand);
    // The app's `panel` can't be told from the list. This is its menus'.
    row.hover.fill = Some(p.line.into());
    row.selected.fill = Some(p.accent_tint.into());
    row.selected.text = Some(p.accent_text);
    row.disabled.opacity = Some(0.4);
    row.disabled.cursor = Some(CursorStyle::OperationNotAllowed);
    let mut footer = row.clone();
    footer.rest.text = Some(p.accent_fg);
    footer.rest.icon = Some(p.accent_fg);

    let mut field = Look::default();
    field.shape.padding = pad(8., 10.);
    field.shape.border = Edges::all(px(1.));
    field.shape.radius = px(7.);
    field.shape.font = ui(13.);
    field.rest = Face {
        fill: Some(p.panel.into()),
        text: Some(p.text_1),
        border: Some(p.raised_line),
        ..Face::default()
    };
    field.selected.border = Some(p.accent);
    SelectLook {
        trigger,
        prefix: dim(mono(10.)),
        dot: DotLook {
            size: px(7.),
            gap: px(9.),
            left: None,
            glow: px(6.),
        },
        chevron: Some("icons/chevron-down.svg".into()),
        list: panel(p),
        gap: px(6.),
        min_width: px(160.),
        grows: true,
        max_height: px(280.),
        search: SearchLook {
            field,
            margin: Edges {
                bottom: px(6.),
                ..Edges::all(px(2.))
            },
            placeholder: Some(p.text_3),
            ..SearchLook::default()
        },
        search_over: Some(10),
        row,
        // The app has no keys in its lists.
        keys: Face {
            fill: Some(p.line.into()),
            ..Face::default()
        },
        detail: dim(mono(9.5)),
        badge: Surface {
            fill: Some(p.accent.into()),
            text: Some(p.accent_ink),
            radius: px(999.),
            padding: pad(2., 6.),
            font: Font {
                weight: Some(FontWeight::SEMIBOLD),
                ..mono(9.5)
            },
            ..Surface::default()
        },
        heading: TextLook {
            padding: Edges {
                top: px(8.),
                bottom: px(4.),
                ..pad(0., 11.)
            },
            ..dim(mono(10.))
        },
        heading_capitals: true,
        line: LineLook {
            color: p.line,
            margin: pad(4., 8.),
        },
        empty: TextLook {
            padding: pad(10., 11.),
            ..dim(ui(12.5))
        },
        footer,
        ..SelectLook::default()
    }
}

/// Of a select's list. The app's other popovers differ only in their padding.
fn panel(p: &Palette) -> Surface {
    Surface {
        fill: Some(p.popover.into()),
        text: Some(p.text_soft),
        border: Some(p.raised_line),
        border_width: px(1.),
        radius: px(12.),
        shadow: vec![shadow(gpui_kit::black().opacity(0.6), 20., 50., 0.)],
        padding: Edges::all(px(6.)),
        font: Font {
            family: Some(UI_FONT.into()),
            size: Some(px(13.)),
            ..Font::default()
        },
    }
}

/// The keyboard's, which the app has no sign of.
fn focus(p: &Palette) -> Option<FocusRing> {
    Some(FocusRing {
        color: p.accent.opacity(0.6),
        width: px(2.),
        always: false,
        edge: None,
        inside: false,
    })
}

fn switch(p: &Palette, width: f32, height: f32, knob: f32) -> SwitchLook {
    let on = SwitchFace {
        track: p.accent.into(),
        knob: p.accent_ink.into(),
        shadow: vec![shadow(p.accent_glow, 0., 12., 0.)],
    };
    let off = SwitchFace {
        track: p.raised_line.into(),
        knob: p.text_3.into(),
        shadow: Vec::new(),
    };
    SwitchLook {
        track: size(px(width), px(height)),
        knob: px(knob),
        inset: px(2.),
        radius: None,
        disabled_on: on.clone(),
        disabled_off: off.clone(),
        on,
        off,
        disabled_opacity: 0.5,
        cursor: CursorStyle::PointingHand,
        disabled_cursor: CursorStyle::OperationNotAllowed,
        // The app has no switch with a label.
        label: Font {
            family: Some(UI_FONT.into()),
            size: Some(px(13.)),
            ..Font::default()
        },
        label_disabled: None,
        label_disabled_opacity: 0.5,
        gap: px(10.),
        focus: focus(p),
        slides: false,
    }
}

fn segmented(p: &Palette) -> SegmentedLook {
    let mut track = Look::default();
    track.shape.padding = Edges::all(px(3.));
    track.shape.border = Edges::all(px(1.));
    track.shape.radius = px(9.);
    track.rest.fill = Some(p.input.into());
    track.rest.border = Some(p.line);
    track.disabled.opacity = Some(0.5);
    let mut segment = Look {
        shape: Shape {
            padding: Edges {
                top: px(5.),
                right: px(11.),
                bottom: px(5.),
                left: px(11.),
            },
            radius: px(6.),
            gap: px(8.),
            font: Font {
                family: Some(UI_FONT.into()),
                size: Some(px(11.5)),
                ..Font::default()
            },
            icon: px(15.),
            focus: focus(p),
            ..Shape::default()
        },
        ..Look::default()
    };
    segment.rest.text = Some(p.text_2);
    segment.rest.cursor = Some(CursorStyle::PointingHand);
    segment.hover.text = Some(p.text_1);
    segment.selected.fill = Some(p.line.into());
    segment.selected.text = Some(p.text_1);
    segment.disabled.opacity = Some(0.5);
    segment.disabled.cursor = Some(CursorStyle::Arrow);
    SegmentedLook {
        track,
        segment,
        gap: px(2.),
        ..SegmentedLook::default()
    }
}

/// The kit's, with the app's colours.
fn tooltip(p: &Palette) -> Surface {
    let black = gpui_kit::black().opacity(0.1);
    Surface {
        fill: Some(p.popover.into()),
        text: Some(p.text_1),
        border: Some(p.line),
        border_width: px(1.),
        radius: px(9.),
        shadow: vec![shadow(black, 4., 6., -1.), shadow(black, 2., 4., -2.)],
        padding: Edges {
            top: px(2.),
            right: px(8.),
            bottom: px(2.),
            left: px(8.),
        },
        font: Font {
            family: Some(UI_FONT.into()),
            size: Some(px(14.)),
            ..Font::default()
        },
    }
}

fn shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

fn no_change(_: &mut Shape) {}

fn ring(p: &Palette, size: f32, width: f32) -> SpinnerLook {
    SpinnerLook {
        size: px(size),
        draw: SpinnerDraw::Ring {
            width: px(width),
            track: p.line,
            arc: p.accent,
        },
    }
}

/// CSS's `brightness(1.05)`, as the app comes near it.
fn brighten(color: Hsla) -> Hsla {
    Hsla {
        l: (color.l * 1.05).min(1.),
        ..color
    }
}

fn gradient(from: Hsla, to: Hsla) -> Background {
    linear_gradient(145., linear_color_stop(from, 0.), linear_color_stop(to, 1.))
}

fn buttons(p: &Palette) -> Looks<Look> {
    let base = Look {
        shape: Shape {
            padding: Edges {
                top: px(9.),
                right: px(15.),
                bottom: px(9.),
                left: px(15.),
            },
            radius: px(9.),
            gap: px(8.),
            font: Font {
                family: Some(UI_FONT.into()),
                size: Some(px(13.)),
                line: None,
                weight: Some(FontWeight::MEDIUM),
            },
            icon: px(15.),
            focus: focus(p),
            ..Shape::default()
        },
        rest: Face {
            cursor: Some(CursorStyle::PointingHand),
            ..Face::default()
        },
        disabled: Face {
            opacity: Some(0.5),
            cursor: Some(CursorStyle::OperationNotAllowed),
            ..Face::default()
        },
        open_hovers: true,
        spinner: Some(ring(p, 13., 2.)),
        ..Look::default()
    };
    let filled = |rest: Background, hover: Background, ink: Hsla| {
        let mut look = base.clone();
        look.rest.fill = Some(rest);
        look.rest.text = Some(ink);
        look.hover.fill = Some(hover);
        look
    };
    let lined = |fill: Hsla, text: Hsla, hover: Hsla| {
        let mut look = base.clone();
        look.shape.border = Edges::all(px(1.));
        look.rest.fill = Some(fill.into());
        look.rest.text = Some(text);
        look.rest.border = Some(p.raised_line);
        look.hover.text = Some(hover);
        look.hover.border = Some(p.line_2);
        // As the chosen row of its selects.
        look.selected.fill = Some(p.accent_tint.into());
        look.selected.text = Some(p.accent_text);
        look.selected.border = Some(p.accent_border_2);
        look
    };
    let none = transparent_black();

    let mut primary = filled(
        gradient(p.accent, p.accent_deep),
        gradient(brighten(p.accent), brighten(p.accent_deep)),
        p.accent_ink,
    );
    primary.shape.font.weight = Some(FontWeight::SEMIBOLD);
    primary.selected.fill = Some(p.accent_press.into());
    // The other buttons' amber ring can't be seen on amber.
    primary.spinner = Some(SpinnerLook {
        size: px(13.),
        draw: SpinnerDraw::Ring {
            width: px(2.),
            track: p.accent_ink.opacity(0.25),
            arc: p.accent_ink,
        },
    });

    let mut icon = lined(none, p.text_2, p.text_1);
    icon.shape.width = Some(px(34.));
    icon.shape.height = Some(px(34.));
    icon.shape.padding = Edges::default();
    icon.shape.icon = px(17.);
    icon.rest.border = Some(p.line);
    icon.hover.border = None;
    icon.hover.fill = Some(p.popover.into());
    icon.disabled.text = Some(p.text_3);
    icon.disabled.opacity = Some(0.35);

    let mut more = base.clone();
    more.shape.width = Some(px(26.));
    more.shape.height = Some(px(26.));
    more.shape.padding = Edges::default();
    more.shape.radius = px(6.);
    more.shape.icon = px(16.);
    more.rest.text = Some(p.text_3);
    more.hover.fill = Some(p.raised.into());
    more.hover.text = Some(p.text_1);
    more.selected.fill = Some(p.accent_tint.into());
    more.selected.text = Some(p.accent_text);

    Looks::new(lined(p.panel, p.text_soft, p.text_1))
        .with(Kind::PRIMARY, primary)
        .with(Kind::GHOST, lined(none, p.text_soft, p.text_1))
        .with(
            Kind::DANGER,
            filled(p.err.into(), brighten(p.err).into(), p.danger_ink),
        )
        .with(Kind::DANGER_GHOST, lined(none, p.err_text, p.err_text))
        .with(Kind::ICON, icon)
        .with(MORE, more)
}

fn slider(p: &Palette) -> SliderLook {
    SliderLook {
        // The app's is the canvas's colour, and can't be seen on it.
        track: p.raised_line,
        track_pressed: None,
        fill: linear_gradient(
            90.,
            linear_color_stop(p.accent_press, 0.),
            linear_color_stop(p.accent, 1.),
        ),
        glow: vec![shadow(p.accent_glow, 0., 10., 0.)],
        height: px(6.),
        hit: px(15.),
        radius: px(4.),
        thumb: gpui_kit::white(),
        thumb_size: px(15.),
        thumb_border: None,
        thumb_shadow: vec![shadow(gpui_kit::black().opacity(0.5), 2., 6., 0.)],
        cursor: Some(CursorStyle::PointingHand),
        focus: focus(p),
        ring_on_hover: false,
        // The app shows none.
        value: ui(12., p.text_2),
        value_gap: px(12.),
        value_width: px(40.),
    }
}

/// The app has none: its switch's colours.
fn checkbox(p: &Palette) -> CheckboxLook {
    let face = |fill: Hsla, mark| CheckboxFace {
        fill: fill.into(),
        border: fill,
        mark,
    };
    CheckboxLook {
        size: px(15.),
        radius: px(4.),
        mark: px(11.),
        on: face(p.accent, p.accent_ink),
        off: face(p.raised_line, p.text_3),
        disabled_on: face(p.accent.opacity(0.5), p.accent_ink.opacity(0.5)),
        disabled_off: face(p.raised_line.opacity(0.5), p.text_3.opacity(0.5)),
        cursor: Some(CursorStyle::PointingHand),
        label: ui(13., p.text_soft),
        label_disabled: Some(p.text_soft.opacity(0.5)),
        top: px(1.),
        gap: px(10.),
        focus: focus(p),
        focus_radius: px(4.),
    }
}

fn ui(size: f32, color: Hsla) -> TextLook {
    TextLook {
        font: Font {
            family: Some(UI_FONT.into()),
            size: Some(px(size)),
            ..Font::default()
        },
        color: Some(color),
        ..TextLook::default()
    }
}

fn row(p: &Palette) -> RowLook {
    // The app's rows are in its own font.
    let text = |size: f32, color| TextLook {
        font: Font {
            size: Some(px(size)),
            ..Font::default()
        },
        color: Some(color),
        ..TextLook::default()
    };
    let mut hint = text(11., p.text_3);
    hint.padding.top = px(2.);
    RowLook {
        columns: Columns::Ends,
        padding: Edges::default(),
        gap: px(16.),
        label: text(13.5, p.text_soft),
        hint,
        controls_height: px(0.),
        controls_gap: px(8.),
    }
}

fn tags(p: &Palette) -> Looks<TagLook> {
    let chip = |size, border, ink| TagLook {
        look: Look {
            shape: Shape {
                padding: Edges {
                    top: px(6.),
                    right: px(10.),
                    bottom: px(6.),
                    left: px(10.),
                },
                border: Edges::all(px(1.)),
                radius: px(8.),
                gap: px(7.),
                font: ui(size, ink).font,
                icon: px(12.),
                focus: focus(p),
                ..Shape::default()
            },
            rest: Face {
                fill: Some(p.input.into()),
                text: Some(ink),
                border: Some(border),
                ..Face::default()
            },
            disabled: Face {
                opacity: Some(0.5),
                cursor: Some(CursorStyle::OperationNotAllowed),
                ..Face::default()
            },
            ..Look::default()
        },
        suffix: Some(p.text_3),
        remove: ("icons/pc/x.svg".into(), px(11.), Some(p.text_3)),
        ..TagLook::default()
    };
    let plain = chip(12.5, p.raised_line, p.text_1);
    let mut mono = plain.clone();
    mono.look.shape.font.family = Some(MONO_FONT.into());
    let mut drag = plain.clone();
    drag.look.shape.gap = px(5.);
    drag.icon_margin = px(-1.);
    drag.look.rest.icon = Some(p.text_3);
    drag.look.rest.cursor = Some(CursorStyle::OpenHand);
    let mut add = chip(12.5, p.line_2, p.text_2);
    add.look.shape.dashed = true;
    add.look.rest.cursor = Some(CursorStyle::PointingHand);
    add.look.disabled.icon = Some(p.text_3);
    let mut toggle = chip(12., p.line, p.text_2);
    toggle.look.rest.cursor = Some(CursorStyle::PointingHand);
    toggle.look.selected = Face {
        fill: Some(p.accent_tint.into()),
        text: Some(p.accent_text),
        border: Some(p.accent_border_2),
        ..Face::default()
    };
    Looks::new(plain)
        .with(MONO, mono)
        .with(DRAG, drag)
        .with(ADD, add)
        .with(TOGGLE, toggle)
}

fn toasts(p: &Palette) -> Looks<NoticeLook> {
    let below = |top: f32, look: TextLook| TextLook {
        padding: Edges {
            top: px(top),
            ..Edges::default()
        },
        ..look
    };
    let toast = |dot, fill: Hsla, border| {
        let mut action = below(6., ui(12., p.accent_text));
        action.font.weight = Some(FontWeight::SEMIBOLD);
        NoticeLook {
            surface: Surface {
                fill: Some(fill.into()),
                text: Some(p.text_1),
                border: Some(border),
                border_width: px(1.),
                radius: px(12.),
                padding: Edges {
                    top: px(11.),
                    right: px(14.),
                    bottom: px(11.),
                    left: px(14.),
                },
                font: ui(13.5, p.text_1).font,
                ..Surface::default()
            },
            mark: NoticeMark::Dot(dot),
            gap: px(11.),
            centered: true,
            detail: below(2., ui(11.5, p.text_2)),
            action,
            close: None,
            place: Anchor::TopRight,
            width: px(380.),
        }
    };
    // The app's tints, but opaque: the kit stacks its notices.
    let tinted = |dot, tint: Hsla| {
        let fill = p.popover.blend(tint.opacity(0.08));
        toast(dot, fill, tint.opacity(0.3))
    };
    Looks::new(toast(p.text_3, p.popover, p.raised_line))
        .with(Kind::SUCCESS, tinted(p.ok, rgb(0x3be06a).into()))
        .with(Kind::DANGER, tinted(p.err, p.err))
}

fn inputs(p: &Palette) -> Looks<InputLook> {
    let font = |family: &'static str, size: f32| Font {
        family: Some(family.into()),
        size: Some(px(size)),
        ..Font::default()
    };
    let line = InputLook {
        field: Look {
            shape: Shape {
                // The kit's 2rem at a font of 16, and the border.
                height: Some(px(34.)),
                padding: Edges {
                    left: px(11.),
                    right: px(11.),
                    ..Edges::default()
                },
                border: Edges::all(px(1.)),
                radius: px(6.),
                font: font(UI_FONT, 13.),
                // The app's fields have none. A search in a generated settings page has.
                gap: px(7.),
                icon: px(14.),
                ..Shape::default()
            },
            rest: Face {
                fill: Some(p.input.into()),
                text: Some(p.text_1),
                border: Some(p.raised_line),
                ..Face::default()
            },
            disabled: Face {
                opacity: Some(0.5),
                ..Face::default()
            },
            ..Look::default()
        },
        focus: Face {
            border: Some(p.accent_border_2),
            ..Face::default()
        },
        ..InputLook::default()
    };
    let mut mono = line.clone();
    mono.field.shape.font = font(MONO_FONT, 13.);
    let mut field = line.clone();
    field.field.shape.padding = Edges {
        top: px(7.),
        bottom: px(7.),
        left: px(10.),
        right: px(10.),
    };
    field.field.shape.radius = px(7.);
    field.field.shape.font = font(MONO_FONT, 12.);
    field.focus = Face::default();
    field.label = font(UI_FONT, 9.);
    field.label_color = Some(p.text_3);
    field.label_gap = px(2.);
    Looks::new(line).with(MONO, mono).with(FIELD, field)
}

/// `pc-key-recorder`.
fn recorder(p: &Palette) -> RecorderLook {
    let font = |family: &'static str, size: f32| Font {
        family: Some(family.into()),
        size: Some(px(size)),
        ..Font::default()
    };
    let text = |family, size, color| TextLook {
        font: font(family, size),
        color: Some(color),
        ..TextLook::default()
    };
    let around = |vertical: f32, side: f32| Edges {
        top: px(vertical),
        right: px(side),
        bottom: px(vertical),
        left: px(side),
    };
    RecorderLook {
        field: Look {
            shape: Shape {
                padding: around(12., 14.),
                border: Edges::all(px(1.)),
                radius: px(9.),
                gap: px(9.),
                font: font(UI_FONT, 13.),
                // The app's has none, as it can't be reached by keyboard.
                focus: focus(p),
                ..Shape::default()
            },
            rest: Face {
                fill: Some(p.input.into()),
                text: Some(p.text_1),
                border: Some(p.raised_line),
                cursor: Some(CursorStyle::PointingHand),
                ..Face::default()
            },
            selected: Face {
                fill: Some(p.err.opacity(20. / 255.).into()),
                border: Some(p.err.opacity(0.4)),
                cursor: Some(CursorStyle::Arrow),
                ..Face::default()
            },
            disabled: Face {
                opacity: Some(0.5),
                cursor: Some(CursorStyle::Arrow),
                ..Face::default()
            },
            ..Look::default()
        },
        empty: text(UI_FONT, 13., p.text_3),
        prompt: text(UI_FONT, 13., p.danger_text),
        hint: text(MONO_FONT, 11., p.text_3),
        key: Look {
            shape: Shape {
                padding: around(4., 9.),
                border: Edges {
                    bottom: px(2.),
                    ..Edges::all(px(1.))
                },
                radius: px(6.),
                font: font(MONO_FONT, 13.),
                ..Shape::default()
            },
            rest: Face {
                fill: Some(p.raised.into()),
                text: Some(p.text_1),
                border: Some(p.line_2),
                ..Face::default()
            },
            ..Look::default()
        },
        key_gap: px(6.),
        dot: px(9.),
        dot_color: p.err,
    }
}

fn card(p: &Palette) -> CardLook {
    CardLook {
        surface: Surface {
            fill: Some(p.panel.into()),
            border: Some(p.line),
            border_width: px(1.),
            radius: px(14.),
            padding: Edges::all(px(18.)),
            ..Surface::default()
        },
        ..CardLook::default()
    }
}

/// `.pc-hint`.
fn hint(p: &Palette) -> BannerLook {
    BannerLook {
        surface: Surface {
            fill: Some(p.accent_tint_soft.into()),
            text: Some(p.hint_text),
            border: Some(p.accent.opacity(0.18)),
            border_width: px(1.),
            radius: px(9.),
            padding: Edges {
                top: px(12.),
                right: px(14.),
                bottom: px(12.),
                left: px(14.),
            },
            font: Font {
                size: Some(px(12.)),
                line: Some(px(18.)),
                ..Font::default()
            },
            ..Surface::default()
        },
        ..BannerLook::default()
    }
}

/// A [`Dialog::look`](beals_widgets::Dialog::look) for what the app's `confirm` and `prompt_text` open: their text
/// is 80 narrower than the dialog. In the app their buttons are too, and end 42 short of its edge.
pub fn narrow_dialog(look: &mut DialogLook) {
    look.header.body.right = px(60.);
}

/// The card's 18 of padding is shared out to the parts, so that the body's scroll box doesn't cut off focus rings
/// and glows.
fn dialog(p: &Palette) -> DialogLook {
    let room = |top: f32, bottom: f32| Edges {
        top: px(top),
        right: px(18.),
        bottom: px(bottom),
        left: px(18.),
    };
    DialogLook {
        card: Surface {
            fill: Some(p.popover.into()),
            text: Some(p.text_1),
            border: Some(p.raised_line),
            border_width: px(1.),
            radius: px(12.),
            shadow: vec![shadow(gpui_kit::black().opacity(0.7), 24., 60., 0.)],
            padding: Edges {
                bottom: px(14.),
                ..Edges::default()
            },
            font: Font {
                family: Some(UI_FONT.into()),
                ..Font::default()
            },
        },
        scrim: p.scrim,
        width: px(360.),
        title: Font {
            family: Some(DISPLAY_FONT.into()),
            size: Some(px(15.)),
            weight: Some(FontWeight::SEMIBOLD),
            ..Font::default()
        },
        header: DialogHeader {
            title: room(18., 2.),
            body: room(4., 4.),
        },
        footer: DialogFooter {
            padding: room(10., 4.),
            line: None,
            gap: px(8.),
            confirm_size: Kind::DEFAULT,
        },
        cancel: Kind::GHOST,
        confirm: Kind::PRIMARY,
    }
}

fn picker(p: &Palette) -> PickerLook {
    let pad = |vertical: f32, side: f32| Edges {
        top: px(vertical),
        right: px(side),
        bottom: px(vertical),
        left: px(side),
    };
    let font = |family: &'static str, size: f32| Font {
        family: Some(family.into()),
        size: Some(px(size)),
        ..Font::default()
    };
    // No box: the line under it is the picker's.
    let mut search = inputs(p).get(Kind::DEFAULT).clone();
    search.field.shape.height = Some(px(20.));
    search.field.shape.padding = Edges::default();
    search.field.shape.border = Edges::default();
    search.field.shape.focus = None;
    search.field.shape.gap = px(9.);
    search.field.shape.icon = px(15.);
    search.field.rest.fill = None;
    search.field.rest.icon = Some(p.text_3);
    let mut row = Look::default();
    row.shape.padding = pad(10., 13.);
    row.shape.gap = px(11.);
    row.shape.font = font(UI_FONT, 13.5);
    row.rest.text = Some(p.text_1);
    row.rest.cursor = Some(CursorStyle::PointingHand);
    row.hover.fill = Some(gpui_kit::white().opacity(0.02).into());
    row.selected.fill = Some(p.accent_tint_soft.into());
    PickerLook {
        surface: Surface {
            fill: Some(p.input.into()),
            text: Some(p.text_1),
            border: Some(p.line),
            border_width: px(1.),
            radius: px(12.),
            ..Surface::default()
        },
        search,
        search_icon: Some("icons/search.svg".into()),
        search_margin: pad(11., 13.),
        line: Some(rgb(0x1e2129).into()),
        count: Surface {
            fill: Some(p.accent_tint.into()),
            text: Some(p.accent_fg),
            radius: px(999.),
            padding: pad(3., 8.),
            font: font(MONO_FONT, 10.),
            ..Surface::default()
        },
        // The app has none: the menus' row under the pointer.
        keys: Face {
            fill: Some(p.line.into()),
            ..Face::default()
        },
        row,
        max_height: px(260.),
        tile: px(28.),
        tile_radius: px(7.),
        tile_font: Font {
            size: Some(px(12.)),
            ..Font::default()
        },
        detail: TextLook {
            font: font(MONO_FONT, 9.5),
            color: Some(p.text_3),
            ..TextLook::default()
        },
        check: Some(("icons/check.svg".into(), px(14.))),
        empty: TextLook {
            font: font(UI_FONT, 12.5),
            color: Some(p.text_3),
            padding: pad(18., 18.),
        },
    }
}

/// The app has no diagram: its cards, on the page.
fn diagram(p: &Palette, plain: DiagramLook) -> DiagramLook {
    DiagramLook {
        canvas: Surface {
            border: Some(p.line),
            border_width: px(1.),
            radius: px(12.),
            ..Surface::default()
        },
        radius: px(9.),
        font: Font {
            family: Some(UI_FONT.into()),
            size: Some(px(13.)),
            ..Font::default()
        },
        mono: Some(MONO_FONT.into()),
        fill: p.panel.into(),
        text: p.text_1,
        muted: p.text_2,
        chosen: p.accent,
        ..plain
    }
}
