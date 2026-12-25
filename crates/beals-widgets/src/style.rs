//! How widgets look: plain data that an app sets once.

use std::cell::RefCell;
use std::collections::HashSet;

use gpui_kit::ParentElement;
use gpui_kit::component::{ActiveTheme, Colorize, Theme, ThemeToken};
use gpui_kit::{
    App, Background, BorderStyle, BoxShadow, CursorStyle, Div, Edges, FocusHandle, FontWeight,
    Global, Hsla, Pixels, SharedString, Styled, UnderlineStyle, Window, div, point, px, size,
};

use crate::{
    BannerLook, CardLook, CheckboxFace, CheckboxLook, ColourLook, Columns, DiagramLook,
    DialogFooter, DialogHeader, DialogLook, DotLook, Hsv, InputLook, LineLook, MenuLook,
    NoticeLook, NoticeMark, PickerLook, PopoverLook, RecorderLook, RowLook, SearchLook,
    SegmentedLook, SelectLook, SliderLook, SpinnerDraw, SpinnerLook, SwitchFace, SwitchLook,
    TagLook,
};

/// The name of a look or of a size. Apps add their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind(pub &'static str);

impl Kind {
    pub const DEFAULT: Kind = Kind("default");
    pub const PRIMARY: Kind = Kind("primary");
    pub const GHOST: Kind = Kind("ghost");
    pub const DANGER: Kind = Kind("danger");
    pub const DANGER_GHOST: Kind = Kind("danger-ghost");
    pub const LINK: Kind = Kind("link");
    pub const SUCCESS: Kind = Kind("success");
    pub const WARNING: Kind = Kind("warning");
    pub const SECONDARY: Kind = Kind("secondary");
    pub const OUTLINE: Kind = Kind("outline");
    /// A size of a button, else a look of its own.
    pub const SMALL: Kind = Kind("small");
    /// A button with only an icon.
    pub const ICON: Kind = Kind("icon");
}

/// How one state looks. `None` keeps what is under it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub fill: Option<Background>,
    pub text: Option<Hsla>,
    /// Else the text's.
    pub icon: Option<Hsla>,
    pub border: Option<Hsla>,
    pub shadow: Option<Vec<BoxShadow>>,
    pub underline: Option<bool>,
    pub opacity: Option<f32>,
    pub cursor: Option<CursorStyle>,
}

impl Face {
    #[must_use]
    pub fn over(self, under: &Face) -> Face {
        Face {
            fill: self.fill.or(under.fill),
            text: self.text.or(under.text),
            icon: self.icon.or(under.icon),
            border: self.border.or(under.border),
            shadow: self.shadow.or_else(|| under.shadow.clone()),
            underline: self.underline.or(under.underline),
            opacity: self.opacity.or(under.opacity),
            cursor: self.cursor.or(under.cursor),
        }
    }
}

/// What is `None` is as it is around the widget.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Font {
    pub family: Option<SharedString>,
    pub size: Option<Pixels>,
    pub line: Option<Pixels>,
    pub weight: Option<FontWeight>,
}

/// The sizes of a widget, borders included.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub height: Option<Pixels>,
    pub width: Option<Pixels>,
    pub padding: Edges<Pixels>,
    pub border: Edges<Pixels>,
    pub radius: Pixels,
    /// Between the icon and the label.
    pub gap: Pixels,
    pub font: Font,
    /// The side of an icon.
    pub icon: Pixels,
    /// Shown while the keyboard has the focus on it.
    pub focus: Option<FocusRing>,
    /// The border.
    pub dashed: bool,
    /// Gets narrower than its label, which then ends in an ellipsis.
    pub shrinks: bool,
}

/// A line around the outside.
#[derive(Clone, Debug, PartialEq)]
pub struct FocusRing {
    pub color: Hsla,
    pub width: Pixels,
    /// Also after a click. Else a click doesn't take the focus.
    pub always: bool,
    /// Of a line inside the edge, besides the ring.
    pub edge: Option<Hsla>,
    /// The ring is along the edge too, not outside of it.
    pub inside: bool,
}

impl FocusRing {
    /// Gives a border the edge's colour while the ring shows. GPUI draws a border over what is in the box, so also over
    /// a line of ours.
    pub(crate) fn on_border(shape: &Shape, face: &mut Face) {
        let edge = shape.focus.as_ref().and_then(|ring| ring.edge);
        if edge.is_some() && shape.border.top > px(0.) {
            face.border = edge;
        }
    }

    pub(crate) fn shows(&self, focus: &FocusHandle, window: &Window) -> bool {
        focus.is_focused(window) && (self.always || window.last_input_was_keyboard())
    }
}

/// The box of what floats over a window: tooltips, popovers, dialogs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    pub fill: Option<Background>,
    pub text: Option<Hsla>,
    pub border: Option<Hsla>,
    pub border_width: Pixels,
    pub radius: Pixels,
    pub shadow: Vec<BoxShadow>,
    pub padding: Edges<Pixels>,
    pub font: Font,
}

/// A piece of text of its own look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLook {
    pub font: Font,
    pub color: Option<Hsla>,
    pub padding: Edges<Pixels>,
}

impl TextLook {
    /// What the text is in.
    pub(crate) fn around(&self) -> Div {
        let padding = &self.padding;
        let text = div()
            .flex_none()
            .pt(padding.top)
            .pr(padding.right)
            .pb(padding.bottom)
            .pl(padding.left)
            .draw_font(&self.font);
        match self.color {
            Some(color) => text.text_color(color),
            None => text,
        }
    }

    pub(crate) fn draw(&self, text: impl Into<SharedString>) -> Div {
        self.around().child(text.into())
    }
}

/// The states that a widget is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub hover: bool,
    pub pressed: bool,
    pub selected: bool,
    pub disabled: bool,
    pub loading: bool,
}

/// Everything about how a widget looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub shape: Shape,
    pub rest: Face,
    pub hover: Face,
    pub pressed: Face,
    pub selected: Face,
    pub disabled: Face,
    pub loading: Face,
    /// Whether a selected one has the hover and pressed faces too, over the selected one.
    pub selected_hovers: bool,
    /// The same for one whose popover or menu is open.
    pub open_hovers: bool,
    /// Whether one whose popover or menu is open has the selected face.
    pub open_selects: bool,
    /// Whether it can't be clicked while loading.
    pub loading_blocks: bool,
    /// Else [`Style::spinner`].
    pub spinner: Option<SpinnerLook>,
    /// After the spinner. Else it takes the icon's place, with [`Shape::gap`].
    pub loading_gap: Option<Pixels>,
}

impl Look {
    /// The faces of `state`, each over the one before: rest, disabled, selected, loading, hover, pressed. What can't
    /// be clicked has no hover. A disabled one doesn't look as if it were loading.
    #[must_use]
    pub fn face(&self, state: State) -> Face {
        let blocked = state.disabled || (state.loading && self.loading_blocks);
        let pointer = !blocked && (!state.selected || self.selected_hovers);
        let faces = [
            (state.disabled, &self.disabled),
            (state.selected, &self.selected),
            (state.loading && !state.disabled, &self.loading),
            (state.hover && pointer, &self.hover),
            (state.pressed && pointer, &self.pressed),
        ];
        let on = faces.into_iter().filter(|(on, _)| *on);
        on.fold(self.rest.clone(), |under, (_, face)| {
            face.clone().over(&under)
        })
    }
}

/// Looks by their kind.
#[derive(Clone, Debug)]
pub struct Looks<L> {
    default: L,
    named: Vec<(Kind, L)>,
}

impl<L> Looks<L> {
    /// `default` is that of [`Kind::DEFAULT`], and of a kind that isn't there.
    pub fn new(default: L) -> Self {
        Looks {
            default,
            named: Vec::new(),
        }
    }

    /// Adds a look, or replaces the one of that kind.
    #[must_use]
    pub fn with(mut self, kind: Kind, look: L) -> Self {
        match self.named.iter_mut().find(|(name, _)| *name == kind) {
            Some((_, old)) => *old = look,
            None if kind == Kind::DEFAULT => self.default = look,
            None => self.named.push((kind, look)),
        }
        self
    }

    /// The look of `kind`. If there is none, the default's, with a warning in the log.
    pub fn get(&self, kind: Kind) -> &L {
        if let Some((_, look)) = self.named.iter().find(|(name, _)| *name == kind) {
            return look;
        }
        if kind != Kind::DEFAULT {
            warn_once(kind.0, || {
                format!("the style has no kind `{}`: the default is drawn", kind.0)
            });
        }
        &self.default
    }
}

/// A mistake in the app's code that shows on every frame, logged the first time.
pub(crate) fn warn_once(about: &str, message: impl FnOnce() -> String) {
    thread_local! {
        static WARNED: RefCell<HashSet<String>> = RefCell::default();
    }
    if WARNED.with_borrow_mut(|warned| warned.insert(about.to_owned())) {
        tracing::warn!("{}", message());
    }
}

/// The look of every widget. Made from [`Style::plain`], by setting its fields.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Style {
    pub button: Looks<Look>,
    /// Changes to a button's shape that go with any kind: `Button::size`.
    pub sizes: Looks<fn(&mut Shape)>,
    pub spinner: SpinnerLook,
    pub switch: Looks<SwitchLook>,
    pub segmented: Looks<SegmentedLook>,
    pub tooltip: Surface,
    pub popover: PopoverLook,
    pub select: Looks<SelectLook>,
    pub menu: MenuLook,
    /// Of a right click.
    pub context_menu: MenuLook,
    pub slider: SliderLook,
    pub checkbox: Looks<CheckboxLook>,
    pub tag: Looks<TagLook>,
    pub row: RowLook,
    pub input: Looks<InputLook>,
    pub recorder: Looks<RecorderLook>,
    pub card: Looks<CardLook>,
    pub banner: Looks<BannerLook>,
    pub notice: Looks<NoticeLook>,
    pub dialog: DialogLook,
    pub colour: ColourLook,
    pub picker: PickerLook,
    pub diagram: DiagramLook,
    /// Whether a press on a button, a switch, a checkbox or a tag takes the focus from a text field, whose app may wait
    /// for that to save the text. Also on a disabled button: the text may be what enables it.
    pub press_moves_focus: bool,
}

impl Style {
    /// The kit's own look, from its theme.
    #[must_use]
    pub fn plain(theme: &Theme) -> Style {
        let r = rem(theme);
        Style {
            button: plain_buttons(theme),
            sizes: Looks::new(no_size as fn(&mut Shape)).with(Kind::SMALL, small_size),
            spinner: SpinnerLook {
                size: r(16.),
                draw: SpinnerDraw::Icon {
                    path: "icons/loader.svg".into(),
                    color: None,
                },
            },
            switch: Looks::new(plain_switch(theme)),
            segmented: Looks::new(plain_segmented(theme)),
            tooltip: Surface {
                padding: sides(r(2.), r(8.)),
                font: Font {
                    family: Some(theme.font_family.clone()),
                    size: Some(r(14.)),
                    ..Font::default()
                },
                ..plain_surface(theme)
            },
            popover: PopoverLook {
                surface: Surface {
                    padding: Edges::all(r(12.)),
                    ..plain_surface(theme)
                },
                gap: r(4.),
                blocks: false,
            },
            select: Looks::new(plain_select(theme)).with(Kind::SMALL, plain_small_select(theme)),
            menu: plain_menu(theme),
            context_menu: plain_menu(theme),
            slider: plain_slider(theme),
            checkbox: Looks::new(plain_checkbox(theme)),
            tag: plain_tags(theme),
            row: plain_row(theme),
            input: plain_inputs(theme),
            recorder: Looks::new(plain_recorder(theme)),
            card: Looks::new(plain_card(theme)),
            banner: plain_banners(theme),
            notice: plain_notices(theme),
            dialog: plain_dialog(theme),
            colour: plain_colour(theme),
            picker: PickerLook::of(&plain_select(theme), plain_inputs(theme).get(Kind::DEFAULT)),
            diagram: plain_diagram(theme),
            press_moves_focus: false,
        }
    }
}

/// A length as the kit has it, in parts of the theme's font size: `size` is for the usual 16.
fn rem(theme: &Theme) -> impl Fn(f32) -> Pixels + Copy + use<> {
    let one = theme.font_size / 16.;
    move |size| one * size
}

fn no_size(_: &mut Shape) {}

/// The kit's small one, from its medium one.
fn small_size(shape: &mut Shape) {
    shape.height = shape.height.map(|height| height * 0.75);
    shape.width = shape.width.map(|width| width * 0.75);
    shape.padding.left *= 0.8;
    shape.padding.right *= 0.8;
    shape.gap *= 0.5;
    shape.icon *= 0.875;
}

fn plain_buttons(theme: &Theme) -> Looks<Look> {
    let (c, t, r) = (&theme.colors, &theme.tokens, rem(theme));
    let look = |text: Hsla, [rest, hover, pressed]: [Background; 3]| Look {
        shape: Shape {
            height: Some(r(32.)),
            padding: sides(px(0.), r(10.)),
            radius: theme.radius,
            gap: r(8.),
            font: Font {
                size: Some(r(14.)),
                line: Some(r(17.5)),
                ..Font::default()
            },
            icon: r(16.),
            focus: plain_focus(theme, false),
            ..Shape::default()
        },
        rest: Face {
            cursor: Some(CursorStyle::Arrow),
            ..face(rest, text)
        },
        hover: fill_of(hover),
        pressed: fill_of(pressed),
        selected: fill_of(pressed),
        disabled: Face {
            text: Some(c.muted_foreground.opacity(0.5)),
            ..Face::default()
        },
        loading: Face {
            opacity: Some(0.8),
            ..Face::default()
        },
        open_selects: true,
        loading_blocks: true,
        ..Look::default()
    };
    let none = Background::from(theme.transparent);
    let bordered = |mut look: Look, disabled: Background| {
        look.shape.border = Edges::all(px(1.));
        look.shape.focus = plain_field_focus(theme, false);
        look.rest.border = Some(c.input);
        look.disabled.fill = Some(disabled);
        look.disabled.border = Some(c.input.opacity(0.5));
        look
    };
    let field = theme.input_background();
    let default = [t.button, t.button_hover, t.button_active].map(Background::from);
    let default = look(c.button_foreground, default);
    let default = bordered(default, field.opacity(0.5).into());
    let outline = [
        field,
        c.input.mix_oklab(theme.transparent, 0.5),
        c.input.mix_oklab(theme.transparent, 0.7),
    ];
    let outline = look(c.button_foreground, outline.map(Background::from));
    let outline = bordered(outline, field.opacity(0.5).into());
    let filled = |text, fills: [ThemeToken; 3], fades: f32| {
        let mut look = look(text, fills.map(Background::from));
        look.disabled.fill = Some(fills[0].background.opacity(fades));
        look
    };
    let primary = [
        t.button_primary,
        t.button_primary_hover,
        t.button_primary_active,
    ];
    let secondary = [
        t.button_secondary,
        t.button_secondary_hover,
        t.button_secondary_active,
    ];
    let danger = [
        t.button_danger,
        t.button_danger_hover,
        t.button_danger_active,
    ];

    let over = t.accent.background;
    let over = over.opacity(if theme.is_dark() { 0.5 } else { 1. });
    let mut ghost = look(
        c.secondary_foreground,
        [none, over, t.button_active.background],
    );
    ghost.hover.text = Some(c.accent_foreground);
    ghost.selected = fill_of(t.secondary_active);
    let mut icon = ghost.clone();
    icon.shape.width = Some(r(32.));
    icon.shape.padding = Edges::default();
    // The kit has none.
    let danger_ghost = [
        none,
        c.danger.opacity(0.1).into(),
        c.danger.opacity(0.2).into(),
    ];
    let danger_ghost = look(c.danger, danger_ghost);

    let mut link = look(c.link, [none; 3]);
    link.shape.height = None;
    link.shape.padding = Edges::default();
    link.rest.underline = Some(true);
    link.rest.cursor = Some(CursorStyle::PointingHand);
    link.hover.text = Some(c.link_hover);
    link.pressed.text = Some(c.link_active);
    link.selected.text = Some(c.link_active);
    link.selected.underline = Some(false);
    link.disabled.underline = Some(false);
    link.disabled.cursor = Some(CursorStyle::Arrow);
    link.loading.cursor = Some(CursorStyle::Arrow);

    Looks::new(default)
        .with(Kind::OUTLINE, outline)
        .with(
            Kind::PRIMARY,
            filled(c.button_primary_foreground, primary, 0.15),
        )
        .with(
            Kind::SECONDARY,
            filled(c.button_secondary_foreground, secondary, 1.5),
        )
        .with(
            Kind::DANGER,
            filled(c.button_danger_foreground, danger, 0.15),
        )
        .with(Kind::GHOST, ghost)
        .with(Kind::DANGER_GHOST, danger_ghost)
        .with(Kind::LINK, link)
        .with(Kind::ICON, icon)
}

fn plain_switch(theme: &Theme) -> SwitchLook {
    let (c, t, r) = (&theme.colors, &theme.tokens, rem(theme));
    let face = |track: Background| SwitchFace {
        track,
        knob: t.switch_thumb.background,
        shadow: Vec::new(),
    };
    let (on, off) = (t.primary.background, t.switch.background);
    SwitchLook {
        // Not in parts of the font size.
        track: size(px(36.), px(20.)),
        knob: px(16.),
        inset: px(2.),
        radius: (theme.radius < px(4.)).then_some(theme.radius),
        on: face(on),
        off: face(off),
        disabled_on: face(on.opacity(0.5)),
        disabled_off: face(off.opacity(0.5)),
        disabled_opacity: 1.,
        cursor: CursorStyle::Arrow,
        disabled_cursor: CursorStyle::OperationNotAllowed,
        label: Font {
            size: Some(r(14.)),
            line: Some(px(20.)),
            ..Font::default()
        },
        label_disabled: Some(c.muted_foreground),
        label_disabled_opacity: 1.,
        gap: r(8.),
        focus: plain_field_focus(theme, false),
        slides: true,
    }
}

fn plain_segmented(theme: &Theme) -> SegmentedLook {
    let (c, t, r) = (&theme.colors, &theme.tokens, rem(theme));
    let mut track = Look::default();
    track.shape.height = Some(r(32.));
    track.shape.padding = sides(px(0.), r(4.));
    track.shape.radius = theme.radius_lg;
    track.rest = fill_of(t.tab_bar_segmented);
    // The kit has no disabled bar, only disabled tabs.
    track.disabled.opacity = Some(0.5);
    let mut segment = Look {
        shape: Shape {
            height: Some(r(24.)),
            padding: sides(px(0.), r(12.)),
            radius: (theme.radius_lg - px(2.)).max(px(0.)),
            gap: r(4.),
            font: Font {
                size: Some(r(14.)),
                line: Some(r(17.5)),
                ..Font::default()
            },
            icon: r(16.),
            focus: Some(FocusRing {
                color: c.ring,
                width: px(2.),
                always: false,
                edge: None,
                inside: true,
            }),
            ..Shape::default()
        },
        ..Look::default()
    };
    segment.rest.text = Some(c.tab_foreground);
    segment.hover.text = Some(c.tab_active_foreground);
    segment.selected = face(t.background, c.tab_active_foreground);
    let ink = |blur, spread| BoxShadow {
        color: gpui_kit::black().opacity(0.1),
        offset: point(px(0.), px(1.)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    segment.selected.shadow = Some(vec![ink(1.5, 0.), ink(1., -1.)]);
    segment.disabled = face(t.tab_bar, c.muted_foreground);
    SegmentedLook {
        track,
        segment,
        gap: r(2.),
        ..SegmentedLook::default()
    }
}

fn plain_select(theme: &Theme) -> SelectLook {
    let (c, r) = (&theme.colors, rem(theme));
    let font = Font {
        size: Some(r(14.)),
        ..Font::default()
    };
    let mut trigger = Look::default();
    trigger.shape.height = Some(r(32.));
    trigger.shape.padding = sides(px(0.), px(10.));
    trigger.shape.border = Edges::all(px(1.));
    trigger.shape.radius = theme.radius;
    trigger.shape.gap = r(4.);
    trigger.shape.font = font.clone();
    trigger.shape.icon = r(16.);
    trigger.shape.focus = plain_field_focus(theme, true);
    trigger.rest = Face {
        border: Some(c.input),
        icon: Some(c.muted_foreground),
        ..face(theme.input_background(), c.foreground)
    };
    trigger.disabled = Face {
        opacity: Some(0.5),
        ..face(field_disabled(theme), c.muted_foreground)
    };
    let mut row = Look::default();
    row.shape.padding = sides(r(4.), px(7.));
    row.shape.radius = (theme.radius - px(4.)).max(px(0.));
    row.shape.gap = r(4.);
    row.shape.font = font.clone();
    row.shape.icon = r(16.);
    row.rest.text = Some(c.foreground);
    row.hover = face(c.accent.opacity(0.7), c.accent_foreground);
    row.selected = face(theme.tokens.accent, c.accent_foreground);
    row.disabled.text = Some(c.muted_foreground);
    row.disabled.cursor = Some(CursorStyle::OperationNotAllowed);
    let mut field = Look::default();
    field.shape.padding = sides(px(0.), r(8.));
    field.shape.border.bottom = px(1.);
    field.shape.gap = px(6.);
    field.shape.font = font.clone();
    field.shape.icon = r(14.);
    field.rest.border = Some(c.border);
    field.rest.icon = Some(c.muted_foreground);
    let small = |vertical| TextLook {
        font: Font {
            size: Some(r(12.)),
            ..Font::default()
        },
        color: Some(c.muted_foreground),
        padding: sides(vertical, px(0.)),
    };
    SelectLook {
        trigger,
        placeholder: Some(c.muted_foreground),
        prefix: TextLook {
            color: Some(c.muted_foreground),
            ..TextLook::default()
        },
        dot: DotLook {
            size: r(6.),
            gap: r(6.),
            ..DotLook::default()
        },
        chevron: Some("icons/chevron-down.svg".into()),
        list: Surface {
            padding: Edges::all(px(4.)),
            ..plain_surface(theme)
        },
        gap: px(6.),
        grows: true,
        // 20 parts of the font size with the padding.
        max_height: r(320.) - px(8.),
        scrollbar: true,
        search: SearchLook {
            field,
            icon: Some("icons/search.svg".into()),
            placeholder: Some(c.muted_foreground),
            hint: Some("Search...".into()),
            clears: true,
            // Up to the list's edges.
            margin: Edges {
                bottom: px(4.),
                ..Edges::all(px(-4.))
            },
        },
        footer: row.clone(),
        // The kit has one lit row, which starts at the value.
        keys: row.selected.clone(),
        lights_first: true,
        row,
        check: Some(("icons/check.svg".into(), r(12.))),
        detail: small(px(0.)),
        badge: Surface {
            fill: Some(c.secondary.into()),
            text: Some(c.secondary_foreground),
            radius: theme.radius,
            padding: sides(px(0.), r(6.)),
            font: small(px(0.)).font,
            ..Surface::default()
        },
        heading: TextLook {
            font: font.clone(),
            padding: sides(r(4.), px(7.)),
            ..small(px(0.))
        },
        line: LineLook {
            color: c.border,
            margin: sides(r(4.), px(0.)),
        },
        empty: TextLook {
            font,
            color: Some(c.muted_foreground.opacity(0.6)),
            padding: sides(r(24.) - px(4.), px(0.)),
        },
        empty_icon: Some(("icons/inbox.svg".into(), px(28.))),
        ..SelectLook::default()
    }
}

/// The kit's small one.
fn plain_small_select(theme: &Theme) -> SelectLook {
    let (mut look, r) = (plain_select(theme), rem(theme));
    look.trigger.shape.height = Some(r(24.));
    look.trigger.shape.padding = sides(px(0.), px(8.));
    look.trigger.shape.icon = r(14.);
    for padding in [
        &mut look.row.shape.padding,
        &mut look.heading.padding,
        &mut look.footer.shape.padding,
    ] {
        *padding = sides(r(2.), px(5.));
    }
    look.search.field.shape.gap = px(4.);
    look
}

fn plain_menu(theme: &Theme) -> MenuLook {
    let (c, r) = (&theme.colors, rem(theme));
    let mut row = Look::default();
    row.shape.height = Some(r(26.));
    row.shape.padding = sides(px(0.), r(8.));
    row.shape.radius = (theme.radius - r(4.)).max(px(0.));
    row.shape.gap = r(4.);
    row.shape.font.size = Some(r(14.));
    row.shape.icon = r(12.);
    row.rest.text = Some(c.foreground);
    row.hover = face(c.accent, c.accent_foreground);
    row.disabled.text = Some(c.muted_foreground);
    let mut danger = row.clone();
    danger.rest.text = Some(c.danger);
    danger.hover = face(c.danger.opacity(0.12), c.danger);
    MenuLook {
        list: Surface {
            padding: Edges::all(r(4.)),
            ..plain_surface(theme)
        },
        gap: r(4.),
        min_width: r(128.),
        max_width: Some(r(500.)),
        row: Looks::new(row).with(Kind::DANGER, danger),
        row_gap: r(2.),
        line: LineLook {
            color: c.border,
            margin: Edges {
                top: r(2.) + px(1.),
                ..sides(r(2.), r(-4.))
            },
        },
        max_height: None,
        long: Some((20, r(450.))),
        scrollbar: true,
        icon_column: true,
        chevron: (
            "icons/chevron-right.svg".into(),
            r(12.),
            Some(c.muted_foreground),
        ),
        chevron_gap: r(8.),
        sub_gap: r(4.),
    }
}

/// The kit's ring.
fn plain_focus(theme: &Theme, always: bool) -> Option<FocusRing> {
    let ring = theme.colors.ring;
    Some(FocusRing {
        color: ring.alpha(0.5),
        // Without the ring there is a line along the edge.
        width: px(if theme.focus_ring { 3. } else { 0. }),
        always,
        edge: (!theme.focus_ring).then_some(ring),
        inside: false,
    })
}

/// The same around a border, which gets the ring's colour.
fn plain_field_focus(theme: &Theme, always: bool) -> Option<FocusRing> {
    plain_focus(theme, always).map(|ring| FocusRing {
        edge: Some(theme.colors.ring),
        ..ring
    })
}

/// The fill of a disabled field.
fn field_disabled(theme: &Theme) -> Hsla {
    theme.colors.input.mix_oklab(theme.transparent, 0.8)
}

fn plain_slider(theme: &Theme) -> SliderLook {
    let (c, r) = (&theme.colors, rem(theme));
    SliderLook {
        track: c.slider_bar.opacity(0.2),
        track_pressed: Some(c.slider_bar.opacity(0.4)),
        fill: theme.tokens.slider_bar.into(),
        glow: Vec::new(),
        height: r(6.),
        hit: r(24.),
        radius: theme.radius_full(),
        thumb: c.slider_thumb,
        thumb_size: r(16.),
        thumb_border: Some((px(1.), c.slider_bar.opacity(0.5))),
        thumb_shadow: Vec::new(),
        cursor: None,
        focus: plain_focus(theme, true),
        ring_on_hover: true,
        value: sized(theme, 14.),
        value_gap: r(12.),
        value_width: r(40.),
    }
}

fn plain_checkbox(theme: &Theme) -> CheckboxLook {
    let (c, r) = (&theme.colors, rem(theme));
    let face = |fill: Background, border, mark| CheckboxFace { fill, border, mark };
    let (mark, half) = (c.primary_foreground, c.primary.opacity(0.5));
    let field = theme.input_background().into();
    CheckboxLook {
        size: r(16.),
        radius: theme.radius.min(px(4.)),
        mark: r(12.),
        on: face(theme.tokens.primary.into(), c.primary, mark),
        off: face(field, c.muted_foreground, mark),
        disabled_on: face(half.into(), half, mark.opacity(0.5)),
        disabled_off: face(field, c.muted_foreground.opacity(0.5), mark.opacity(0.5)),
        cursor: None,
        label: TextLook {
            color: Some(c.foreground),
            ..sized(theme, 14.)
        },
        label_disabled: Some(c.muted_foreground),
        top: r(0.75),
        gap: r(8.),
        focus: plain_focus(theme, false),
        focus_radius: theme.radius * 0.5,
    }
}

fn plain_tags(theme: &Theme) -> Looks<TagLook> {
    let (c, r) = (&theme.colors, rem(theme));
    let mut look = Look {
        rest: face(c.secondary, c.secondary_foreground),
        selected: face(c.primary, c.primary_foreground),
        ..Look::default()
    };
    look.shape = Shape {
        padding: sides(r(4.), r(10.)),
        border: Edges::all(px(1.)),
        radius: theme.radius,
        gap: r(4.),
        font: Font {
            size: Some(r(12.)),
            line: Some(r(15.)),
            ..Font::default()
        },
        icon: r(12.),
        focus: plain_focus(theme, false),
        ..Shape::default()
    };
    look.rest.border = Some(c.border);
    look.selected.border = Some(c.primary);
    look.disabled.opacity = Some(0.5);
    let tag = |look| TagLook {
        look,
        icon_margin: px(0.),
        dot: r(6.),
        suffix: Some(c.muted_foreground),
        remove: ("icons/close.svg".into(), r(12.), Some(c.muted_foreground)),
    };
    let filled = |fill: Hsla, text| {
        let mut look = look.clone();
        look.rest = Face {
            border: Some(fill),
            ..face(fill, text)
        };
        tag(look)
    };
    let mut small = look.clone();
    small.shape.padding = sides(r(2.), r(6.));
    small.shape.radius = theme.radius * 0.5;
    small.shape.font.size = Some(r(10.));
    small.shape.font.line = Some(r(12.5));
    Looks::new(tag(look.clone()))
        .with(Kind::PRIMARY, filled(c.primary, c.primary_foreground))
        .with(Kind::SUCCESS, filled(c.success, c.success_foreground))
        .with(Kind::WARNING, filled(c.warning, c.warning_foreground))
        .with(Kind::DANGER, filled(c.danger, c.danger_foreground))
        .with(Kind::SMALL, tag(small))
}

/// As in the kit's settings.
fn plain_row(theme: &Theme) -> RowLook {
    let r = rem(theme);
    RowLook {
        columns: Columns::Ends,
        padding: Edges::default(),
        gap: r(12.),
        label: TextLook {
            font: Font {
                line: Some(r(20.)),
                weight: Some(FontWeight::MEDIUM),
                ..sized(theme, 14.).font
            },
            color: Some(theme.colors.foreground),
            ..TextLook::default()
        },
        hint: TextLook {
            color: Some(theme.colors.muted_foreground),
            font: Font {
                line: None,
                ..sized(theme, 14.).font
            },
            ..TextLook::default()
        },
        controls_height: px(0.),
        controls_gap: r(8.),
    }
}

/// Text at a size, with the kit's line height.
fn sized(theme: &Theme, size: f32) -> TextLook {
    let r = rem(theme);
    TextLook {
        font: Font {
            size: Some(r(size)),
            line: Some(r(size * 1.25)),
            ..Font::default()
        },
        ..TextLook::default()
    }
}

/// The kit's medium input.
fn plain_input(theme: &Theme) -> InputLook {
    let (c, r) = (&theme.colors, rem(theme));
    InputLook {
        field: Look {
            shape: Shape {
                height: Some(r(32.)),
                padding: sides(px(8.), px(10.)),
                border: Edges::all(px(1.)),
                radius: theme.radius,
                gap: px(6.),
                icon: r(14.),
                focus: plain_focus(theme, true),
                ..Shape::default()
            },
            rest: Face {
                border: Some(c.input),
                ..face(theme.input_background(), c.foreground)
            },
            // The kit fades the text itself.
            disabled: fill_of(field_disabled(theme).opacity(0.5)),
            ..Look::default()
        },
        focus: Face {
            border: Some(c.ring),
            ..Face::default()
        },
        ..InputLook::default()
    }
}

fn plain_inputs(theme: &Theme) -> Looks<InputLook> {
    let (look, r) = (plain_input(theme), rem(theme));
    let mut number = look.clone();
    number.field.disabled = Face {
        border: Some(theme.colors.input.opacity(0.5)),
        opacity: Some(0.5),
        ..fill_of(field_disabled(theme))
    };
    let mut small = look.clone();
    small.field.shape.height = Some(r(24.));
    small.field.shape.padding = sides(px(2.), px(8.));
    small.field.shape.gap = px(4.);
    Looks::new(look)
        .with(Kind::NUMBER, number)
        .with(Kind::SMALL, small)
}

fn plain_recorder(theme: &Theme) -> RecorderLook {
    let c = &theme.colors;
    let mut look = RecorderLook::of(&plain_input(theme), c.muted_foreground, c.danger);
    let r = rem(theme);
    look.field.shape.padding = sides(px(0.), r(10.));
    look.field.shape.font.size = Some(r(14.));
    look.key.shape.font.family = Some(theme.mono_font_family.clone());
    look
}

fn plain_card(theme: &Theme) -> CardLook {
    let (c, r) = (&theme.colors, rem(theme));
    CardLook {
        surface: Surface {
            text: Some(c.group_box_foreground),
            border: Some(c.border),
            border_width: px(1.),
            radius: theme.radius,
            padding: Edges::all(r(16.)),
            ..Surface::default()
        },
        gap: Some(r(16.)),
        title: Font {
            line: Some(r(20.)),
            ..Font::default()
        },
        title_color: Some(c.muted_foreground),
        title_gap: r(8.),
    }
}

fn plain_banners(theme: &Theme) -> Looks<BannerLook> {
    let (c, r) = (&theme.colors, rem(theme));
    let look = |fill: Hsla, border, text| BannerLook {
        surface: Surface {
            fill: Some(fill.into()),
            text: Some(text),
            border: Some(border),
            border_width: px(1.),
            radius: theme.radius,
            padding: sides(r(10.), r(16.)),
            font: Font {
                size: Some(r(14.)),
                ..Font::default()
            },
            ..Surface::default()
        },
        gap: r(12.),
        icon_size: r(14.),
        icon_color: None,
        detail: Font {
            size: Some(r(14.)),
            ..Font::default()
        },
        detail_color: None,
    };
    let tinted = |color: Hsla| look(color.opacity(0.04), color.opacity(0.3), color);
    Looks::new(look(c.background, c.border, c.foreground))
        .with(Kind::SUCCESS, tinted(c.success))
        .with(Kind::WARNING, tinted(c.warning))
        .with(Kind::DANGER, tinted(c.danger))
}

fn plain_notices(theme: &Theme) -> Looks<NoticeLook> {
    let (c, r) = (&theme.colors, rem(theme));
    let look = |path: &'static str, color| NoticeLook {
        surface: Surface {
            fill: Some(theme.tokens.popover.into()),
            text: Some(c.foreground),
            border: Some(c.border),
            border_width: px(1.),
            radius: theme.radius_lg,
            padding: sides(r(14.), r(16.)),
            font: Font {
                weight: Some(FontWeight::SEMIBOLD),
                line: Some(r(20.)),
                ..sized(theme, 14.).font
            },
            ..Surface::default()
        },
        mark: NoticeMark::Icon(path.into(), color),
        gap: r(12.),
        centered: false,
        detail: TextLook {
            font: Font {
                line: Some(r(20.)),
                ..sized(theme, 14.).font
            },
            ..TextLook::default()
        },
        action: TextLook {
            color: Some(c.link),
            ..sized(theme, 14.)
        },
        close: None,
        place: theme.notification.placement,
        width: theme.notification.width,
    };
    Looks::new(look("icons/info.svg", c.info))
        .with(Kind::SUCCESS, look("icons/circle-check.svg", c.success))
        .with(Kind::WARNING, look("icons/triangle-alert.svg", c.warning))
        .with(Kind::DANGER, look("icons/circle-x.svg", c.danger))
}

fn plain_dialog(theme: &Theme) -> DialogLook {
    let (c, r) = (&theme.colors, rem(theme));
    let shadow = |y, blur, spread| BoxShadow {
        color: gpui_kit::black().opacity(0.1),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    let room = |top: f32, bottom: f32| Edges {
        top: r(top),
        bottom: r(bottom),
        ..sides(px(0.), r(16.))
    };
    DialogLook {
        card: Surface {
            fill: Some(theme.tokens.background.into()),
            text: Some(c.foreground),
            border: Some(c.border),
            border_width: px(1.),
            radius: theme.radius_lg,
            shadow: vec![shadow(20., 25., -5.), shadow(8., 10., -6.)],
            ..Surface::default()
        },
        scrim: c.overlay,
        width: px(448.),
        title: Font {
            size: Some(r(16.)),
            line: Some(r(20.)),
            weight: Some(FontWeight::SEMIBOLD),
            ..Font::default()
        },
        header: DialogHeader {
            title: room(16., 0.),
            body: room(8., 16.),
        },
        footer: DialogFooter {
            padding: room(0., 16.),
            line: None,
            gap: r(8.),
            confirm_size: Kind::DEFAULT,
        },
        cancel: Kind::DEFAULT,
        confirm: Kind::PRIMARY,
    }
}

fn plain_colour(theme: &Theme) -> ColourLook {
    let (c, r) = (&theme.colors, rem(theme));
    let boxed = |height: Option<f32>, radius: Pixels, border: Option<Hsla>| {
        let mut look = Look::default();
        look.shape.height = height.map(r);
        look.shape.radius = radius;
        look.shape.border = Edges::all(px(1.));
        look.rest.border = border;
        look
    };
    let ring = plain_focus(theme, false);
    let small = |size| Font {
        family: Some(theme.mono_font_family.clone()),
        size: Some(r(size)),
        ..Font::default()
    };
    let edge = Some(c.border);
    let mut swatch = boxed(Some(32.), theme.radius, edge);
    swatch.shape.width = Some(r(32.));
    swatch.shape.focus = ring.clone();
    swatch.disabled.opacity = Some(0.5);
    // The kit's has 32, which is too high for a row.
    let mut row_swatch = swatch.clone();
    row_swatch.shape.width = Some(r(24.));
    row_swatch.shape.height = Some(r(24.));
    let mut row = boxed(None, theme.radius, edge);
    row.shape.padding = sides(r(6.), r(10.));
    row.shape.focus = ring.clone();
    row.shape.font.size = Some(r(14.));
    row.rest.text = Some(c.foreground);
    row.hover = fill_of(c.accent);
    row.disabled.opacity = Some(0.5);
    let mut hex = boxed(Some(24.), theme.radius, Some(c.input));
    hex.shape.padding = sides(px(0.), r(10.));
    hex.shape.focus = ring;
    hex.shape.font = sized(theme, 14.).font;
    hex.rest = Face {
        border: Some(c.input),
        ..face(theme.input_background(), c.foreground)
    };
    let mut channel = Look {
        rest: fill_of(c.muted),
        ..Look::default()
    };
    channel.shape.padding = sides(r(4.), px(0.));
    channel.shape.radius = r(4.);
    channel.shape.font = small(11.);
    let mut preset = swatch.clone();
    preset.shape.radius = px(0.);
    preset.shape.width = Some(r(20.));
    preset.shape.height = Some(r(20.));
    ColourLook {
        row_swatch,
        swatch,
        row,
        panel: Surface {
            padding: Edges::all(r(14.)),
            ..plain_surface(theme)
        },
        gap: r(4.),
        width: r(320.),
        fields_width: r(104.),
        column_gap: r(12.),
        parts_gap: r(12.),
        fields_gap: r(12.),
        square: boxed(Some(140.), theme.radius, Some(theme.transparent)),
        strip: boxed(Some(12.), px(0.), Some(theme.transparent)),
        focus: c.ring,
        hues: (0..=6u8)
            .map(|ix| {
                let h = f32::from(ix) * 60.;
                Hsv { h, s: 1., v: 1. }.rgba(255).into()
            })
            .collect(),
        checks: [c.border, c.muted_foreground],
        preview: boxed(None, theme.radius, edge),
        hex,
        hex_sign: None,
        short_hex: true,
        channel,
        channel_gap: r(4.),
        preset,
        preset_columns: 4,
        preset_gap: r(4.),
    }
}

fn plain_diagram(theme: &Theme) -> DiagramLook {
    let (c, r) = (&theme.colors, rem(theme));
    DiagramLook {
        canvas: Surface {
            border: Some(c.border),
            border_width: px(1.),
            radius: theme.radius,
            ..Surface::default()
        },
        width: r(180.),
        header: r(28.),
        row: r(24.),
        column_gap: r(60.),
        row_gap: r(16.),
        margin: r(16.),
        radius: theme.radius,
        font: Font {
            size: Some(r(13.)),
            ..Font::default()
        },
        mono: Some(theme.mono_font_family.clone()),
        fill: c.background.into(),
        text: c.foreground,
        muted: c.muted_foreground,
        chosen: c.foreground,
        line: px(2.),
    }
}

fn plain_surface(theme: &Theme) -> Surface {
    let c = &theme.colors;
    let shadow = |color, y, blur, spread| BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    let ink = gpui_kit::black().opacity(0.1);
    Surface {
        fill: Some(theme.tokens.popover.into()),
        text: Some(c.popover_foreground),
        radius: theme.radius,
        shadow: vec![
            // A line around it, in place of a border.
            shadow(c.foreground.alpha(0.1), 0., 0., 1.),
            shadow(ink, 4., 3., -1.),
            shadow(ink, 2., 2., -2.),
        ],
        ..Surface::default()
    }
}

fn face(fill: impl Into<Background>, text: Hsla) -> Face {
    Face {
        text: Some(text),
        ..fill_of(fill)
    }
}

fn fill_of(fill: impl Into<Background>) -> Face {
    Face {
        fill: Some(fill.into()),
        ..Face::default()
    }
}

fn sides(vertical: Pixels, horizontal: Pixels) -> Edges<Pixels> {
    Edges {
        top: vertical,
        bottom: vertical,
        left: horizontal,
        right: horizontal,
    }
}

struct Active {
    style: Style,
    /// The app's, which doesn't follow the kit's theme.
    own: bool,
}

impl Global for Active {}

/// Uses [`Style::plain`], also after the kit's theme changes, until the app sets a style. After `gpui_kit::init`.
pub fn init(cx: &mut App) {
    if cx.has_global::<Active>() {
        return;
    }
    let style = Style::plain(cx.theme());
    cx.set_global(Active { style, own: false });
    cx.observe_global::<Theme>(|cx| {
        if !cx.global::<Active>().own {
            let style = Style::plain(cx.theme());
            cx.set_global(Active { style, own: false });
            cx.refresh_windows();
        }
    })
    .detach();
}

/// Every widget is drawn with `style` from now on.
pub fn set_style(style: Style, cx: &mut App) {
    cx.set_global(Active { style, own: true });
    cx.refresh_windows();
}

/// The style now.
///
/// # Panics
///
/// Before [`init`] or [`set_style`].
#[must_use]
pub fn style(cx: &App) -> &Style {
    let active = cx.try_global::<Active>();
    &active
        .expect("call beals_widgets::init or set_style first")
        .style
}

/// At a press on a widget, which would get the focus.
pub(crate) fn on_press(window: &mut Window, cx: &App) {
    if !style(cx).press_moves_focus {
        window.prevent_default();
    }
}

/// Draws with a look. For an element, and for the style of one of its states.
pub(crate) trait Drawn: Styled {
    fn draw_face(mut self, face: &Face) -> Self {
        if let Some(fill) = face.fill {
            self = self.bg(fill);
        }
        if let Some(text) = face.text {
            self = self.text_color(text);
        }
        if let Some(border) = face.border {
            self = self.border_color(border);
        }
        if let Some(shadow) = &face.shadow {
            self = self.shadow(shadow.clone());
        }
        if let Some(underline) = face.underline {
            self.text_style().underline = underline.then(|| UnderlineStyle {
                thickness: px(1.),
                ..UnderlineStyle::default()
            });
        }
        if let Some(opacity) = face.opacity {
            self = self.opacity(opacity);
        }
        if let Some(cursor) = face.cursor {
            self = self.cursor(cursor);
        }
        self
    }

    fn draw_shape(mut self, shape: &Shape) -> Self {
        let (padding, border) = (&shape.padding, &shape.border);
        self = self
            .pt(padding.top)
            .pr(padding.right)
            .pb(padding.bottom)
            .pl(padding.left)
            .rounded(shape.radius)
            .draw_font(&shape.font);
        let widths = &mut self.style().border_widths;
        widths.top = Some(border.top.into());
        widths.right = Some(border.right.into());
        widths.bottom = Some(border.bottom.into());
        widths.left = Some(border.left.into());
        if shape.dashed {
            self.style().border_style = Some(BorderStyle::Dashed);
        }
        if let Some(height) = shape.height {
            self = self.h(height);
        }
        if let Some(width) = shape.width {
            self = self.w(width);
        }
        self
    }

    fn draw_surface(mut self, surface: &Surface) -> Self {
        self = self
            .draw_shape(&Shape {
                padding: surface.padding,
                border: Edges::all(surface.border_width),
                radius: surface.radius,
                font: surface.font.clone(),
                ..Shape::default()
            })
            .shadow(surface.shadow.clone());
        if let Some(fill) = surface.fill {
            self = self.bg(fill);
        }
        if let Some(text) = surface.text {
            self = self.text_color(text);
        }
        if let Some(border) = surface.border {
            self = self.border_color(border);
        }
        self
    }

    fn draw_font(mut self, font: &Font) -> Self {
        if let Some(family) = &font.family {
            self = self.font_family(family.clone());
        }
        if let Some(size) = font.size {
            self = self.text_size(size);
        }
        if let Some(line) = font.line {
            self = self.line_height(line);
        }
        if let Some(weight) = font.weight {
            self = self.font_weight(weight);
        }
        self
    }
}

impl<T: Styled> Drawn for T {}

/// The ring around an element of this shape, as children of it. Children, as a shadow would replace the look's own
/// and show through an element without a fill.
pub(crate) fn focus_ring(shape: &Shape) -> Vec<Div> {
    let Some(ring) = &shape.focus else {
        return Vec::new();
    };
    let line = |out: Pixels, width: Pixels, color: Hsla| {
        let at = |border: Pixels| -(out + border);
        div()
            .absolute()
            .top(at(shape.border.top))
            .right(at(shape.border.right))
            .bottom(at(shape.border.bottom))
            .left(at(shape.border.left))
            .rounded(shape.radius + out)
            .border(width)
            .border_color(color)
    };
    // A border has its colour instead: `FocusRing::on_border`.
    let edge = ring.edge.filter(|_| shape.border.top == px(0.));
    let edge = edge.map(|color| line(px(0.), px(1.), color));
    let out = if ring.inside { px(0.) } else { ring.width };
    let ring = line(out, ring.width, ring.color);
    edge.into_iter().chain([ring]).collect()
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::{ActiveTheme, Theme};
    use gpui_kit::{Hsla, TestAppContext, blue, green, px, red};

    use super::{Face, Kind, Look, Looks, State, Style, init, set_style, style};

    fn text(color: Hsla) -> Face {
        Face {
            text: Some(color),
            ..Face::default()
        }
    }

    #[test]
    fn faces_lie_over_each_other() {
        let opacity = |opacity| Face {
            opacity: Some(opacity),
            ..Face::default()
        };
        let mut look = Look {
            rest: text(red()),
            hover: text(green()),
            selected: text(blue()),
            disabled: opacity(0.5),
            loading: opacity(0.8),
            ..Look::default()
        };
        let rest = State::default();
        let hover = State {
            hover: true,
            ..rest
        };
        let color = |look: &Look, state| look.face(state).text.unwrap();
        assert_eq!(color(&look, rest), red());
        assert_eq!(color(&look, hover), green());
        let disabled = State {
            disabled: true,
            ..hover
        };
        assert_eq!(
            look.face(disabled),
            Face {
                opacity: Some(0.5),
                ..text(red())
            }
        );
        let selected = State {
            selected: true,
            ..hover
        };
        assert_eq!(color(&look, selected), blue());
        let both = State {
            selected: true,
            ..disabled
        };
        assert_eq!(
            look.face(both),
            Face {
                opacity: Some(0.5),
                ..text(blue())
            }
        );
        look.selected_hovers = true;
        assert_eq!(color(&look, selected), green());

        let loading = State {
            loading: true,
            ..hover
        };
        assert_eq!(
            look.face(loading),
            Face {
                opacity: Some(0.8),
                ..text(green())
            }
        );
        look.loading_blocks = true;
        assert_eq!(color(&look, loading), red());
        let off = State {
            disabled: true,
            ..loading
        };
        assert_eq!(look.face(off).opacity, Some(0.5));
    }

    #[test]
    fn a_kind_that_is_not_there_is_the_default() {
        let looks = Looks::new(1).with(Kind::GHOST, 2).with(Kind::GHOST, 3);
        assert_eq!(*looks.get(Kind::GHOST), 3);
        assert_eq!(*looks.get(Kind("typo")), 1);
        assert_eq!(*looks.with(Kind::DEFAULT, 4).get(Kind::DEFAULT), 4);
    }

    #[gpui_kit::test]
    fn the_plain_style_follows_the_theme_and_an_apps_does_not(cx: &mut TestAppContext) {
        let radius =
            |cx: &TestAppContext| cx.read(|cx| style(cx).button.get(Kind::DEFAULT).shape.radius);
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
            Theme::update(cx, |theme| theme.radius = px(11.));
        });
        assert_eq!(radius(cx), px(11.));
        cx.update(|cx| {
            set_style(Style::plain(cx.theme()), cx);
            Theme::update(cx, |theme| theme.radius = px(3.));
        });
        assert_eq!(radius(cx), px(11.));
    }
}
