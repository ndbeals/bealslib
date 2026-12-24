//! Colour pickers.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use beals_widgets::{ColourPicker, PendingInput, Rgba8, Style};
use gpui_kit::component::Theme;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    Bounds, ElementId, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, PlatformInput, Point, Role, Styled,
    TestAppContext, div, point, px,
};

use super::{Bench, Log, color, fill, hex, open, pcpanel, tavo};

const RED: Rgba8 = Rgba8::rgb(255, 0, 0);

fn part(name: &'static str) -> ElementId {
    ElementId::NamedChild(Arc::new("pick".into()), name.into())
}

/// A picker whose colour comes back as the test says.
struct Picking {
    bench: Bench,
    /// "~" and the colour while it changes, "=" when it is chosen.
    log: Log,
    value: Rc<Cell<Rgba8>>,
    /// Whether it comes back at once.
    echoes: Rc<Cell<bool>>,
    /// It logs "?" when there is something, and "." when there isn't any more.
    pending: PendingInput,
}

impl Picking {
    fn new(style: Style, alpha: bool, cx: &mut TestAppContext) -> Picking {
        Picking::with(style, alpha, false, cx)
    }

    /// With a [`PendingInput`].
    fn watched(style: Style, cx: &mut TestAppContext) -> Picking {
        Picking::with(style, false, true, cx)
    }

    fn with(style: Style, alpha: bool, watched: bool, cx: &mut TestAppContext) -> Picking {
        let log = Log::default();
        let (value, echoes) = (Rc::new(Cell::new(RED)), Rc::new(Cell::new(true)));
        let told = log.clone();
        let pending = PendingInput::default().on_change(move |is, _| {
            told.borrow_mut().push(if is { "?" } else { "." }.into());
        });
        let build = {
            let (log, value, echoes) = (log.clone(), value.clone(), echoes.clone());
            let pending = pending.clone();
            move || {
                let (changed, picked) = (log.clone(), log.clone());
                let (set, echoes) = (value.clone(), echoes.clone());
                let picker = ColourPicker::new("pick", value.get());
                let picker = match watched {
                    true => picker.pending(&pending),
                    false => picker,
                };
                picker
                    .alpha(alpha)
                    .presets([Rgba8::rgb(0, 0, 255), Rgba8::rgb(0, 255, 0)])
                    .on_change(move |color, window, _| {
                        changed.borrow_mut().push(format!("~{}", color.hex(true)));
                        if echoes.get() {
                            set.set(color);
                            window.refresh();
                        }
                    })
                    .on_pick(move |color, _, _| {
                        picked.borrow_mut().push(format!("={}", color.hex(true)));
                    })
            }
        };
        let bench = open(style, build, cx);
        let picking = Picking {
            bench,
            log,
            value,
            echoes,
            pending,
        };
        picking.click("pick", cx);
        picking
    }

    fn click(&self, id: impl Into<ElementId>, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, cx| window.click(id, cx));
    }

    fn bounds(&self, name: &'static str, cx: &mut TestAppContext) -> Bounds<Pixels> {
        self.bench
            .update(cx, |window, _| window.find(part(name)).bounds())
    }

    /// At these fractions of a part.
    fn at(&self, name: &'static str, x: f32, y: f32, cx: &mut TestAppContext) -> Point<Pixels> {
        let bounds = self.bounds(name, cx);
        bounds.origin + point(bounds.size.width * x, bounds.size.height * y)
    }

    fn send(&self, event: PlatformInput, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
    }

    fn down(&self, position: Point<Pixels>, cx: &mut TestAppContext) {
        let event = MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        };
        self.send(PlatformInput::MouseDown(event), cx);
    }

    fn drag(&self, position: Point<Pixels>, held: bool, cx: &mut TestAppContext) {
        let event = MouseMoveEvent {
            position,
            pressed_button: held.then_some(MouseButton::Left),
            modifiers: Modifiers::default(),
        };
        self.send(PlatformInput::MouseMove(event), cx);
    }

    fn up(&self, position: Point<Pixels>, cx: &mut TestAppContext) {
        let event = MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        };
        self.send(PlatformInput::MouseUp(event), cx);
    }

    fn comes_back(&self, value: Rgba8, cx: &mut TestAppContext) {
        self.value.set(value);
        self.bench.update(cx, |window, _| window.refresh());
    }

    /// What is logged by the time the app goes on.
    fn finish(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.bench.update(cx, |window, cx| {
            self.pending.finish(Some(window), cx);
            self.log.take()
        })
    }

    /// Types it in place of what is in the field.
    fn retyped(&self, text: &str, cx: &mut TestAppContext) {
        self.click(part("hex"), cx);
        self.bench.press("ctrl-a", cx);
        self.typed(text, cx);
    }

    fn hex_text(&self, cx: &mut TestAppContext) -> String {
        self.bench.update(cx, |window, _| {
            let hex = window.find_all_by_role(Role::TextInput);
            hex[0].value().unwrap_or_default().to_owned()
        })
    }

    fn typed(&self, text: &str, cx: &mut TestAppContext) {
        self.bench.update(cx, |window, cx| window.input(text, cx));
    }

    fn picks(&self) -> Vec<String> {
        let log = self.log.take();
        log.into_iter()
            .filter(|line| line.starts_with('='))
            .collect()
    }

    /// The colour that the picker shows, on its trigger.
    fn shown(&self, cx: &mut TestAppContext) -> gpui_kit::Background {
        self.bench.quad("pick", cx).background
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        self.bench
            .update(cx, |window, _| window.try_find(part("panel")).is_some())
    }
}

fn plain() -> Style {
    Style::plain(&Theme::default())
}

#[gpui_kit::test]
fn both_apps_pickers(cx: &mut TestAppContext) {
    // The trigger, the panel's width, the square's and a strip's height, a preset's height.
    let looks = [
        (tavo::style(), 20., 322., [140., 11., 20.]),
        (pcpanel::style(), 30., 280., [108., 11., 18.]),
    ];
    for (style, side, width, heights) in looks {
        let picking = Picking::new(style, true, cx);
        assert_eq!(picking.bench.size("pick", cx), (side, side));
        assert_eq!(picking.bench.size(part("panel"), cx).0, width);
        let names = ["square", "hue", "preset-0000FF"];
        let sizes = names.map(|name| picking.bench.size(part(name), cx).1);
        assert_eq!(sizes, heights);
        assert_eq!(picking.bench.size(part("alpha"), cx).1, 11.);
        let preset = picking.bounds("preset-0000FF", cx);
        let quads = picking.bench.painted(preset, cx);
        // PCPanel-rs's square has its colours under the border too, tavo's inside a clear one.
        let square = picking.bounds("square", cx);
        let under = picking.bench.painted(square, cx);
        let has_colours = |quad: &gpui_kit::Quad| quad.background.as_solid().is_none();
        assert_eq!(under.iter().any(has_colours), width == 280.);
        let blue = color(0x0000ffff).into();
        assert!(quads.iter().any(|quad| quad.background == blue));
    }
}

#[gpui_kit::test]
fn a_labelled_picker_fills_its_row(cx: &mut TestAppContext) {
    let build = || {
        let picker = |id| ColourPicker::new(id, RED).label("Background");
        div()
            .w(px(200.))
            .child(picker("pick"))
            .child(picker("off").disabled(true))
    };
    let bench = open(pcpanel::style(), build, cx);
    assert_eq!(bench.size("pick", cx).0, 200.);
    let is_open = |cx: &mut TestAppContext| {
        bench.update(cx, |window, _| window.try_find(part("panel")).is_some())
    };
    bench.update(cx, |window, cx| window.click("off", cx));
    let off = ElementId::NamedChild(Arc::new("off".into()), "panel".into());
    assert!(bench.update(cx, |window, _| window.try_find(off).is_none()));
    bench.update(cx, |window, cx| window.click("pick", cx));
    assert!(is_open(cx));
}

#[gpui_kit::test]
fn a_drag_goes_on_outside_and_is_chosen_at_its_end(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), false, cx);
    let (left, below) = (
        picking.at("square", 0.5, 0.1, cx),
        picking.at("square", -3., 9., cx),
    );
    picking.down(left, cx);
    assert_eq!(picking.log.borrow().len(), 1);
    // Far outside: black.
    picking.drag(below, true, cx);
    assert_eq!(picking.shown(cx), color(0x000000ff).into());
    // Back: the hue is still red.
    picking.drag(picking.at("square", 2., -1., cx), true, cx);
    assert_eq!(picking.shown(cx), color(0xff0000ff).into());
    assert!(
        picking
            .log
            .borrow()
            .iter()
            .all(|line| line.starts_with('~'))
    );
    picking.up(below, cx);
    assert_eq!(picking.picks(), ["=FF0000FF"]);
    // Over.
    picking.drag(left, false, cx);
    assert!(picking.log.borrow().is_empty());
}

#[gpui_kit::test]
fn a_colour_that_comes_back_late_does_not_pull(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), false, cx);
    picking.echoes.set(false);
    let green = color(0x00ff00ff).into();
    picking.down(picking.at("hue", 0.5, 0.5, cx), cx);
    let first = Rgba8::parse_hex(&picking.log.take()[0][1..]).unwrap();
    picking.click(part("preset-00FF00"), cx);
    assert_eq!(picking.shown(cx), green);
    // The one before the last.
    picking.comes_back(first, cx);
    assert_eq!(picking.shown(cx), green);
    picking.comes_back(Rgba8::rgb(0, 255, 0), cx);
    assert_eq!(picking.shown(cx), green);
    // An undo, after it.
    picking.comes_back(RED, cx);
    assert_eq!(picking.shown(cx), color(0xff0000ff).into());
}

#[gpui_kit::test]
fn a_drag_ends_without_its_release(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), false, cx);
    picking.down(picking.at("hue", 0.5, 0.5, cx), cx);
    assert!(picking.picks().is_empty());
    // By closing the panel.
    picking.bench.press("escape", cx);
    assert!(!picking.is_open(cx));
    assert_eq!(picking.picks().len(), 1);
    // By a release outside the window.
    picking.click("pick", cx);
    let at = picking.at("hue", 0.8, 0.5, cx);
    picking.down(at, cx);
    picking.drag(at, false, cx);
    assert_eq!(picking.picks().len(), 1);
    // By losing the focus, as when going to another window.
    picking.down(picking.at("hue", 0.2, 0.5, cx), cx);
    assert!(picking.picks().is_empty());
    picking.bench.update(cx, |window, cx| window.blur(cx));
    assert_eq!(picking.picks().len(), 1);
}

#[gpui_kit::test]
fn the_hex_field_is_tavos_and_types_from_its_edge(cx: &mut TestAppContext) {
    let picking = Picking::new(tavo::style(), false, cx);
    let bounds = picking.bounds("hex", cx);
    assert_eq!(bounds.size.height, px(28.));
    // On the padding, at the end of the text.
    picking.down(picking.at("hex", 0.97, 0.05, cx), cx);
    let quads = picking.bench.painted(bounds, cx);
    assert!(
        quads
            .iter()
            .any(|quad| Some(quad.background) == fill(0x1a1b26ff))
    );
    // The ring of 3 around it, with the accent on the border.
    let ring = Bounds::from_corners(
        bounds.origin - point(px(3.), px(3.)),
        bounds.bottom_right() + point(px(3.), px(3.)),
    );
    let quads = picking.bench.painted(ring, cx);
    assert!(
        quads
            .iter()
            .any(|quad| hex(quad.border_color) == 0x7aa2f780)
    );
    picking.bench.press("ctrl-a", cx);
    picking.typed("00ff00", cx);
    assert_eq!(*picking.log.borrow(), ["~00FF00FF"]);
}

#[gpui_kit::test]
fn typed_colours(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), false, cx);
    let hex = |cx: &mut TestAppContext| {
        picking.click(part("hex"), cx);
        picking.bench.press("ctrl-a", cx);
    };
    // In full it is shown at once, and chosen by Enter.
    hex(cx);
    picking.typed("00ff0", cx);
    assert!(picking.log.borrow().is_empty());
    picking.typed("0", cx);
    assert_eq!(*picking.log.borrow(), ["~00FF00FF"]);
    picking.bench.press("enter", cx);
    assert_eq!(picking.log.take(), ["~00FF00FF", "=00FF00FF"]);
    // A short one only when the field is left: it may be half of one.
    for (leave, short, full) in [
        ("shift-tab", "ff6", "FFFF66FF"),
        ("escape", "#f60", "FF6600FF"),
    ] {
        hex(cx);
        picking.typed(short, cx);
        assert!(picking.log.borrow().is_empty(), "{leave}");
        picking.bench.press(leave, cx);
        let log = [format!("~{full}"), format!("={full}")];
        assert_eq!(picking.log.take(), log, "{leave}");
    }
    picking.click("pick", cx);
    hex(cx);
    picking.typed("#00f", cx);
    // What comes in meanwhile doesn't touch the text.
    picking.comes_back(RED, cx);
    assert!(picking.log.borrow().is_empty());
    picking.bench.press("enter", cx);
    assert_eq!(picking.log.take(), ["~0000FFFF", "=0000FFFF"]);
    // No colour.
    hex(cx);
    picking.typed("12345", cx);
    picking.bench.press("enter", cx);
    assert!(picking.log.borrow().is_empty());
    assert_eq!(picking.shown(cx), color(0x0000ffff).into());
}

#[gpui_kit::test]
fn the_arrow_keys(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), true, cx);
    let hue_of = |line: &str| beals_widgets::Hsv::of(Rgba8::parse_hex(&line[1..]).unwrap()).h;
    let press = |keys: &str, cx: &mut TestAppContext| {
        for key in keys.split(' ') {
            picking.bench.press(key, cx);
        }
        picking.log.take()
    };
    // From the panel to the square, then to the strips.
    press("tab", cx);
    let log = press("left", cx);
    assert_eq!(log, ["~FF0303FF", "=FF0303FF"]);
    let log = press("shift-down", cx);
    assert_eq!(log, ["~E60202FF", "=E60202FF"]);
    let log = press("tab right", cx);
    assert!((hue_of(&log[0]) - 1.).abs() < 0.5, "{log:?}");
    let log = press("shift-up", cx);
    assert!((hue_of(&log[1]) - 11.).abs() < 0.5, "{log:?}");
    let log = press("tab shift-left", cx);
    assert!(log[1].ends_with("E6"), "{log:?}");
}

#[gpui_kit::test]
fn an_app_hears_of_the_panel(cx: &mut TestAppContext) {
    let (log, off) = (Log::default(), Rc::new(Cell::new(false)));
    let build = {
        let (log, off) = (log.clone(), off.clone());
        move || {
            let (picked, opened) = (log.clone(), log.clone());
            ColourPicker::new("pick", RED)
                .disabled(off.get())
                .on_pick(move |_, _, _| picked.borrow_mut().push("picked".into()))
                .on_open_change(move |open, _, _| opened.borrow_mut().push(open.to_string()))
        }
    };
    let bench = open(plain(), build, cx);
    let click = |id: ElementId, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| window.click(id, cx));
    };
    click("pick".into(), cx);
    click(part("hex"), cx);
    bench.press("ctrl-a", cx);
    bench.update(cx, |window, cx| window.input("00ff00", cx));
    bench.press("escape", cx);
    assert_eq!(log.take(), ["true", "picked", "false"]);
    // Disabled while it is open, it closes and stays closed.
    click("pick".into(), cx);
    for disabled in [true, false] {
        off.set(disabled);
        bench.update(cx, |window, _| window.refresh());
        assert!(bench.update(cx, |window, _| window.try_find(part("panel")).is_none()));
    }
    assert_eq!(log.take(), ["true", "false"]);
}

#[gpui_kit::test]
fn a_preset_replaces_what_was_being_typed(cx: &mut TestAppContext) {
    for typed in ["00ff00", "0f0"] {
        let picking = Picking::new(plain(), false, cx);
        picking.retyped(typed, cx);
        // A frame comes between the press and the release, which would tell the field that it lost the focus.
        let at = picking.at("preset-0000FF", 0.5, 0.5, cx);
        picking.down(at, cx);
        picking.up(at, cx);
        assert_eq!(picking.picks(), ["=0000FFFF"], "{typed}");
    }
}

#[gpui_kit::test]
fn black_keeps_its_hue_until_the_next_time(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), false, cx);
    let at = picking.at("hue", 0.5, 0.5, cx);
    picking.down(at, cx);
    picking.up(at, cx);
    let (low, high) = (
        picking.at("square", 1., 2., cx),
        picking.at("square", 2., -1., cx),
    );
    let inside = picking.at("square", 0.5, 0.5, cx);
    picking.down(inside, cx);
    picking.drag(low, true, cx);
    picking.up(low, cx);
    assert_eq!(picking.shown(cx), color(0x000000ff).into());
    picking.bench.press("escape", cx);
    picking.click("pick", cx);
    picking.down(inside, cx);
    picking.drag(high, true, cx);
    picking.up(high, cx);
    // Cyan, not red.
    assert_eq!(picking.value.get().r, 0);
}

#[gpui_kit::test]
fn a_preset_shows_that_it_has_the_focus(cx: &mut TestAppContext) {
    let picking = Picking::new(tavo::style(), false, cx);
    picking.click(part("hex"), cx);
    let ring = |cx: &mut TestAppContext| {
        let bounds = picking.bounds("preset-0000FF", cx);
        !picking.bench.painted(bounds.dilate(px(3.)), cx).is_empty()
    };
    assert!(!ring(cx));
    picking.bench.press("tab", cx);
    assert!(ring(cx));
}

/// A picker of green that an app stops drawing, or whose window it closes.
fn left_while(
    act: impl Fn(&Bench, &mut TestAppContext),
    closes: bool,
    cx: &mut TestAppContext,
) -> Vec<String> {
    let (log, gone) = (Log::default(), Rc::new(Cell::new(false)));
    let build = {
        let (log, gone) = (log.clone(), gone.clone());
        move || {
            let (picked, last) = (log.clone(), log.clone());
            let picker = ColourPicker::new("pick", RED)
                .on_pick(move |color, _, _| picked.borrow_mut().push(color.hex(false)))
                .on_pick_at_close(move |color, _| last.borrow_mut().push(color.hex(false)));
            div().children((!gone.get()).then_some(picker))
        }
    };
    let bench = open(plain(), build, cx);
    bench.update(cx, |window, cx| window.click("pick", cx));
    act(&bench, cx);
    assert!(log.borrow().is_empty());
    match closes {
        true => bench.update(cx, |window, _| window.remove_window()),
        false => {
            gone.set(true);
            bench.update(cx, |window, _| window.refresh());
            bench.update(cx, |_, _| {});
        }
    }
    cx.run_until_parked();
    log.take()
}

#[gpui_kit::test]
fn a_colour_is_not_lost_with_its_picker(cx: &mut TestAppContext) {
    let typed = |text: &'static str| {
        move |bench: &Bench, cx: &mut TestAppContext| {
            bench.update(cx, |window, cx| window.click(part("hex"), cx));
            bench.press("ctrl-a", cx);
            bench.update(cx, |window, cx| window.input(text, cx));
        }
    };
    let dragged = |bench: &Bench, cx: &mut TestAppContext| {
        bench.update(cx, |window, cx| {
            let event = MouseDownEvent {
                button: MouseButton::Left,
                position: window.find(part("hue")).bounds().center(),
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(PlatformInput::MouseDown(event), cx);
        });
    };
    for closes in [false, true] {
        assert_eq!(
            left_while(typed("00ff00"), closes, cx),
            ["00FF00"],
            "{closes}"
        );
        assert_eq!(left_while(typed("0f0"), closes, cx), ["00FF00"], "{closes}");
        assert_eq!(left_while(dragged, closes, cx).len(), 1, "{closes}");
        assert!(left_while(typed("12345"), closes, cx).is_empty());
        assert!(left_while(|_, _| {}, closes, cx).is_empty());
    }
}

#[gpui_kit::test]
fn an_app_can_give_back_another_colour(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), false, cx);
    picking.echoes.set(false);
    picking.click(part("preset-00FF00"), cx);
    // As one that allows only some.
    picking.comes_back(Rgba8::rgb(0, 254, 0), cx);
    assert_eq!(picking.shown(cx), color(0x00fe00ff).into());
}

#[gpui_kit::test]
fn a_colour_that_is_not_set(cx: &mut TestAppContext) {
    for style in [tavo::style(), pcpanel::style(), plain()] {
        let (log, value) = (Log::default(), Rc::new(Cell::new(None)));
        let build = {
            let (log, value) = (log.clone(), value.clone());
            move || {
                let (changed, picked, set) = (log.clone(), log.clone(), value.clone());
                ColourPicker::new("pick", value.get())
                    .on_change(move |color, window, _| {
                        changed.borrow_mut().push(format!("~{}", color.hex(false)));
                        set.set(Some(color));
                        window.refresh();
                    })
                    .on_pick(move |color, _, _| {
                        picked.borrow_mut().push(format!("={}", color.hex(false)));
                    })
            }
        };
        let bench = open(style, build, cx);
        let looks = |cx: &mut TestAppContext| {
            let fill = bench.boxed("pick", cx).0;
            let name = bench.update(cx, |window, _| {
                window.find("pick").label().map(str::to_owned)
            });
            (fill, name.unwrap())
        };
        assert_eq!(looks(cx), (0, "Colour not set".into()));
        bench.update(cx, |window, cx| window.click("pick", cx));
        // Opening it sets nothing.
        assert_eq!(looks(cx), (0, "Colour not set".into()));
        bench.press("escape", cx);
        assert!(log.borrow().is_empty());
        // The colour that the panel starts with can be chosen too.
        bench.update(cx, |window, cx| window.click("pick", cx));
        bench.update(cx, |window, cx| window.click(part("hex"), cx));
        // The field is empty.
        bench.update(cx, |window, cx| window.input("000000", cx));
        bench.press("enter", cx);
        assert_eq!(log.take(), ["~000000", "=000000"]);
        assert_eq!(looks(cx), (0x0000_00ff, "Colour #000000".into()));
        // Taken away again while it is open.
        value.set(None);
        bench.update(cx, |window, _| window.refresh());
        assert_eq!(looks(cx), (0, "Colour not set".into()));
        // A press alone puts the colour in the field.
        bench.update(cx, |window, cx| {
            let square = window.find(part("square")).bounds();
            window.pointer_down(square.center(), MouseButton::Left, cx);
        });
        bench.update(cx, |window, _| {
            let hex = window.find_all_by_role(Role::TextInput);
            assert!(!hex[0].value().unwrap_or_default().is_empty());
        });
    }
}

#[gpui_kit::test]
fn tavos_picker_takes_no_short_colour(cx: &mut TestAppContext) {
    for (style, takes) in [(tavo::style(), false), (pcpanel::style(), true)] {
        for leave in ["enter", "shift-tab", "escape"] {
            let picking = Picking::new(style.clone(), false, cx);
            picking.retyped("0f0", cx);
            picking.bench.press(leave, cx);
            assert_eq!(picking.picks().len(), usize::from(takes), "{leave}");
        }
    }
}

#[gpui_kit::test]
fn a_colour_picked_as_the_window_closes(cx: &mut TestAppContext) {
    let log = Log::default();
    let to = log.clone();
    let build = move || {
        let (picked, last) = (to.clone(), to.clone());
        ColourPicker::new("pick", RED)
            .presets([Rgba8::rgb(0, 255, 0)])
            .on_pick(move |color, _, _| picked.borrow_mut().push(color.hex(false)))
            .on_pick_at_close(move |color, _| last.borrow_mut().push(color.hex(false)))
    };
    let bench = open(plain(), build, cx);
    bench.update(cx, |window, cx| window.click("pick", cx));
    bench.update(cx, |window, cx| {
        window.click(part("preset-00FF00"), cx);
        window.remove_window();
    });
    assert_eq!(log.take(), ["00FF00"]);
}

#[gpui_kit::test]
fn the_keys_and_the_pointer_end_only_their_own(cx: &mut TestAppContext) {
    let picking = Picking::new(plain(), false, cx);
    let key = |is_down: bool, cx: &mut TestAppContext| {
        let keystroke = Keystroke::parse("right").unwrap();
        picking.send(
            match is_down {
                true => PlatformInput::KeyDown(KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                }),
                false => PlatformInput::KeyUp(KeyUpEvent { keystroke }),
            },
            cx,
        );
    };
    let at = picking.at("hue", 0.5, 0.5, cx);
    picking.down(at, cx);
    key(false, cx);
    assert!(picking.picks().is_empty());
    picking.up(at, cx);
    assert_eq!(picking.picks().len(), 1);
    key(true, cx);
    picking.up(at, cx);
    assert!(picking.picks().is_empty());
    key(false, cx);
    assert_eq!(picking.picks().len(), 1);
}

#[gpui_kit::test]
fn a_typed_colour_is_given_when_the_app_asks(cx: &mut TestAppContext) {
    let picking = Picking::watched(plain(), cx);
    picking.retyped("00ff00", cx);
    assert_eq!(picking.log.take(), ["?", "~00FF00FF"]);
    assert_eq!(picking.finish(cx), ["=00FF00FF", "."]);
    // Once.
    assert!(picking.finish(cx).is_empty());
    picking.bench.press("enter", cx);
    picking.bench.press("escape", cx);
    assert!(picking.log.take().is_empty());
}

#[gpui_kit::test]
fn a_short_colour_is_given_when_the_app_asks(cx: &mut TestAppContext) {
    let picking = Picking::watched(plain(), cx);
    picking.retyped("#0f0", cx);
    assert_eq!(picking.log.take(), ["?"]);
    assert_eq!(picking.finish(cx), ["~00FF00FF", "=00FF00FF", "."]);
    // The panel is still open, with the colour in full.
    assert_eq!(picking.hex_text(cx), "#00FF00");
    // No colour: the field has the last one again.
    picking.retyped("12345", cx);
    assert_eq!(picking.log.take(), ["?"]);
    assert_eq!(picking.finish(cx), ["."]);
    assert_eq!(picking.hex_text(cx), "#00FF00");
    // As at Enter, where a look takes no short ones.
    let picking = Picking::watched(tavo::style(), cx);
    picking.retyped("0f0", cx);
    picking.log.take();
    assert_eq!(picking.finish(cx), ["."]);
}

#[gpui_kit::test]
fn nothing_is_left_to_ask_for_once_a_colour_is_picked(cx: &mut TestAppContext) {
    let picking = Picking::watched(plain(), cx);
    picking.retyped("0f0", cx);
    picking.bench.press("enter", cx);
    assert_eq!(picking.log.take(), ["?", "~00FF00FF", "=00FF00FF", "."]);
    // A preset in place of what is typed.
    picking.retyped("12345", cx);
    picking.click(part("preset-0000FF"), cx);
    let log = picking.log.take();
    assert_eq!(log.first().map(String::as_str), Some("?"));
    assert_eq!(log.last().map(String::as_str), Some("."));
    assert!(picking.finish(cx).is_empty());
}

/// A drag ends then: its release never comes.
#[gpui_kit::test]
fn another_window_in_front_ends_a_drag_and_not_typing(cx: &mut TestAppContext) {
    for typed in ["00ff00", "0f0"] {
        let picking = Picking::watched(plain(), cx);
        picking.retyped(typed, cx);
        picking.bench.switch_away(cx);
        assert!(picking.is_open(cx), "{typed}");
        let log = picking.log.take();
        assert!(!log.iter().any(|line| line == "."), "{typed}: {log:?}");
        assert!(
            !log.iter().any(|line| line.starts_with('=')),
            "{typed}: {log:?}"
        );
        picking.bench.press("shift-tab", cx);
        assert_eq!(picking.picks(), ["=00FF00FF"], "{typed}");
    }
    let picking = Picking::watched(plain(), cx);
    picking.down(picking.at("hue", 0.5, 0.5, cx), cx);
    picking.bench.switch_away(cx);
    let log = picking.log.take();
    assert_eq!(log.last().map(String::as_str), Some("."), "{log:?}");
    assert_eq!(log.iter().filter(|line| line.starts_with('=')).count(), 1);
}

#[gpui_kit::test]
fn a_held_drag_is_given_and_goes_on(cx: &mut TestAppContext) {
    let picking = Picking::watched(plain(), cx);
    let at = |x: f32, cx: &mut TestAppContext| picking.at("hue", x, 0.5, cx);
    let (first, second, third) = (at(0.5, cx), at(0.25, cx), at(0.75, cx));
    picking.down(first, cx);
    assert_eq!(picking.log.take()[0], "?");
    let given = picking.finish(cx);
    assert_eq!((given.len(), &*given[1]), (2, "."), "{given:?}");
    assert!(given[0].starts_with('='));
    // Asked again before it moves.
    assert!(picking.finish(cx).is_empty());
    picking.drag(second, true, cx);
    let log = picking.log.take();
    assert!(log.contains(&"?".to_owned()) && log.iter().any(|line| line.starts_with('~')));
    picking.up(second, cx);
    let log = picking.log.take();
    assert_eq!((log.len(), &*log[1]), (2, "."), "{log:?}");
    assert_ne!(log[0], given[0]);
    // Let go where it was given: nothing more, and the drag is over.
    picking.down(first, cx);
    picking.finish(cx);
    picking.up(first, cx);
    picking.drag(third, true, cx);
    assert!(picking.log.take().is_empty());
}

#[gpui_kit::test]
fn a_colour_that_is_given_up_is_the_apps_again(cx: &mut TestAppContext) {
    // Half a colour, a short one, and a whole one that the app didn't pass back.
    for typed in ["12345", "0f0", "00ff00"] {
        let picking = Picking::watched(plain(), cx);
        picking.echoes.set(false);
        picking.retyped(typed, cx);
        picking.log.take();
        picking
            .bench
            .update(cx, |_, cx| picking.pending.give_up(cx));
        assert_eq!(picking.log.take(), ["."], "{typed}");
        assert_eq!(picking.hex_text(cx), "#FF0000", "{typed}");
        assert_eq!(picking.shown(cx), color(0xff0000ff).into(), "{typed}");
        picking.bench.press("enter", cx);
        picking.bench.press("escape", cx);
        picking.bench.update(cx, |window, _| window.remove_window());
        cx.run_until_parked();
        assert!(picking.log.take().is_empty(), "{typed}");
    }
    // A drag ends with it.
    let picking = Picking::watched(plain(), cx);
    picking.echoes.set(false);
    let (at, on) = (
        picking.at("hue", 0.5, 0.5, cx),
        picking.at("hue", 0.25, 0.5, cx),
    );
    picking.down(at, cx);
    picking.log.take();
    picking
        .bench
        .update(cx, |_, cx| picking.pending.give_up(cx));
    picking.drag(on, true, cx);
    picking.up(on, cx);
    assert_eq!(picking.log.take(), ["."]);
    assert_eq!(picking.shown(cx), color(0xff0000ff).into());
}

#[gpui_kit::test]
fn a_closed_panel_or_window_holds_no_colour(cx: &mut TestAppContext) {
    let picking = Picking::watched(plain(), cx);
    picking.retyped("00ff00", cx);
    picking.log.take();
    picking.bench.press("escape", cx);
    assert_eq!(picking.log.take(), ["=00FF00FF", "."]);
    picking.click("pick", cx);
    picking.retyped("0000ff", cx);
    picking.log.take();
    picking.bench.update(cx, |window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(picking.log.take(), ["."]);
}

/// Where an app can save for the last time. The window's widgets are still there then.
#[gpui_kit::test]
fn a_colour_is_given_once_to_an_app_that_asks_as_the_window_closes(cx: &mut TestAppContext) {
    for typed in ["00ff00", "0f0"] {
        let (log, given, pending) = (Log::default(), Log::default(), PendingInput::default());
        let build = {
            let (log, pending) = (log.clone(), pending.clone());
            move || {
                let last = log.clone();
                ColourPicker::new("pick", RED)
                    .pending(&pending)
                    .on_pick_at_close(move |color, _| last.borrow_mut().push(color.hex(false)))
            }
        };
        let bench = open(plain(), build, cx);
        bench.update(cx, |window, cx| window.click("pick", cx));
        bench.update(cx, |window, cx| window.click(part("hex"), cx));
        bench.press("ctrl-a", cx);
        bench.update(cx, |window, cx| window.input(typed, cx));
        let (from, to) = (log.clone(), given.clone());
        cx.update(|cx| {
            let closed = cx.on_window_closed(move |cx, _| {
                pending.finish(None, cx);
                to.borrow_mut().append(&mut from.borrow_mut());
            });
            closed.detach();
        });
        bench.update(cx, |window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(given.take(), ["00FF00"], "{typed}");
        assert!(log.take().is_empty(), "{typed}");
    }
}
