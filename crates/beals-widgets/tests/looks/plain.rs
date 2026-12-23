//! The plain look against the kit's own widgets: both are painted, and what is painted is compared.

use std::rc::Rc;

use beals_widgets::{
    Button, Card, Checkbox, Entry, Input, Kind, Menu, MenuEntry, MenuItem, Popover, Segment,
    Segmented, Select, Style, Switch, Tag, set_style,
};
use gpui_kit::assets::IconName;
use gpui_kit::component as kit;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::group_box::GroupBox;
use gpui_kit::component::input::InputState;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, Theme, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, ElementId, InteractiveElement, IntoElement, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PlatformInput, Point,
    RenderOnce, Styled, TestAppContext, TestSupportExt, Window, div, point, px,
};

use super::{Bench, hex, open};

type Make = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

struct Pair {
    name: String,
    /// The kit's, and ours.
    both: [Make; 2],
}

fn pair<A: IntoElement, B: IntoElement>(
    name: impl Into<String>,
    theirs: impl Fn(&mut Window, &mut App) -> A + 'static,
    ours: impl Fn(&mut Window, &mut App) -> B + 'static,
) -> Pair {
    let theirs: Make = Rc::new(move |window, cx| theirs(window, cx).into_any_element());
    let ours: Make = Rc::new(move |window, cx| ours(window, cx).into_any_element());
    Pair {
        name: name.into(),
        both: [theirs, ours],
    }
}

/// In the cage, so that what it keeps is its own.
#[derive(gpui_kit::IntoElement)]
struct Made(Make);

impl RenderOnce for Made {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.0)(window, cx)
    }
}

/// With room for rings around the widget.
#[derive(gpui_kit::IntoElement)]
struct Cage(ElementId, Make);

impl RenderOnce for Cage {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let cage = div()
            .id(self.0)
            .test_support()
            .p(px(10.))
            .w(px(140.))
            .h(px(56.));
        cage.flex().items_start().child(Made(self.1))
    }
}

struct Compared {
    bench: Bench,
    names: Vec<String>,
    found: Vec<String>,
}

const SIDES: [&str; 2] = ["kit", "ours"];

impl Compared {
    fn new(
        pairs: Vec<Pair>,
        (mode, size, radius): (ThemeMode, f32, f32),
        cx: &mut TestAppContext,
    ) -> Compared {
        let names = pairs.iter().map(|pair| pair.name.clone()).collect();
        let build = move || {
            let rows = pairs.iter().enumerate().map(|(at, pair)| {
                let cage = |side: usize| Cage((SIDES[side], at).into(), pair.both[side].clone());
                div().flex().child(cage(0)).child(cage(1))
            });
            div().flex().flex_wrap().children(rows)
        };
        let bench = open(Style::plain(&Theme::default()), build, cx);
        bench.update(cx, |window, cx| {
            Theme::change(mode, None, cx);
            Theme::update(cx, |theme| {
                theme.font_size = px(size);
                theme.radius = px(radius);
                theme.radius_lg = px(radius + 3.);
            });
            set_style(Style::plain(cx.theme()), cx);
            window.refresh();
        });
        bench.settle(cx);
        Compared {
            bench,
            names,
            found: Vec::new(),
        }
    }

    fn at(&self, side: usize, at: usize, cx: &mut TestAppContext) -> Point<gpui_kit::Pixels> {
        self.bench.update(cx, |window, _| {
            window.find((SIDES[side], at)).bounds().origin + point(px(16.), px(17.))
        })
    }

    /// Everything painted in a cage, from its corner. `below` it too, for what opens.
    fn painted(&self, side: usize, at: usize, below: bool, cx: &mut TestAppContext) -> Vec<String> {
        // Without another frame: there are many cages.
        let painted = cx.update_window(self.bench.window, |_, window, _| {
            let scale = window.scale_factor();
            let mut cage: Bounds<_> = window.find((SIDES[side], at)).bounds().scale(scale);
            if below {
                cage.size.height *= 10.;
            }
            let quads = window.painted_quads().into_iter();
            let mut quads: Vec<String> = quads
                .filter(|quad| cage.contains(&quad.bounds.center()))
                .filter_map(|quad| {
                    let fill = quad.background.as_solid().map_or(1, hex);
                    let widths = quad.border_widths;
                    let widths = [widths.top, widths.right, widths.bottom, widths.left];
                    let widths = widths.map(|width| width.as_f32() / scale);
                    let has_border = widths.iter().any(|width| *width > 0.);
                    let border = if has_border {
                        hex(quad.border_color)
                    } else {
                        0
                    };
                    // Nothing to see.
                    if fill & 0xff == 0 && border & 0xff == 0 {
                        return None;
                    }
                    let seen = quad.bounds.intersect(&quad.content_mask.bounds);
                    let (corner, size) = (seen.origin - cage.origin, seen.size);
                    let place = [corner.x, corner.y, size.width, size.height];
                    let place = place.map(|part| (part.as_f32() / scale * 2.).round() / 2.);
                    let round = quad.corner_radii.top_left.as_f32() / scale;
                    // No rounder than it can be.
                    let round = round.min(place[2] / 2.).min(place[3] / 2.);
                    let fill = if fill & 0xff == 0 { 0 } else { fill };
                    let border = if border & 0xff == 0 { 0 } else { border };
                    let widths = if border == 0 { [0.; 4] } else { widths };
                    Some(format!(
                        "{place:?} fill {fill:08x} border {border:08x} {widths:?} round {round:.1}"
                    ))
                })
                .collect();
            quads.sort();
            quads.dedup();
            quads
        });
        painted.expect("the window is open")
    }

    fn compare(&mut self, what: &str, at: usize, painted: [Vec<String>; 2]) {
        let [theirs, ours] = painted;
        if theirs != ours {
            let name = &self.names[at];
            let (theirs, ours) = (theirs.join("\n    "), ours.join("\n    "));
            self.found.push(format!(
                "{name}, {what}\n  the kit's\n    {theirs}\n  ours\n    {ours}"
            ));
        }
    }

    fn at_rest(&mut self, cx: &mut TestAppContext) {
        for at in 0..self.names.len() {
            let painted = [0, 1].map(|side| self.painted(side, at, false, cx));
            assert!(
                !painted[0].is_empty() || self.names[at].contains("bare"),
                "{}",
                self.names[at]
            );
            self.compare("at rest", at, painted);
        }
    }

    fn under_the_pointer(&mut self, cx: &mut TestAppContext) {
        let send = |bench: &Bench, event: PlatformInput, cx: &mut TestAppContext| {
            bench.update(cx, |window, cx| {
                window.dispatch_event(event, cx);
                window.render_frame(cx);
            });
        };
        for at in 0..self.names.len() {
            let mut painted = [const { Vec::new() }; 2];
            for side in [0, 1] {
                let position = self.at(side, at, cx);
                let modifiers = Modifiers::default();
                let moved = |position, pressed_button| {
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        pressed_button,
                        modifiers,
                    })
                };
                send(&self.bench, moved(position, None), cx);
                painted[side].push(self.painted(side, at, false, cx));
                let button = MouseButton::Left;
                let down = MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                };
                send(&self.bench, PlatformInput::MouseDown(down), cx);
                painted[side].push(self.painted(side, at, false, cx));
                let position = point(px(1.), px(1.));
                send(&self.bench, moved(position, Some(button)), cx);
                let up = MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count: 1,
                };
                send(&self.bench, PlatformInput::MouseUp(up), cx);
            }
            let [mut theirs, mut ours] = painted;
            for what in ["pressed", "under the pointer"] {
                let both = [theirs.pop().unwrap(), ours.pop().unwrap()];
                self.compare(what, at, both);
            }
        }
    }

    fn opened(&mut self, cx: &mut TestAppContext) {
        for at in 0..self.names.len() {
            let painted = [0, 1].map(|side| {
                let cage = (SIDES[side], at);
                self.bench.update(cx, |window, cx| {
                    let options = gpui_kit::test::ClickOptions::new();
                    window.click_with_options(
                        cage,
                        options.with_offset(point(px(16.), px(17.))),
                        cx,
                    );
                });
                // Away from its rows, and until it is there in full.
                self.bench.hover("field", cx);
                self.bench.settle(cx);
                let painted = self.painted(side, at, true, cx);
                self.bench.press("escape", cx);
                self.bench.update(cx, |window, cx| window.blur(cx));
                painted
            });
            self.compare("open", at, painted);
        }
    }

    /// Each has one stop for Tab.
    fn with_the_focus(&mut self, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, cx| window.blur(cx));
        for at in 0..self.names.len() {
            let painted = [0, 1].map(|side| {
                self.bench.press("tab", cx);
                self.bench.update(cx, |_, _| {});
                self.painted(side, at, false, cx)
            });
            // The kit forgets the border's colour there.
            if !self.names[at].contains("on true") {
                self.compare("with the focus", at, painted);
            }
        }
    }
}

/// What opens at a click.
fn popups() -> Vec<Pair> {
    let state = |window: &mut Window, cx: &mut App| {
        let state = window.use_keyed_state("state", cx, |window, cx| {
            let items = vec!["One", "Two", "Three"];
            cx.new(|cx| {
                kit::select::SelectState::new(items, Some(kit::IndexPath::new(1)), window, cx)
            })
        });
        state.read(cx).clone()
    };
    let mut pairs = Vec::new();
    for small in [false, true] {
        pairs.push(pair(
            format!("select small {small}"),
            move |window, cx| {
                let select = kit::select::Select::new(&state(window, cx));
                if small { select.small() } else { select }.w(px(120.))
            },
            move |_, _| {
                let entries = ["One", "Two", "Three"].map(|name| Entry::new(name, name));
                let kind = if small { Kind::SMALL } else { Kind::DEFAULT };
                let select = Select::new("s", entries, Some("Two")).kind(kind);
                div().w(px(120.)).child(select.fill())
            },
        ));
    }
    pairs.push(pair(
        "menu",
        |_, _| {
            use gpui_kit::component::menu::DropdownMenu;
            let button = kit::button::Button::new("b").label("Menu");
            button.dropdown_menu(|menu, _, _| {
                let item =
                    |name: &'static str| kit::menu::PopupMenuItem::new(name).on_click(|_, _, _| {});
                let first = item("One").icon(IconName::Copy);
                menu.item(first)
                    .item(item("Two").disabled(true))
                    .separator()
                    .item(item("Three"))
            })
        },
        |_, _| {
            let item = |name| MenuItem::new(name, |_, _| {});
            Menu::new("m", Button::new("b").label("Menu"), move |_| {
                vec![
                    item("One").icon(IconName::Copy).into(),
                    item("Two").off(true).into(),
                    MenuEntry::Line,
                    item("Three").into(),
                ]
            })
        },
    ));
    pairs.push(pair(
        "popover",
        |_, _| {
            let button = kit::button::Button::new("b").label("Open");
            let popover = kit::popover::Popover::new("p").trigger(button);
            popover.content(|_, _, _| div().size(px(50.)).bg(gpui_kit::red()))
        },
        |_, _| {
            let popover = Popover::new("p").trigger(Button::new("b").label("Open"));
            popover.content(|_, _| div().size(px(50.)).bg(gpui_kit::red()))
        },
    ));
    pairs
}

const THEMES: [(ThemeMode, f32, f32); 3] = [
    (ThemeMode::Light, 16., 6.),
    (ThemeMode::Dark, 14., 8.),
    // Square.
    (ThemeMode::Dark, 16., 0.),
];

type Change = fn(kit::button::Button) -> kit::button::Button;

fn buttons(disabled: bool) -> Vec<Pair> {
    let kinds: [(Kind, Change); 7] = [
        (Kind::DEFAULT, |button| button),
        (Kind::PRIMARY, ButtonVariants::primary),
        (Kind::SECONDARY, ButtonVariants::secondary),
        (Kind::DANGER, ButtonVariants::danger),
        (Kind::GHOST, ButtonVariants::ghost),
        (Kind::OUTLINE, |button| button.outline()),
        (Kind::LINK, ButtonVariants::link),
    ];
    let mut pairs = Vec::new();
    for (kind, change) in kinds {
        for (on, small) in [(false, false), (true, false), (false, true)] {
            if kind == Kind::LINK && small {
                continue;
            }
            let theirs = move |_: &mut Window, _: &mut App| {
                use gpui_kit::component::Selectable;
                let button = change(kit::button::Button::new("b").label("Label"));
                let button = button.icon(IconName::Plus).selected(on).disabled(disabled);
                if small { button.small() } else { button }.on_click(|_, _, _| {})
            };
            let ours = move |_: &mut Window, _: &mut App| {
                let button = Button::new("b").label("Label").icon(IconName::Plus);
                let button = button.kind(kind).toggled(on).disabled(disabled);
                let size = if small { Kind::SMALL } else { Kind::DEFAULT };
                button.size(size).on_click(|_, _, _| {})
            };
            let name = format!("bare button {} on {on} small {small}", kind.0);
            // Disabled and on is not told apart here.
            if !(on && disabled) {
                pairs.push(pair(name, theirs, ours));
            }
        }
    }
    for small in [false, true] {
        pairs.push(pair(
            format!("bare icon button small {small}"),
            move |_, _| {
                let button = kit::button::Button::new("b").icon(IconName::Plus).ghost();
                let button = button.disabled(disabled).tooltip("Add");
                if small { button.small() } else { button }
            },
            move |_, _| {
                let size = if small { Kind::SMALL } else { Kind::DEFAULT };
                let button = Button::icon_only("b", IconName::Plus).tooltip("Add");
                button.disabled(disabled).size(size)
            },
        ));
    }
    pairs
}

fn toggles(disabled: bool) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for on in [false, true] {
        pairs.push(pair(
            format!("switch {on}"),
            move |_, _| {
                let switch = kit::switch::Switch::new("s").checked(on).label("Label");
                switch.disabled(disabled).on_click(|_, _, _| {})
            },
            move |_, _| {
                let switch = Switch::new("s", on).label("Label").disabled(disabled);
                switch.on_change(|_, _, _| {})
            },
        ));
        pairs.push(pair(
            format!("checkbox {on}"),
            move |_, _| {
                let check = kit::checkbox::Checkbox::new("c").checked(on).label("Label");
                check.disabled(disabled).on_click(|_, _, _| {})
            },
            move |_, _| {
                let check = Checkbox::new("c", on).label("Label").disabled(disabled);
                check.on_change(|_, _, _| {})
            },
        ));
    }
    pairs
}

fn fields(disabled: bool) -> Vec<Pair> {
    let state = |window: &mut Window, cx: &mut App| {
        let state = window.use_keyed_state("state", cx, |window, cx| {
            cx.new(|cx| InputState::new(window, cx).default_value("Text"))
        });
        state.read(cx).clone()
    };
    let mut pairs = Vec::new();
    for small in [false, true] {
        pairs.push(pair(
            format!("input small {small}"),
            move |window, cx| {
                let input = kit::input::Input::new(&state(window, cx)).disabled(disabled);
                if small { input.small() } else { input }
            },
            move |window, cx| {
                let kind = if small { Kind::SMALL } else { Kind::DEFAULT };
                Input::new(&state(window, cx)).kind(kind).disabled(disabled)
            },
        ));
    }
    pairs
}

fn tags() -> Vec<Pair> {
    let kinds: [(Kind, fn() -> kit::tag::Tag); 5] = [
        (Kind::DEFAULT, kit::tag::Tag::new),
        (Kind::PRIMARY, kit::tag::Tag::primary),
        (Kind::SUCCESS, kit::tag::Tag::success),
        (Kind::WARNING, kit::tag::Tag::warning),
        (Kind::DANGER, kit::tag::Tag::danger),
    ];
    let mut pairs: Vec<Pair> = kinds
        .into_iter()
        .map(|(kind, theirs)| {
            pair(
                format!("tag {}", kind.0),
                move |_, _| theirs().child("Label"),
                move |_, _| Tag::new(kind, "Label"),
            )
        })
        .collect();
    pairs.push(pair(
        "small tag",
        |_, _| kit::tag::Tag::new().small().child("Label"),
        |_, _| Tag::new(Kind::SMALL, "Label"),
    ));
    pairs
}

#[gpui_kit::test]
fn plain_widgets_are_painted_as_the_kits(cx: &mut TestAppContext) {
    let mut found = Vec::new();
    for theme in THEMES {
        for disabled in [false, true] {
            let mut pairs = buttons(disabled);
            pairs.extend(toggles(disabled));
            pairs.extend(fields(disabled));
            let mut compared = Compared::new(pairs, theme, cx);
            compared.at_rest(cx);
            // The colours there don't depend on the corners.
            if theme.2 > 0. {
                compared.under_the_pointer(cx);
            }
            if !disabled {
                compared.with_the_focus(cx);
            }
            found.extend(
                compared
                    .found
                    .into_iter()
                    .map(|line| format!("{theme:?} disabled {disabled}: {line}")),
            );
        }
        let segments = pair(
            "segmented",
            |_, _| {
                let tabs = ["One", "Two"].map(|label| Tab::new().label(label));
                TabBar::new("t")
                    .segmented()
                    .children(tabs)
                    .selected_index(0)
            },
            |_, _| {
                let segments = ["One", "Two"].map(|label| Segment::new(label, label));
                Segmented::new("t", segments, Some("One")).on_change(|_, _, _| {})
            },
        );
        let card = pair(
            "bare card",
            |_, _| {
                GroupBox::new()
                    .title("Title")
                    .child(div().size_4().bg(gpui_kit::red()))
            },
            |_, _| {
                Card::new()
                    .title("Title")
                    .child(div().size_4().bg(gpui_kit::red()))
            },
        );
        let mut pairs = tags();
        pairs.extend([segments, card]);
        let mut compared = Compared::new(pairs, theme, cx);
        compared.at_rest(cx);
        for popup in popups() {
            let mut opened = Compared::new(vec![popup], theme, cx);
            opened.at_rest(cx);
            opened.opened(cx);
            compared.found.extend(opened.found);
        }
        let named = compared.found.into_iter();
        found.extend(named.map(|line| format!("{theme:?}: {line}")));
    }
    assert!(
        found.is_empty(),
        "{} differ\n{}",
        found.len(),
        found.join("\n")
    );
}
