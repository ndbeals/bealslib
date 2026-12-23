//! How widgets look: plain data that an app sets once.

use std::cell::RefCell;
use std::collections::HashSet;

use gpui_kit::ParentElement;
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::{
    Anchor, App, Background, BorderStyle, BoxShadow, CursorStyle, Div, Edges, FocusHandle,
    FontWeight, Global, Hsla, Pixels, SharedString, Styled, UnderlineStyle, Window, div, point, px,
    size,
};

use crate::{
    BannerLook, CardLook, CheckboxFace, CheckboxLook, ColourLook, Columns, DialogFooter,
    DialogHeader, DialogLook, DotLook, Hsv, InputLook, LineLook, MenuLook, NoticeLook, NoticeMark,
    PopoverLook, RowLook, SearchLook, SegmentedLook, SelectLook, SliderLook, SpinnerDraw,
    SpinnerLook, SwitchFace, SwitchLook, TagLook,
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
}

impl FocusRing {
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
    pub card: Looks<CardLook>,
    pub banner: Looks<BannerLook>,
    pub notice: Looks<NoticeLook>,
    pub dialog: DialogLook,
    pub colour: ColourLook,
    /// Whether a press on a button, a switch, a checkbox or a tag takes the focus from a text field, whose app may wait
    /// for that to save the text. Also on a disabled button: the text may be what enables it.
    pub press_moves_focus: bool,
}

impl Style {
    /// The kit's own look, from its theme.
    #[must_use]
    pub fn plain(theme: &Theme) -> Style {
        let c = &theme.colors;
        let look = |[fill, text, hover, pressed]: [Hsla; 4]| Look {
            shape: Shape {
                height: Some(px(32.)),
                padding: sides(px(0.), px(10.)),
                radius: theme.radius,
                gap: px(8.),
                font: Font {
                    size: Some(px(14.)),
                    line: Some(px(17.5)),
                    ..Font::default()
                },
                icon: px(16.),
                focus: Some(FocusRing {
                    color: c.ring.opacity(0.5),
                    width: px(3.),
                    always: false,
                    edge: None,
                }),
                ..Shape::default()
            },
            rest: face(fill, text),
            hover: fill_of(hover),
            pressed: fill_of(pressed),
            selected: fill_of(pressed),
            disabled: Face {
                opacity: Some(0.5),
                ..Face::default()
            },
            loading: Face {
                opacity: Some(0.8),
                ..Face::default()
            },
            loading_blocks: true,
            ..Look::default()
        };
        let none = theme.transparent;
        let mut default = look([
            c.button,
            c.button_foreground,
            c.button_hover,
            c.button_active,
        ]);
        default.shape.border = Edges::all(px(1.));
        default.rest.border = Some(c.input);
        let ghost = look([none, c.foreground, c.accent, c.accent]);
        let mut icon = ghost.clone();
        icon.shape.width = Some(px(32.));
        icon.shape.padding = Edges::default();
        let mut link = look([none, c.link, none, none]);
        link.shape.height = None;
        link.shape.padding = Edges::default();
        link.rest.underline = Some(true);
        link.rest.cursor = Some(CursorStyle::PointingHand);
        link.disabled.cursor = Some(CursorStyle::Arrow);
        let primary = [
            c.button_primary,
            c.button_primary_foreground,
            c.button_primary_hover,
            c.button_primary_active,
        ];
        let danger = [
            c.button_danger,
            c.button_danger_foreground,
            c.button_danger_hover,
            c.button_danger_active,
        ];
        Style {
            button: Looks::new(default)
                .with(Kind::PRIMARY, look(primary))
                .with(Kind::DANGER, look(danger))
                .with(Kind::GHOST, ghost)
                .with(
                    Kind::DANGER_GHOST,
                    look([none, c.danger, c.accent, c.accent]),
                )
                .with(Kind::LINK, link)
                .with(Kind::ICON, icon),
            sizes: Looks::new(|_| {}),
            spinner: SpinnerLook {
                size: px(16.),
                draw: SpinnerDraw::Icon {
                    path: "icons/loader.svg".into(),
                    color: None,
                },
            },
            switch: Looks::new(plain_switch(theme)),
            segmented: Looks::new(plain_segmented(theme)),
            tooltip: Surface {
                padding: sides(px(2.), px(8.)),
                font: Font {
                    family: Some(theme.font_family.clone()),
                    size: Some(px(14.)),
                    ..Font::default()
                },
                ..plain_surface(theme)
            },
            popover: PopoverLook {
                surface: plain_surface(theme),
                gap: px(4.),
                blocks: false,
            },
            select: Looks::new(plain_select(theme)),
            menu: plain_menu(theme),
            context_menu: plain_menu(theme),
            slider: plain_slider(theme),
            checkbox: Looks::new(plain_checkbox(theme)),
            tag: Looks::new(plain_tag(theme)),
            row: plain_row(theme),
            input: Looks::new(plain_input(theme)).with(Kind::NUMBER, plain_input(theme)),
            card: Looks::new(plain_card(theme)),
            banner: Looks::new(plain_banner(theme)),
            notice: plain_notices(theme),
            dialog: plain_dialog(theme),
            colour: plain_colour(theme),
            press_moves_focus: false,
        }
    }
}

fn plain_switch(theme: &Theme) -> SwitchLook {
    let c = &theme.colors;
    let face = |track: Hsla| SwitchFace {
        track: track.into(),
        knob: c.switch_thumb,
        shadow: Vec::new(),
    };
    SwitchLook {
        track: size(px(36.), px(20.)),
        knob: px(16.),
        inset: px(2.),
        on: face(c.primary),
        off: face(c.switch),
        disabled_on: face(c.primary),
        disabled_off: face(c.switch),
        disabled_opacity: 0.5,
        cursor: CursorStyle::Arrow,
        disabled_cursor: CursorStyle::Arrow,
        label: Font {
            size: Some(px(14.)),
            ..Font::default()
        },
        label_disabled_opacity: 0.5,
        gap: px(8.),
        focus: Some(FocusRing {
            color: c.ring.opacity(0.5),
            width: px(3.),
            always: false,
            edge: None,
        }),
        slides: true,
    }
}

fn plain_segmented(theme: &Theme) -> SegmentedLook {
    let c = &theme.colors;
    let mut track = Look::default();
    track.shape.height = Some(px(32.));
    track.shape.padding = sides(px(2.), px(2.));
    track.shape.radius = theme.radius;
    track.rest = fill_of(c.tab_bar_segmented);
    track.disabled.opacity = Some(0.5);
    let mut segment = Look {
        shape: Shape {
            height: Some(px(28.)),
            padding: sides(px(0.), px(12.)),
            radius: theme.radius,
            gap: px(6.),
            font: Font {
                size: Some(px(14.)),
                ..Font::default()
            },
            icon: px(16.),
            focus: Some(FocusRing {
                color: c.ring.opacity(0.5),
                width: px(3.),
                always: false,
                edge: None,
            }),
            ..Shape::default()
        },
        ..Look::default()
    };
    segment.rest.text = Some(c.tab_foreground);
    segment.hover.text = Some(c.tab_active_foreground);
    segment.selected = face(c.background, c.tab_active_foreground);
    segment.disabled.opacity = Some(0.5);
    SegmentedLook {
        track,
        segment,
        ..SegmentedLook::default()
    }
}

fn plain_select(theme: &Theme) -> SelectLook {
    let c = &theme.colors;
    let font = Font {
        size: Some(px(14.)),
        ..Font::default()
    };
    let mut trigger = Look::default();
    trigger.shape.height = Some(px(32.));
    trigger.shape.padding = sides(px(0.), px(10.));
    trigger.shape.border = Edges::all(px(1.));
    trigger.shape.radius = theme.radius;
    trigger.shape.gap = px(4.);
    trigger.shape.font = font.clone();
    trigger.shape.icon = px(16.);
    trigger.shape.focus = Some(FocusRing {
        color: c.ring.opacity(0.5),
        width: px(3.),
        always: true,
        edge: Some(c.ring),
    });
    trigger.rest = Face {
        border: Some(c.input),
        icon: Some(c.muted_foreground),
        ..face(theme.input_background(), c.foreground)
    };
    trigger.disabled.opacity = Some(0.5);
    let mut row = Look::default();
    row.shape.padding = sides(px(4.), px(7.));
    row.shape.radius = (theme.radius - px(4.)).max(px(0.));
    row.shape.gap = px(4.);
    row.shape.font = font.clone();
    row.shape.icon = px(16.);
    row.rest.text = Some(c.foreground);
    row.hover = face(c.accent, c.accent_foreground);
    row.selected_hovers = true;
    row.disabled.text = Some(c.muted_foreground);
    row.disabled.cursor = Some(CursorStyle::OperationNotAllowed);
    let mut field = Look::default();
    field.shape.padding = sides(px(0.), px(8.));
    field.shape.border.bottom = px(1.);
    field.shape.gap = px(4.);
    field.shape.font = font.clone();
    field.shape.icon = px(16.);
    field.rest.border = Some(c.border);
    field.rest.icon = Some(c.muted_foreground);
    let small = |vertical| TextLook {
        font: Font {
            size: Some(px(12.)),
            ..Font::default()
        },
        color: Some(c.muted_foreground),
        padding: sides(vertical, px(0.)),
    };
    SelectLook {
        trigger,
        placeholder: Some(c.muted_foreground),
        prefix: small(px(0.)),
        dot: DotLook {
            size: px(6.),
            gap: px(6.),
            ..DotLook::default()
        },
        chevron: Some("icons/chevron-down.svg".into()),
        list: Surface {
            padding: Edges::all(px(4.)),
            ..plain_surface(theme)
        },
        gap: px(6.),
        max_height: px(320.),
        search: SearchLook {
            field,
            icon: Some("icons/search.svg".into()),
            placeholder: Some(c.muted_foreground),
            clears: true,
            ..SearchLook::default()
        },
        footer: row.clone(),
        row,
        check: Some(("icons/check.svg".into(), px(12.))),
        detail: small(px(0.)),
        badge: Surface {
            fill: Some(c.secondary.into()),
            text: Some(c.secondary_foreground),
            radius: theme.radius,
            padding: sides(px(0.), px(6.)),
            font: small(px(0.)).font,
            ..Surface::default()
        },
        heading: TextLook {
            padding: sides(px(4.), px(7.)),
            ..small(px(0.))
        },
        line: LineLook {
            color: c.border,
            margin: sides(px(4.), px(0.)),
        },
        empty: TextLook {
            font,
            color: Some(c.muted_foreground),
            padding: sides(px(4.), px(7.)),
        },
        ..SelectLook::default()
    }
}

fn plain_menu(theme: &Theme) -> MenuLook {
    let c = &theme.colors;
    let mut row = Look::default();
    row.shape.height = Some(px(26.));
    row.shape.padding = sides(px(0.), px(8.));
    row.shape.radius = (theme.radius - px(4.)).max(px(0.));
    row.shape.gap = px(4.);
    row.shape.font.size = Some(px(14.));
    row.shape.icon = px(12.);
    row.rest.text = Some(c.foreground);
    row.hover = face(c.accent, c.accent_foreground);
    row.disabled.text = Some(c.muted_foreground);
    let mut danger = row.clone();
    danger.rest.text = Some(c.danger);
    danger.hover = face(c.danger.opacity(0.12), c.danger);
    MenuLook {
        list: Surface {
            padding: Edges::all(px(4.)),
            ..plain_surface(theme)
        },
        gap: px(4.),
        min_width: px(128.),
        max_width: Some(px(500.)),
        row: Looks::new(row).with(Kind::DANGER, danger),
        row_gap: px(2.),
        line: LineLook {
            color: c.border,
            margin: sides(px(2.), px(-4.)),
        },
        icon_column: true,
        chevron: (
            "icons/chevron-right.svg".into(),
            px(12.),
            Some(c.muted_foreground),
        ),
        sub_gap: px(4.),
    }
}

/// The kit's ring.
fn plain_focus(theme: &Theme, always: bool) -> Option<FocusRing> {
    Some(FocusRing {
        color: theme.colors.ring.opacity(0.5),
        width: px(3.),
        always,
        edge: None,
    })
}

fn plain_slider(theme: &Theme) -> SliderLook {
    let c = &theme.colors;
    SliderLook {
        track: c.slider_bar.opacity(0.2),
        track_pressed: Some(c.slider_bar.opacity(0.4)),
        fill: c.slider_bar.into(),
        glow: Vec::new(),
        height: px(6.),
        hit: px(24.),
        radius: theme.radius_full(),
        thumb: c.slider_thumb,
        thumb_size: px(16.),
        thumb_border: Some((px(1.), c.slider_bar.opacity(0.5))),
        thumb_shadow: Vec::new(),
        cursor: None,
        focus: plain_focus(theme, true),
        ring_on_hover: true,
        value: sized(14.),
        value_gap: px(12.),
        value_width: px(40.),
    }
}

fn plain_checkbox(theme: &Theme) -> CheckboxLook {
    let c = &theme.colors;
    let face = |fill: Hsla, border, mark| CheckboxFace {
        fill: fill.into(),
        border,
        mark,
    };
    let (mark, half) = (c.primary_foreground, c.primary.opacity(0.5));
    let field = theme.input_background();
    CheckboxLook {
        size: px(16.),
        radius: theme.radius.min(px(4.)),
        mark: px(12.),
        on: face(c.primary, c.primary, mark),
        off: face(field, c.muted_foreground, mark),
        disabled_on: face(half, half, mark.opacity(0.5)),
        disabled_off: face(field, c.muted_foreground.opacity(0.5), mark.opacity(0.5)),
        cursor: None,
        label: TextLook {
            color: Some(c.foreground),
            ..sized(14.)
        },
        label_disabled: Some(c.muted_foreground),
        top: px(0.75),
        gap: px(8.),
        focus: plain_focus(theme, false),
        focus_radius: theme.radius * 0.5,
    }
}

fn plain_tag(theme: &Theme) -> TagLook {
    let c = &theme.colors;
    let mut look = Look {
        rest: face(c.secondary, c.secondary_foreground),
        selected: face(c.primary, c.primary_foreground),
        ..Look::default()
    };
    look.shape = Shape {
        padding: sides(px(4.), px(10.)),
        border: Edges::all(px(1.)),
        radius: theme.radius,
        gap: px(4.),
        font: Font {
            size: Some(px(12.)),
            line: Some(px(15.)),
            ..Font::default()
        },
        icon: px(12.),
        focus: plain_focus(theme, false),
        ..Shape::default()
    };
    look.rest.border = Some(c.border);
    look.selected.border = Some(c.primary);
    look.disabled.opacity = Some(0.5);
    TagLook {
        look,
        icon_margin: px(0.),
        dot: px(6.),
        suffix: Some(c.muted_foreground),
        remove: ("icons/close.svg".into(), px(12.), Some(c.muted_foreground)),
    }
}

/// As in the kit's settings.
fn plain_row(theme: &Theme) -> RowLook {
    RowLook {
        columns: Columns::Ends,
        padding: Edges::default(),
        gap: px(12.),
        label: sized(14.),
        hint: TextLook {
            color: Some(theme.colors.muted_foreground),
            ..sized(14.)
        },
        controls_height: px(0.),
        controls_gap: px(8.),
    }
}

/// Text at a size, with the kit's line height.
fn sized(size: f32) -> TextLook {
    TextLook {
        font: Font {
            size: Some(px(size)),
            line: Some(px(size * 1.25)),
            ..Font::default()
        },
        ..TextLook::default()
    }
}

/// The kit's medium input.
fn plain_input(theme: &Theme) -> InputLook {
    let c = &theme.colors;
    InputLook {
        field: Look {
            shape: Shape {
                height: Some(px(32.)),
                padding: sides(px(8.), px(10.)),
                border: Edges::all(px(1.)),
                radius: theme.radius,
                gap: px(6.),
                icon: px(16.),
                focus: Some(FocusRing {
                    color: c.ring.opacity(0.5),
                    width: px(3.),
                    always: true,
                    edge: None,
                }),
                ..Shape::default()
            },
            rest: Face {
                border: Some(c.input),
                icon: Some(c.muted_foreground),
                ..face(theme.input_background(), c.foreground)
            },
            disabled: Face {
                opacity: Some(0.5),
                ..Face::default()
            },
            ..Look::default()
        },
        focus: Face {
            border: Some(c.ring),
            ..Face::default()
        },
        ..InputLook::default()
    }
}

fn plain_card(theme: &Theme) -> CardLook {
    CardLook {
        surface: Surface {
            border: Some(theme.colors.border),
            border_width: px(1.),
            radius: theme.radius,
            padding: Edges::all(px(16.)),
            ..Surface::default()
        },
        gap: Some(px(16.)),
        title: Font {
            size: Some(px(14.)),
            weight: Some(FontWeight::SEMIBOLD),
            ..Font::default()
        },
        title_gap: px(8.),
    }
}

fn plain_banner(theme: &Theme) -> BannerLook {
    let c = &theme.colors;
    let font = |size| Font {
        size: Some(px(size)),
        ..Font::default()
    };
    BannerLook {
        surface: Surface {
            border: Some(c.border),
            border_width: px(1.),
            radius: theme.radius,
            padding: sides(px(10.), px(16.)),
            font: font(14.),
            ..Surface::default()
        },
        gap: px(12.),
        icon_size: px(16.),
        icon_color: None,
        detail: font(12.),
        detail_color: Some(c.muted_foreground),
    }
}

fn plain_notices(theme: &Theme) -> Looks<NoticeLook> {
    let c = &theme.colors;
    let look = |path: &'static str, color| NoticeLook {
        surface: Surface {
            fill: Some(c.popover.into()),
            text: Some(c.popover_foreground),
            border: Some(c.border),
            border_width: px(1.),
            radius: theme.radius_lg,
            padding: sides(px(14.), px(16.)),
            font: Font {
                weight: Some(FontWeight::SEMIBOLD),
                ..sized(14.).font
            },
            ..Surface::default()
        },
        mark: NoticeMark::Icon(path.into(), color),
        gap: px(12.),
        centered: false,
        detail: sized(14.),
        action: TextLook {
            color: Some(c.link),
            ..sized(14.)
        },
        close: None,
        place: Anchor::TopRight,
        width: px(382.),
    };
    Looks::new(look("icons/info.svg", c.info))
        .with(Kind::SUCCESS, look("icons/circle-check.svg", c.success))
        .with(Kind::WARNING, look("icons/triangle-alert.svg", c.warning))
        .with(Kind::DANGER, look("icons/circle-x.svg", c.danger))
}

fn plain_dialog(theme: &Theme) -> DialogLook {
    let c = &theme.colors;
    let shadow = |y, blur, spread| BoxShadow {
        color: gpui_kit::black().opacity(0.1),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    let room = |top: f32, bottom: f32| Edges {
        top: px(top),
        bottom: px(bottom),
        ..sides(px(0.), px(16.))
    };
    DialogLook {
        card: Surface {
            fill: Some(c.background.into()),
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
            size: Some(px(16.)),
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
            gap: px(8.),
            confirm_size: Kind::DEFAULT,
        },
        cancel: Kind::DEFAULT,
        confirm: Kind::PRIMARY,
    }
}

fn plain_colour(theme: &Theme) -> ColourLook {
    let c = &theme.colors;
    let boxed = |height: Option<f32>, radius: f32, border: Option<Hsla>| {
        let mut look = Look::default();
        look.shape.height = height.map(px);
        look.shape.radius = px(radius);
        look.shape.border = Edges::all(px(1.));
        look.rest.border = border;
        look
    };
    let ring = Some(FocusRing {
        color: c.ring.opacity(0.5),
        width: px(3.),
        always: false,
        edge: None,
    });
    let small = |size| Font {
        family: Some(theme.mono_font_family.clone()),
        size: Some(px(size)),
        ..Font::default()
    };
    let edge = Some(c.border);
    let mut swatch = boxed(Some(24.), 4., edge);
    swatch.shape.width = Some(px(24.));
    swatch.shape.focus = ring.clone();
    swatch.disabled.opacity = Some(0.5);
    let mut row = boxed(None, 6., edge);
    row.shape.padding = sides(px(6.), px(10.));
    row.shape.focus = ring.clone();
    row.shape.font.size = Some(px(14.));
    row.rest.text = Some(c.foreground);
    row.hover = fill_of(c.accent);
    row.disabled.opacity = Some(0.5);
    let mut hex = boxed(Some(32.), 6., Some(c.input));
    hex.shape.padding = sides(px(0.), px(8.));
    hex.shape.focus = ring;
    hex.shape.font = small(12.);
    let mut channel = Look {
        rest: fill_of(c.muted),
        ..Look::default()
    };
    channel.shape.padding = sides(px(4.), px(0.));
    channel.shape.radius = px(4.);
    channel.shape.font = small(11.);
    let mut preset = swatch.clone();
    preset.shape.width = Some(px(20.));
    preset.shape.height = Some(px(20.));
    ColourLook {
        row_swatch: swatch.clone(),
        swatch,
        row,
        panel: Surface {
            padding: Edges::all(px(14.)),
            ..plain_surface(theme)
        },
        gap: px(4.),
        width: px(320.),
        fields_width: px(104.),
        column_gap: px(14.),
        parts_gap: px(10.),
        fields_gap: px(8.),
        square: boxed(Some(140.), 6., Some(theme.transparent)),
        strip: boxed(Some(13.), 0., Some(theme.transparent)),
        focus: c.ring,
        hues: (0..=6u8)
            .map(|ix| {
                let h = f32::from(ix) * 60.;
                Hsv { h, s: 1., v: 1. }.rgba(255).into()
            })
            .collect(),
        checks: [c.border, c.muted_foreground],
        preview: boxed(None, 6., edge),
        hex,
        hex_sign: None,
        channel,
        channel_gap: px(4.),
        preset,
        preset_columns: 4,
        preset_gap: px(8.),
    }
}

fn plain_surface(theme: &Theme) -> Surface {
    let c = &theme.colors;
    let shadow = |y, blur, spread| BoxShadow {
        color: gpui_kit::black().opacity(0.1),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    Surface {
        fill: Some(c.popover.into()),
        text: Some(c.popover_foreground),
        border: Some(c.border),
        border_width: px(1.),
        radius: theme.radius,
        shadow: vec![shadow(4., 6., -1.), shadow(2., 4., -2.)],
        ..Surface::default()
    }
}

fn face(fill: Hsla, text: Hsla) -> Face {
    Face {
        text: Some(text),
        ..fill_of(fill)
    }
}

fn fill_of(fill: Hsla) -> Face {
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
    let edge = ring.edge.map(|color| line(px(0.), px(1.), color));
    let ring = line(ring.width, ring.width, ring.color);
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
