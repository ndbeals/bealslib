//! tavo's look, from the numbers in its widgets and its built-in dark theme.

use beals_widgets::{
    BannerLook, CardLook, CheckboxFace, CheckboxLook, ColourLook, Columns, DiagramLook,
    DialogFooter, DialogHeader, DialogLook, DotLook, Face, FocusRing, Font, Hsv, InputLook, Kind,
    LineLook, Look, Looks, MenuLook, NoticeLook, NoticeMark, PickerLook, PopoverLook, RecorderLook,
    RowLook, SearchLook, SegmentedLook, SelectLook, Shape, SliderLook, SpinnerDraw, SpinnerLook,
    Style, Surface, SwitchFace, SwitchLook, TagLook, TextLook,
};
use gpui_kit::component::Theme;
use gpui_kit::{
    Anchor, BoxShadow, CursorStyle, Edges, FontWeight, Hsla, Pixels, point, px, rgba, size,
    transparent_black,
};

pub const QUIET: Kind = Kind("quiet");
pub const ACCENT_GHOST: Kind = Kind("accent-ghost");
pub const CHIP: Kind = Kind("chip");
pub const PLAIN_CHIP: Kind = Kind("plain-chip");
/// An icon button that turns to the text's colour under the pointer: the gear.
pub const LIGHTS: Kind = Kind("lights");
/// An icon button in the title bar.
pub const COMPACT: Kind = Kind("compact");
/// The gear while the settings are open.
pub const MARKED: Kind = Kind("marked");

/// A size: an empty state's action, a dialog's confirm.
pub const WIDE: Kind = Kind("wide");
/// A size: "reset" on a settings row.
pub const MONO: Kind = Kind("mono");

const MONO_FONT: &str = "JetBrains Mono";

/// A segmented control for values: "1000 Hz".
pub const VALUES: Kind = Kind("values");
/// A segmented control with small labels.
pub const SMALL: Kind = Kind("small");

/// A select or a text field on a panel of the background's colour.
pub const SUNKEN: Kind = Kind("sunken");
/// A select in the title or status bar.
pub const FLAT: Kind = Kind("flat");
/// A select in a list row.
pub const MINI: Kind = Kind("mini");

pub const TAG_MONO: Kind = Kind("tag-mono");
pub const ACCENT: Kind = Kind("accent");
pub const WARNING_MONO: Kind = Kind("warning-mono");
pub const SET_HERE: Kind = Kind("set-here");
/// With a dot in the accent colour.
pub const SET_IN: Kind = Kind("set-in");
pub const INHERITED_FROM: Kind = Kind("inherited-from");
pub const ACTIVE_NOW: Kind = Kind("active-now");
pub const LIST_KIND: Kind = Kind("list-kind");
pub const LIST_KIND_SELECTED: Kind = Kind("list-kind-selected");
pub const ON_MOUSE: Kind = Kind("on-mouse");
pub const IN_SOFTWARE: Kind = Kind("in-software");
pub const USED_BY: Kind = Kind("used-by");

pub struct Palette {
    pub background: Hsla,
    pub frame: Hsla,
    pub border: Hsla,
    pub strong_border: Hsla,
    pub shadow: Hsla,
    pub panel: Hsla,
    pub panel_hover: Hsla,
    pub selected: Hsla,
    pub text: Hsla,
    pub muted_text: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_pressed: Hsla,
    pub red: Hsla,
    pub red_hover: Hsla,
    pub red_pressed: Hsla,
    pub green: Hsla,
    pub yellow: Hsla,
    pub list_text: Hsla,
    pub accent_tint: Hsla,
    pub success_tint: Hsla,
    pub warning_tint: Hsla,
    pub danger_tint: Hsla,
    pub banner_background: Hsla,
    pub banner_border: Hsla,
    pub overlay: Hsla,
}

impl Palette {
    pub fn dark() -> Palette {
        let color = |hex| rgba(hex).into();
        Palette {
            background: color(0x1a1b26ff),
            frame: color(0x161720ff),
            border: color(0x292e42ff),
            strong_border: color(0x3d4462ff),
            shadow: color(0x00000073),
            panel: color(0x292e42ff),
            panel_hover: color(0x2d3349ff),
            selected: color(0x2c3045ff),
            text: color(0xc0caf5ff),
            muted_text: color(0x565f89ff),
            accent: color(0x7aa2f7ff),
            on_accent: color(0x1a1b26ff),
            accent_hover: color(0x7aa2f7e6),
            accent_pressed: color(0x7aa2f7cc),
            red: color(0xf7768eff),
            red_hover: color(0xf7768ee6),
            red_pressed: color(0xf7768ecc),
            green: color(0x9ece6aff),
            yellow: color(0xe0af68ff),
            list_text: color(0xa9b1d6ff),
            accent_tint: color(0x7aa2f722),
            success_tint: color(0x9ece6a22),
            warning_tint: color(0xe0af6822),
            danger_tint: color(0xf7768e22),
            banner_background: color(0xf7768e14),
            banner_border: color(0xf7768e55),
            overlay: color(0x00000080),
        }
    }
}

pub fn style() -> Style {
    let p = &Palette::dark();
    let mut style = Style::plain(&Theme::default());
    style.button = buttons(p);
    style.sizes = Looks::new(no_change as fn(&mut Shape))
        .with(WIDE, |shape| {
            shape.padding.left = px(16.);
            shape.padding.right = px(16.);
        })
        .with(MONO, |shape| {
            shape.font = Font {
                weight: shape.font.weight,
                ..mono()
            };
        });
    style.spinner = spinner(Some(p.accent));
    style.switch = Looks::new(switch(p));
    style.segmented = segmented(p);
    style.tooltip = Surface {
        padding: Edges {
            top: px(6.),
            bottom: px(6.),
            ..across(10.)
        },
        font: mono(),
        ..surface(p)
    };
    style.popover = PopoverLook {
        surface: surface(p),
        gap: px(3.5),
        blocks: false,
    };
    style.select = selects(p);
    style.colour = colour(p);
    style.menu = menu(p, 13.);
    style.context_menu = menu(p, 12.25);
    style.slider = slider(p);
    style.checkbox = Looks::new(checkbox(p));
    style.tag = tags(p);
    style.row = row(p);
    style.input = inputs(p);
    // The app has none: as its text fields.
    style.recorder = Looks::new(recorder(p, style.input.get(Kind::DEFAULT)));
    style.card = Looks::new(card(p));
    style.banner = Looks::new(banner(p));
    style.notice = notices(p);
    style.dialog = dialog(p);
    style.picker = picker(p);
    style.diagram = diagram(p, style.diagram);
    style
}

/// Of tooltips, popovers and dialogs.
fn surface(p: &Palette) -> Surface {
    Surface {
        fill: Some(p.background.into()),
        text: Some(p.text),
        border: Some(p.strong_border),
        border_width: px(1.),
        radius: px(8.),
        shadow: vec![BoxShadow {
            color: p.shadow,
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
            inset: false,
        }],
        ..Surface::default()
    }
}

/// The kit's, with the app's colours.
fn kit_surface(p: &Palette) -> Surface {
    let shadow = |color, y, blur, spread| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    let black = gpui_kit::black().opacity(0.1);
    Surface {
        fill: Some(p.background.into()),
        text: Some(p.text),
        radius: px(6.),
        shadow: vec![
            shadow(p.text.opacity(0.1), 0., 0., 1.),
            shadow(black, 4., 3., -1.),
            shadow(black, 2., 2., -2.),
        ],
        ..Surface::default()
    }
}

fn menu(p: &Palette, text_size: f32) -> MenuLook {
    let row = Look {
        shape: Shape {
            height: Some(px(22.75)),
            padding: across(7.),
            radius: px(2.5),
            gap: px(3.5),
            font: Font {
                size: Some(px(text_size)),
                ..Font::default()
            },
            icon: px(10.5),
            ..Shape::default()
        },
        rest: text(p.text),
        hover: fill(p.selected),
        disabled: text(p.muted_text),
        ..Look::default()
    };
    let mut danger = row.clone();
    danger.rest = text(p.red);
    danger.hover = Face {
        text: Some(p.red),
        ..fill(p.red.opacity(0.12))
    };
    MenuLook {
        list: Surface {
            padding: Edges::all(px(3.5)),
            ..kit_surface(p)
        },
        gap: px(3.5),
        min_width: px(112.),
        max_width: Some(px(437.5)),
        row: Looks::new(row).with(Kind::DANGER, danger),
        row_gap: px(1.75),
        line: LineLook {
            color: p.border,
            margin: Edges {
                top: px(2.75),
                bottom: px(1.75),
                ..across(-3.5)
            },
        },
        max_height: None,
        long: Some((20, px(393.75))),
        scrollbar: true,
        icon_column: true,
        chevron: (
            "icons/chevron-right.svg".into(),
            px(10.5),
            Some(p.muted_text),
        ),
        chevron_gap: px(7.),
        sub_gap: px(3.5),
    }
}

fn colour(p: &Palette) -> ColourLook {
    let boxed = |height: Option<f32>, radius: f32, border: Hsla| Look {
        shape: Shape {
            height: height.map(px),
            border: Edges::all(px(1.)),
            radius: px(radius),
            ..Shape::default()
        },
        rest: Face {
            border: Some(border),
            ..Face::default()
        },
        ..Look::default()
    };
    let ring = |always: bool| FocusRing {
        color: p.accent.opacity(0.5),
        width: px(3.),
        always,
        edge: Some(p.accent),
        inside: false,
    };
    let small = |size: f32| Font {
        family: Some(MONO_FONT.into()),
        size: Some(px(size)),
        ..Font::default()
    };
    let swatch = |border| {
        let mut look = boxed(Some(20.), 4., border);
        look.shape.width = Some(px(20.));
        look.shape.focus = Some(ring(false));
        look.disabled.opacity = Some(0.5);
        look
    };
    let none = transparent_black();
    let mut hex = boxed(Some(28.), 6., p.border);
    hex.shape.padding = across(10.);
    hex.shape.font = small(12.);
    hex.shape.focus = Some(ring(true));
    hex.rest.fill = Some(p.background.into());
    let mut channel = Look {
        rest: fill(p.panel),
        ..Look::default()
    };
    channel.shape.padding = Edges {
        top: px(4.),
        bottom: px(4.),
        ..Edges::default()
    };
    channel.shape.radius = px(4.);
    channel.shape.font = small(11.);
    // The app has no picker with a label.
    let mut row = boxed(Some(28.), 6., p.border);
    row.shape.padding = across(8.);
    row.shape.font.size = Some(px(13.));
    row.shape.focus = Some(ring(false));
    row.hover = fill(p.panel);
    row.disabled.opacity = Some(0.5);
    ColourLook {
        swatch: swatch(p.border),
        row,
        row_swatch: swatch(p.border),
        panel: Surface {
            padding: Edges::all(px(14.)),
            ..surface(p)
        },
        gap: px(3.5),
        // 320 in the border.
        width: px(322.),
        fields_width: px(104.),
        column_gap: px(14.),
        parts_gap: px(10.),
        fields_gap: px(8.),
        square: boxed(Some(140.), 6., none),
        strip: boxed(Some(11.), 0., none),
        focus: p.accent,
        hues: (0..=6u8)
            .map(|ix| {
                let h = f32::from(ix) * 60.;
                Hsv { h, s: 1., v: 1. }.rgba(255).into()
            })
            .collect(),
        // The app has no opacity.
        checks: [p.border, p.muted_text],
        preview: boxed(None, 6., p.border),
        hex,
        hex_sign: None,
        short_hex: false,
        channel,
        channel_gap: px(4.),
        preset: swatch(p.strong_border),
        preset_columns: 4,
        preset_gap: px(8.),
    }
}

fn selects(p: &Palette) -> Looks<SelectLook> {
    let sized = |size: f32| Font {
        size: Some(px(size)),
        ..Font::default()
    };
    let small = |color| TextLook {
        font: sized(12.25),
        color: Some(color),
        ..TextLook::default()
    };
    let trigger = Look {
        shape: Shape {
            height: Some(px(28.)),
            padding: across(10.),
            border: Edges::all(px(1.)),
            radius: px(6.),
            gap: px(3.5),
            font: sized(13.),
            icon: px(14.),
            focus: Some(FocusRing {
                color: p.accent.opacity(0.5),
                width: px(3.),
                always: true,
                edge: Some(p.accent),
                inside: false,
            }),
            ..Shape::default()
        },
        rest: Face {
            text: Some(p.text),
            icon: Some(p.muted_text),
            border: Some(p.border),
            ..fill(p.background)
        },
        disabled: Face {
            opacity: Some(0.5),
            ..text(p.muted_text)
        },
        ..Look::default()
    };
    let row = Look {
        shape: Shape {
            padding: Edges {
                top: px(3.5),
                bottom: px(3.5),
                ..across(7.)
            },
            radius: px(2.),
            gap: px(3.5),
            font: sized(12.25),
            icon: px(14.),
            ..Shape::default()
        },
        rest: text(p.text),
        hover: fill(p.selected.opacity(0.7)),
        selected: fill(p.selected),
        disabled: Face {
            cursor: Some(CursorStyle::OperationNotAllowed),
            ..text(p.muted_text)
        },
        ..Look::default()
    };
    let field = Look {
        shape: Shape {
            padding: across(7.),
            border: Edges {
                bottom: px(1.),
                ..Edges::default()
            },
            gap: px(6.),
            font: sized(12.25),
            icon: px(12.25),
            ..Shape::default()
        },
        rest: Face {
            icon: Some(p.muted_text),
            border: Some(p.border),
            ..Face::default()
        },
        ..Look::default()
    };
    let normal = SelectLook {
        trigger,
        placeholder: Some(p.muted_text),
        prefix: small(p.muted_text),
        dot: DotLook {
            size: px(6.),
            gap: px(6.),
            left: Some(px(8.)),
            glow: px(0.),
        },
        chevron: Some("icons/chevron-down.svg".into()),
        list: Surface {
            padding: Edges::all(px(4.)),
            ..kit_surface(p)
        },
        gap: px(6.),
        grows: true,
        // 280 with the list's padding.
        max_height: px(272.),
        scrollbar: true,
        search: SearchLook {
            field,
            // Up to the list's edges.
            margin: Edges {
                top: px(-4.),
                right: px(-4.),
                bottom: px(4.),
                left: px(-4.),
            },
            icon: Some("icons/search.svg".into()),
            placeholder: Some(p.muted_text),
            hint: Some("Search...".into()),
            clears: true,
        },
        footer: row.clone(),
        row,
        // The kit has one lit row, which starts at the value.
        keys: fill(p.selected),
        lights_first: true,
        check: Some(("icons/check.svg".into(), px(10.5))),
        detail: small(p.muted_text),
        heading: TextLook {
            padding: across(7.),
            ..small(p.muted_text)
        },
        line: LineLook {
            color: p.border,
            margin: Edges {
                top: px(3.),
                bottom: px(3.),
                ..Edges::default()
            },
        },
        // The kit gives every part of a list a header as high as the line's.
        divided_top: px(7.),
        empty: TextLook {
            color: Some(p.muted_text.opacity(0.6)),
            padding: Edges {
                top: px(17.),
                bottom: px(17.),
                ..Edges::default()
            },
            ..TextLook::default()
        },
        empty_icon: Some(("icons/inbox.svg".into(), px(28.))),
        ..SelectLook::default()
    };
    let mut sunken = normal.clone();
    sunken.trigger.rest.fill = Some(p.frame.into());
    let mut flat = normal.clone();
    flat.trigger.shape.height = Some(px(24.));
    flat.trigger.shape.font = sized(12.);
    flat.trigger.rest.fill = Some(transparent_black().into());
    flat.trigger.rest.border = Some(transparent_black());
    let mut mini = normal.clone();
    mini.trigger.shape.height = Some(px(22.));
    mini.trigger.shape.padding = Edges {
        left: px(8.),
        right: px(6.),
        ..Edges::default()
    };
    mini.trigger.shape.font = Font {
        family: Some(MONO_FONT.into()),
        ..sized(12.)
    };
    Looks::new(normal)
        .with(SUNKEN, sunken)
        .with(FLAT, flat)
        .with(MINI, mini)
}

fn switch(p: &Palette) -> SwitchLook {
    let face = |track: Hsla, knob: Hsla| SwitchFace {
        track: track.into(),
        knob: knob.into(),
        shadow: Vec::new(),
    };
    SwitchLook {
        track: size(px(28.), px(16.)),
        knob: px(12.),
        inset: px(2.),
        radius: None,
        on: face(p.accent, p.background),
        off: face(p.border, p.text),
        // Only the track fades: it would show through the knob. A light knob at full strength would look as if it
        // worked.
        disabled_on: face(p.accent.opacity(0.5), p.background),
        disabled_off: face(p.border.opacity(0.5), p.text.opacity(0.5)),
        disabled_opacity: 1.,
        cursor: CursorStyle::Arrow,
        disabled_cursor: CursorStyle::Arrow,
        label: Font {
            size: Some(px(13.)),
            line: Some(px(18.)),
            ..Font::default()
        },
        label_disabled: None,
        label_disabled_opacity: 0.5,
        gap: px(10.),
        focus: Some(FocusRing {
            color: p.accent.opacity(0.5),
            width: px(3.),
            always: true,
            edge: Some(p.accent),
            inside: false,
        }),
        slides: true,
    }
}

fn segmented(p: &Palette) -> Looks<SegmentedLook> {
    let none = transparent_black();
    let track = |rest: Hsla, padding| Look {
        shape: Shape {
            height: Some(px(28.)),
            padding,
            border: Edges::all(px(1.)),
            radius: px(6.),
            ..Shape::default()
        },
        rest: Face {
            border: Some(p.panel),
            ..fill(rest)
        },
        disabled: Face {
            opacity: Some(0.5),
            ..Face::default()
        },
        ..Look::default()
    };
    let around = |side| Edges {
        top: px(1.),
        bottom: px(1.),
        ..across(side)
    };
    let segment = Look {
        shape: Shape {
            height: Some(px(24.)),
            padding: across(8.),
            radius: px(4.),
            gap: px(4.),
            font: Font {
                family: None,
                size: Some(px(13.)),
                line: Some(px(18.)),
                weight: Some(FontWeight::MEDIUM),
            },
            icon: px(15.),
            focus: Some(FocusRing {
                color: p.accent.opacity(0.5),
                width: px(3.),
                always: false,
                edge: None,
                inside: false,
            }),
            ..Shape::default()
        },
        rest: Face {
            text: Some(p.muted_text),
            ..fill(none)
        },
        hover: fill(p.panel_hover),
        pressed: fill(p.selected),
        selected: Face {
            text: Some(p.accent),
            ..fill(p.selected)
        },
        disabled: Face {
            opacity: Some(0.5),
            ..Face::default()
        },
        ..Look::default()
    };
    let normal = SegmentedLook {
        track: track(p.frame, around(1.)),
        segment,
        muted: text(p.text),
        gap: px(2.),
        filled: Some((around(2.), px(0.))),
    };
    let mut values = normal.clone();
    values.track = track(p.panel.opacity(0.6), around(2.));
    values.gap = px(0.);
    values.segment.shape.padding = across(12.);
    values.segment.shape.font = Font {
        line: Some(px(18.)),
        weight: None,
        ..mono()
    };
    let mut small = normal.clone();
    small.segment.shape.font.size = Some(px(11.));
    small.segment.shape.font.weight = Some(FontWeight::SEMIBOLD);
    Looks::new(normal).with(VALUES, values).with(SMALL, small)
}

fn no_change(_: &mut Shape) {}

/// The kit's.
fn spinner(color: Option<Hsla>) -> SpinnerLook {
    SpinnerLook {
        size: px(16.),
        draw: SpinnerDraw::Icon {
            path: "icons/loader.svg".into(),
            color,
        },
    }
}

fn mono() -> Font {
    Font {
        family: Some(MONO_FONT.into()),
        size: Some(px(12.)),
        line: Some(px(16.)),
        weight: Some(FontWeight::NORMAL),
    }
}

fn fill(fill: Hsla) -> Face {
    Face {
        fill: Some(fill.into()),
        ..Face::default()
    }
}

fn text(text: Hsla) -> Face {
    Face {
        text: Some(text),
        ..Face::default()
    }
}

fn across(side: f32) -> Edges<Pixels> {
    Edges {
        left: px(side),
        right: px(side),
        ..Edges::default()
    }
}

fn buttons(p: &Palette) -> Looks<Look> {
    let none = transparent_black();
    // At rest, its text, under the pointer, pressed.
    let button = |[rest, ink, hover, pressed]: [Hsla; 4]| Look {
        shape: Shape {
            height: Some(px(28.)),
            padding: across(8.),
            radius: px(6.),
            gap: px(4.),
            font: Font {
                family: None,
                size: Some(px(13.)),
                line: Some(px(18.)),
                weight: Some(FontWeight::MEDIUM),
            },
            icon: px(15.),
            focus: Some(FocusRing {
                color: p.accent.opacity(0.5),
                width: px(3.),
                always: false,
                edge: None,
                inside: false,
            }),
            ..Shape::default()
        },
        rest: Face {
            text: Some(ink),
            ..fill(rest)
        },
        hover: fill(hover),
        pressed: fill(pressed),
        selected: Face {
            text: Some(p.accent),
            ..fill(p.selected)
        },
        disabled: Face {
            opacity: Some(0.5),
            ..Face::default()
        },
        loading: Face {
            opacity: Some(0.8),
            ..Face::default()
        },
        // A pinned pin still gets the ghost's fill.
        selected_hovers: true,
        open_hovers: false,
        open_selects: false,
        loading_blocks: true,
        // The kit's own, in parts of the font size. The app's spinner is another.
        spinner: Some(SpinnerLook {
            size: px(14.),
            ..spinner(None)
        }),
        loading_gap: Some(px(7.)),
    };

    let mut ghost = button([none, p.text, p.panel, p.panel_hover]);
    // It has no fill to show by that it is off.
    ghost.disabled.text = Some(p.muted_text);

    let mut link = button([none, p.accent, none, none]);
    link.shape.padding = Edges::default();
    link.rest.underline = Some(true);

    let mut quiet = button([none, p.muted_text, none, none]);
    quiet.shape.height = Some(px(18.));
    quiet.shape.padding = Edges::default();
    quiet.shape.font.weight = Some(FontWeight::NORMAL);
    quiet.shape.shrinks = true;
    quiet.hover.text = Some(p.accent);
    quiet.open_hovers = true;

    let mut chip = button([p.panel, p.text, p.panel_hover, p.selected]);
    chip.shape.height = Some(px(20.));
    chip.shape.padding = across(6.);
    chip.shape.radius = px(2.);
    chip.shape.font = mono();
    let mut plain_chip = chip.clone();
    plain_chip.shape.padding = Edges::default();
    plain_chip.rest = Face {
        text: Some(p.text),
        ..fill(none)
    };
    plain_chip.hover = fill(p.panel);

    let mut icon = button([none, p.muted_text, p.panel, p.panel_hover]);
    icon.shape.width = Some(px(28.));
    icon.shape.padding = Edges::default();
    icon.shape.icon = px(16.);

    let mut lights = icon.clone();
    lights.hover.text = Some(p.text);

    let mut compact = icon.clone();
    compact.shape.width = Some(px(26.));
    compact.shape.height = Some(px(24.));
    compact.shape.radius = px(4.);
    compact.hover = fill(p.selected);
    compact.pressed = fill(p.selected);

    let mut marked = icon.clone();
    marked.shape.radius = px(4.);
    marked.shape.border.left = px(2.);
    marked.rest = Face {
        border: Some(p.accent),
        ..text(p.text).over(&fill(p.selected))
    };
    marked.hover = Face::default();
    marked.pressed = Face::default();

    Looks::new(button([p.panel, p.text, p.panel_hover, p.panel_hover]))
        .with(
            Kind::PRIMARY,
            button([p.accent, p.on_accent, p.accent_hover, p.accent_pressed]),
        )
        .with(Kind::GHOST, ghost)
        .with(
            Kind::DANGER_GHOST,
            button([none, p.red, p.panel, p.panel_hover]),
        )
        .with(
            Kind::DANGER,
            button([p.red, p.on_accent, p.red_hover, p.red_pressed]),
        )
        .with(Kind::LINK, link)
        .with(QUIET, quiet)
        .with(
            ACCENT_GHOST,
            button([none, p.accent, p.selected, p.selected]),
        )
        .with(CHIP, chip)
        .with(PLAIN_CHIP, plain_chip)
        .with(Kind::ICON, icon)
        .with(LIGHTS, lights)
        .with(COMPACT, compact)
        .with(MARKED, marked)
}

/// The kit's ring.
fn focus(p: &Palette, always: bool) -> Option<FocusRing> {
    Some(FocusRing {
        color: p.accent.opacity(0.5),
        width: px(3.),
        always,
        edge: None,
        inside: false,
    })
}

/// The kit's, whose sizes are in parts of the app's font size, 14.
fn slider(p: &Palette) -> SliderLook {
    SliderLook {
        track: p.accent.opacity(0.2),
        track_pressed: Some(p.accent.opacity(0.4)),
        fill: p.accent.into(),
        glow: Vec::new(),
        height: px(5.25),
        hit: px(21.),
        radius: px(9999.),
        thumb: p.accent,
        thumb_size: px(14.),
        thumb_border: Some((px(1.), p.accent.opacity(0.5))),
        thumb_shadow: Vec::new(),
        cursor: None,
        focus: focus(p, true),
        ring_on_hover: true,
        value: TextLook {
            font: Font {
                family: Some(MONO_FONT.into()),
                size: Some(px(12.)),
                ..Font::default()
            },
            color: Some(p.text),
            ..TextLook::default()
        },
        value_gap: px(12.),
        value_width: px(40.),
    }
}

/// The kit's, too.
fn checkbox(p: &Palette) -> CheckboxLook {
    let face = |fill: Hsla, border, mark| CheckboxFace {
        fill: fill.into(),
        border,
        mark,
    };
    let (half, field) = (p.accent.opacity(0.5), p.border.opacity(0.3));
    CheckboxLook {
        size: px(14.),
        radius: px(4.),
        mark: px(10.5),
        on: face(p.accent, p.accent, p.on_accent),
        off: face(field, p.muted_text, p.on_accent),
        disabled_on: face(half, half, p.on_accent.opacity(0.5)),
        disabled_off: face(field, p.muted_text.opacity(0.5), p.on_accent.opacity(0.5)),
        cursor: None,
        label: TextLook {
            color: Some(p.text),
            ..line(13., 18.)
        },
        label_disabled: Some(p.muted_text),
        top: px(0.65625),
        gap: px(7.),
        focus: focus(p, false).map(|ring| FocusRing {
            edge: Some(p.accent),
            ..ring
        }),
        focus_radius: px(3.),
    }
}

fn line(size: f32, line: f32) -> TextLook {
    TextLook {
        font: Font {
            size: Some(px(size)),
            line: Some(px(line)),
            ..Font::default()
        },
        ..TextLook::default()
    }
}

fn row(p: &Palette) -> RowLook {
    let above = |top: f32| Edges {
        top: px(top),
        ..Edges::default()
    };
    RowLook {
        columns: Columns::Fixed(px(260.)),
        padding: Edges {
            top: px(4.),
            bottom: px(4.),
            ..Edges::default()
        },
        gap: px(16.),
        label: TextLook {
            padding: above(5.),
            ..line(13., 18.)
        },
        hint: TextLook {
            padding: above(1.),
            color: Some(p.muted_text),
            ..line(12., 16.)
        },
        controls_height: px(28.),
        controls_gap: px(8.),
    }
}

fn tags(p: &Palette) -> Looks<TagLook> {
    // Its height, the room at its sides, its corners, its fill and its text.
    let tag = |height: f32, side: f32, radius: f32, back: Hsla, ink: Hsla, font: Font| {
        let mut look = Look::default();
        look.shape.height = Some(px(height));
        look.shape.padding = across(side);
        look.shape.radius = px(radius);
        look.shape.font = font;
        look.rest.fill = Some(back.into());
        look.rest.text = Some(ink);
        TagLook {
            look,
            dot: px(6.),
            // The app has no tag that can be removed. A generated settings page has.
            remove: ("icons/close.svg".into(), px(12.), Some(p.muted_text)),
            ..TagLook::default()
        }
    };
    let bordered = |mut tag: TagLook, color| {
        tag.look.shape.border = Edges::all(px(1.));
        tag.look.rest.border = Some(color);
        tag
    };
    let font = |size: f32, height: f32, weight| Font {
        weight: Some(weight),
        ..line(size, height).font
    };
    // The kit's tag, which has a border that isn't seen.
    let pill = |height, side, back, ink, font| {
        let mut tag = tag(height, side, 9999., back, ink, font);
        tag.look.shape.gap = px(4.);
        tag.look.shape.icon = px(12.);
        bordered(tag, transparent_black())
    };
    let normal = |back, ink| pill(20., 8., back, ink, font(12., 15., FontWeight::MEDIUM));
    let small_mono = |back, ink| {
        let family = Some(MONO_FONT.into());
        let font = line(11., 13.75).font;
        pill(16., 4., back, ink, Font { family, ..font })
    };
    let strong = |height| font(11., height, FontWeight::SEMIBOLD);
    let boxed = |height, side, radius, back, ink| {
        let mut tag = tag(height, side, radius, back, ink, mono());
        tag.look.shape.gap = px(6.);
        tag
    };
    let from = |ink| bordered(boxed(22., 8., 4., p.frame, ink), p.panel);
    let in_list = |back, ink| tag(18., 6., 2., back, ink, strong(14.));
    let runs = |back, ink: Hsla| {
        let tag = tag(20., 8., 2., back, ink, strong(14.));
        bordered(tag, ink.opacity(0.3))
    };
    let used_by = bordered(boxed(22., 8., 2., p.frame, p.accent), p.panel);
    Looks::new(normal(p.panel, p.muted_text))
        .with(TAG_MONO, small_mono(p.panel, p.muted_text))
        .with(ACCENT, normal(p.accent_tint, p.accent))
        .with(Kind::SUCCESS, normal(p.success_tint, p.green))
        .with(Kind::WARNING, normal(p.warning_tint, p.yellow))
        .with(WARNING_MONO, small_mono(p.warning_tint, p.yellow))
        .with(Kind::DANGER, normal(p.danger_tint, p.red))
        .with(SET_HERE, pill(18., 8., p.selected, p.accent, strong(13.75)))
        .with(SET_IN, from(p.text))
        .with(INHERITED_FROM, from(p.muted_text))
        .with(ACTIVE_NOW, boxed(20., 6., 4., p.success_tint, p.green))
        .with(LIST_KIND, in_list(p.panel.opacity(0.6), p.muted_text))
        .with(
            LIST_KIND_SELECTED,
            in_list(p.accent.opacity(0.15), p.accent),
        )
        .with(ON_MOUSE, runs(p.success_tint, p.green))
        .with(IN_SOFTWARE, runs(p.panel, p.list_text))
        .with(USED_BY, used_by)
}

fn notices(p: &Palette) -> Looks<NoticeLook> {
    let look = |path: &'static str, color| NoticeLook {
        surface: Surface {
            shadow: Vec::new(),
            padding: Edges {
                top: px(10.),
                bottom: px(10.),
                ..across(12.)
            },
            font: line(13., 18.).font,
            ..surface(p)
        },
        mark: NoticeMark::Icon(path.into(), color),
        gap: px(8.),
        centered: false,
        detail: TextLook {
            color: Some(p.muted_text),
            ..line(12., 16.)
        },
        // The app has none.
        action: TextLook {
            color: Some(p.accent),
            ..line(12., 16.)
        },
        close: Some(p.muted_text),
        place: Anchor::BottomRight,
        width: px(380.),
    };
    let mut info = look("icons/info.svg", p.accent);
    // It names a program or a file.
    info.detail.font.family = Some(MONO_FONT.into());
    Looks::new(info)
        .with(Kind::WARNING, look("icons/triangle-alert.svg", p.yellow))
        .with(Kind::DANGER, look("icons/circle-alert.svg", p.red))
}

fn inputs(p: &Palette) -> Looks<InputLook> {
    let text = InputLook {
        field: Look {
            shape: Shape {
                height: Some(px(28.)),
                padding: Edges {
                    top: px(8.),
                    bottom: px(8.),
                    ..across(10.)
                },
                border: Edges::all(px(1.)),
                radius: px(6.),
                gap: px(6.),
                font: Font {
                    size: Some(px(13.)),
                    ..Font::default()
                },
                icon: px(14.),
                focus: Some(FocusRing {
                    color: p.accent.opacity(0.5),
                    width: px(3.),
                    always: true,
                    edge: None,
                    inside: false,
                }),
                ..Shape::default()
            },
            rest: Face {
                text: Some(p.text),
                icon: Some(p.muted_text),
                border: Some(p.border),
                ..fill(p.background)
            },
            ..Look::default()
        },
        focus: Face {
            border: Some(p.accent),
            ..Face::default()
        },
        ..InputLook::default()
    };
    let mut sunken = text.clone();
    sunken.field.rest.fill = Some(p.frame.into());
    let mut number = text.clone();
    number.field.shape.font = Font {
        family: Some(MONO_FONT.into()),
        size: Some(px(12.)),
        ..Font::default()
    };
    number.unit_gap = px(14.);
    Looks::new(text)
        .with(SUNKEN, sunken)
        .with(Kind::NUMBER, number)
}

fn recorder(p: &Palette, input: &InputLook) -> RecorderLook {
    let mut look = RecorderLook::of(input, p.muted_text, p.red);
    look.field.shape.padding = across(10.);
    look.key.shape.font.family = Some(MONO_FONT.into());
    look
}

fn card(p: &Palette) -> CardLook {
    CardLook {
        surface: Surface {
            border: Some(p.border),
            border_width: px(1.),
            radius: px(6.),
            padding: Edges::all(px(16.)),
            ..Surface::default()
        },
        gap: Some(px(16.)),
        title: Font {
            family: None,
            size: Some(px(15.)),
            line: Some(px(20.)),
            weight: Some(FontWeight::SEMIBOLD),
        },
        title_color: None,
        title_gap: px(8.),
    }
}

fn banner(p: &Palette) -> BannerLook {
    BannerLook {
        surface: Surface {
            fill: Some(p.banner_background.into()),
            border: Some(p.banner_border),
            border_width: px(1.),
            radius: px(6.),
            padding: Edges::all(px(8.)),
            font: Font {
                size: Some(px(13.)),
                line: Some(px(18.)),
                ..Font::default()
            },
            ..Surface::default()
        },
        gap: px(8.),
        icon_size: px(16.),
        icon_color: Some(p.red),
        detail: Font {
            weight: None,
            ..mono()
        },
        detail_color: Some(p.muted_text),
    }
}

fn dialog(p: &Palette) -> DialogLook {
    let room = |top: f32, bottom: f32| Edges {
        top: px(top),
        bottom: px(bottom),
        ..across(16.)
    };
    // The kit's own faint shadow shows under ours in the app.
    let faint = |y, blur, spread| BoxShadow {
        color: gpui_kit::black().opacity(0.1),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    let mut card = surface(p);
    card.shadow
        .splice(0..0, [faint(20., 25., -5.), faint(8., 10., -6.)]);
    card.font = Font {
        size: Some(px(13.)),
        line: Some(px(18.)),
        ..Font::default()
    };
    DialogLook {
        card,
        scrim: p.overlay,
        width: px(460.),
        title: Font {
            size: Some(px(15.)),
            line: Some(px(20.)),
            weight: Some(FontWeight::SEMIBOLD),
            ..Font::default()
        },
        header: DialogHeader {
            title: room(14., 0.),
            body: room(8., 16.),
        },
        footer: DialogFooter {
            padding: Edges {
                top: px(12.),
                bottom: px(12.),
                ..across(16.)
            },
            line: Some(p.border),
            gap: px(8.),
            confirm_size: WIDE,
        },
        cancel: Kind::DEFAULT,
        confirm: Kind::PRIMARY,
    }
}

/// The app has none: as its selects.
fn picker(p: &Palette) -> PickerLook {
    let (selects, inputs) = (selects(p), inputs(p));
    PickerLook {
        count: Surface {
            text: Some(p.muted_text),
            padding: across(6.),
            font: Font {
                size: Some(px(12.25)),
                ..Font::default()
            },
            ..Surface::default()
        },
        search_icon: Some("icons/search.svg".into()),
        search_margin: Edges {
            bottom: px(4.),
            ..Edges::default()
        },
        ..PickerLook::of(selects.get(Kind::DEFAULT), inputs.get(Kind::DEFAULT))
    }
}

/// The app has none: its panels, on the page.
fn diagram(p: &Palette, plain: DiagramLook) -> DiagramLook {
    DiagramLook {
        canvas: Surface {
            border: Some(p.border),
            border_width: px(1.),
            radius: px(8.),
            ..Surface::default()
        },
        radius: px(6.),
        mono: Some(MONO_FONT.into()),
        fill: p.frame.into(),
        text: p.text,
        muted: p.list_text,
        chosen: p.accent,
        ..plain
    }
}
