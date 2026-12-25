//! What every control does the same way: how a press moves the focus, that it shows it, and that it fades once. A new control
//! goes into [`controls`].

use std::sync::Arc;

use beals_widgets::{
    Button, Checkbox, ColourPicker, Dimmed, Entry, Input, Kind, NumberField, Rgba8, Segment,
    Segmented, Select, Slider, Style, Switch, Tag, TextArea,
};
use gpui_kit::base::slider::SliderState;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::{Theme, ThemeColor};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyElement, App, AppContext, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Styled, TestAppContext, TestSupportExt, Window, div, px, red,
};

use super::{Bench, hex, open, pcpanel};

/// What those need that keep a state of the kit's.
#[derive(Clone)]
struct States {
    input: Entity<InputState>,
    area: Entity<TextareaState>,
    slider: Entity<SliderState>,
}

/// Whom a press on it gives the focus.
#[derive(Clone, Copy, PartialEq)]
enum Press {
    /// Itself, if the style says so. Else what has it keeps it.
    AsTheStyleSays,
    /// Itself, in any style: the keys type in it or move it then.
    Always,
    /// What it opens, and after that what had it. So the style has no say.
    Opens,
}

struct Control {
    name: &'static str,
    draw: fn(&States, bool) -> AnyElement,
    /// What is pressed, if that isn't the control's whole box.
    part: Option<ElementId>,
    press: Press,
}

fn child(name: &'static str) -> Option<ElementId> {
    Some(ElementId::NamedChild(Arc::new("one".into()), name.into()))
}

fn controls() -> Vec<Control> {
    let control = |name, press, part, draw| Control {
        name,
        draw,
        part,
        press,
    };
    let (says, always, opens) = (Press::AsTheStyleSays, Press::Always, Press::Opens);
    vec![
        control("button", says, None, |_, off| {
            let button = Button::new("one").label("One").disabled(off);
            button.on_click(|_, _, _| {}).into_any_element()
        }),
        control("segment", says, child("Two"), |_, off| {
            let segments = ["One", "Two"].map(|name| Segment::new(name, name));
            let segmented = Segmented::new("one", segments, Some("Two"));
            segmented.disabled(off).into_any_element()
        }),
        control("switch", says, Some("one".into()), |_, off| {
            let switch = Switch::new("one", true).label("One").disabled(off);
            switch.on_change(|_, _, _| {}).into_any_element()
        }),
        control("switch's label", says, child("label"), |_, off| {
            let switch = Switch::new("one", true).label("One").disabled(off);
            switch.on_change(|_, _, _| {}).into_any_element()
        }),
        control("checkbox", says, None, |_, off| {
            let checkbox = Checkbox::new("one", true).disabled(off);
            checkbox.on_change(|_, _, _| {}).into_any_element()
        }),
        control("tag", says, None, |_, off| {
            let tag = Tag::new(Kind::DEFAULT, "One").id("one").disabled(off);
            tag.on_click(|_, _, _| {}).into_any_element()
        }),
        control("tag's x", says, child("remove"), |_, off| {
            let tag = Tag::new(Kind::DEFAULT, "One").id("one").disabled(off);
            tag.on_remove(|_, _| {}).into_any_element()
        }),
        control("input", always, None, |states, off| {
            Input::new(&states.input).disabled(off).into_any_element()
        }),
        control("labelled input", always, None, |states, off| {
            let input = Input::new(&states.input).label("One");
            input.disabled(off).into_any_element()
        }),
        control("number field", always, None, |states, off| {
            let field = NumberField::new(&states.input);
            field.disabled(off).into_any_element()
        }),
        control("text area", always, None, |states, off| {
            TextArea::new(&states.area).disabled(off).into_any_element()
        }),
        control("slider", always, None, |states, off| {
            Slider::new(&states.slider).disabled(off).into_any_element()
        }),
        // Its ring is one of those that a press shows too.
        control("select", always, None, |_, off| {
            let select = Select::new("one", [Entry::new(1, "One")], Some(1));
            select.fill().disabled(off).into_any_element()
        }),
        control("colour picker", opens, None, |_, off| {
            let picker = ColourPicker::new("one", Rgba8::rgb(0, 0, 255));
            picker.disabled(off).into_any_element()
        }),
    ]
}

/// The control in a box "around", also in one more that is dimmed.
fn show(style: Style, control: &Control, off: bool, dims: bool, cx: &mut TestAppContext) -> Bench {
    let states = std::rc::Rc::new(std::cell::RefCell::new(None::<States>));
    let (shown, draw) = (states.clone(), control.draw);
    let build = move || {
        let content = shown.borrow().as_ref().map(|states| draw(states, off));
        let around = div().id("around").test_support().w(px(200.));
        let around = around.flex().flex_col().items_start().children(content);
        match dims {
            true => Dimmed::new(around).into_any_element(),
            false => around.into_any_element(),
        }
    };
    let bench = open(style, build, cx);
    bench.update(cx, |window: &mut Window, cx: &mut App| {
        *states.borrow_mut() = Some(States {
            input: cx.new(|cx| InputState::new(window, cx)),
            area: cx.new(|cx| TextareaState::new(window, cx)),
            slider: cx.new(|_| SliderState::new().default_value(50.)),
        });
        window.refresh();
    });
    bench.settle(cx);
    bench
}

fn light() -> Theme {
    Theme::from(&*ThemeColor::light())
}

#[gpui_kit::test]
fn a_press_gives_the_focus_as_the_style_says(cx: &mut TestAppContext) {
    for control in controls() {
        for moves in [false, true] {
            let mut style = Style::plain(&light());
            style.press_moves_focus = moves;
            let bench = show(style, &control, false, false, cx);
            bench.update(cx, |window, cx| window.focus(&bench.field, cx));
            let part = control.part.clone().unwrap_or_else(|| "around".into());
            let whole = control.part.is_none();
            bench.update(cx, |window, cx| match whole {
                // The controls are at its left.
                true => window.click_at(part, gpui_kit::point(px(8.), px(8.)), cx),
                false => window.click(part, cx),
            });
            if control.press == Press::Opens {
                bench.press("escape", cx);
            }
            let stays = bench.update(cx, |window, _| bench.field.is_focused(window));
            let wanted = match control.press {
                Press::AsTheStyleSays => !moves,
                Press::Always => false,
                Press::Opens => true,
            };
            assert_eq!(stays, wanted, "{}, moves: {moves}", control.name);
        }
    }
}

#[gpui_kit::test]
fn a_control_with_the_focus_shows_it(cx: &mut TestAppContext) {
    for control in controls() {
        for rings in [true, false] {
            let mut theme = light();
            theme.focus_ring = rings;
            theme.colors.ring = red();
            let bench = show(Style::plain(&theme), &control, false, false, cx);
            // Lines in the ring's colour, strong or faint.
            let lines = |cx: &mut TestAppContext| {
                let quads = bench.update(cx, |window, _| window.painted_quads());
                let is_line = |quad: &&gpui_kit::Quad| {
                    let widths = &quad.border_widths;
                    let color = hex(quad.border_color);
                    widths.top.0 > 0. && color >> 8 == hex(red()) >> 8 && color & 0xff != 0
                };
                quads.iter().filter(is_line).count()
            };
            assert_eq!(lines(cx), 0, "{}, rings: {rings}", control.name);
            bench.update(cx, |window, cx| window.focus(&bench.field, cx));
            bench.press("tab", cx);
            bench.settle(cx);
            assert!(lines(cx) > 0, "{}, rings: {rings}", control.name);
        }
    }
}

#[gpui_kit::test]
fn a_disabled_control_fades_once(cx: &mut TestAppContext) {
    for control in controls() {
        // The strongest colour in its box.
        let strength = |off, dims, cx: &mut TestAppContext| {
            let bench = show(pcpanel::style(), &control, off, dims, cx);
            bench.update(cx, |window, _| {
                let bounds = window.find("around").bounds().scale(window.scale_factor());
                let quads = window.painted_quads().into_iter();
                let inside = quads.filter(|quad| bounds.contains(&quad.bounds.center()));
                let alphas = inside.flat_map(|quad| {
                    let border = quad.border_widths.top.0 > 0.;
                    let border = border.then_some(quad.border_color);
                    [quad.background.as_solid(), border]
                });
                alphas.flatten().map(|color| hex(color) & 0xff).max()
            })
        };
        let on = strength(false, false, cx).unwrap_or_default();
        let off = strength(true, false, cx).unwrap_or_default();
        let dimmed = strength(true, true, cx).unwrap_or_default();
        assert!(off < on, "{}: {off} {on}", control.name);
        assert_eq!(dimmed, on, "{}", control.name);
    }
}

#[gpui_kit::test]
fn a_ring_that_is_always_there_comes_with_the_focus_at_a_press(cx: &mut TestAppContext) {
    for control in controls() {
        let name = control.name;
        if !["button", "checkbox", "tag"].contains(&name) {
            continue;
        }
        let mut style = Style::plain(&light());
        assert!(!style.press_moves_focus);
        let mut button = style.button.get(Kind::DEFAULT).clone();
        let mut checkbox = style.checkbox.get(Kind::DEFAULT).clone();
        let mut tag = style.tag.get(Kind::DEFAULT).clone();
        for ring in [
            &mut button.shape.focus,
            &mut checkbox.focus,
            &mut tag.look.shape.focus,
        ] {
            ring.as_mut().expect("it has a ring").always = true;
        }
        style.button = style.button.with(Kind::DEFAULT, button);
        style.checkbox = style.checkbox.with(Kind::DEFAULT, checkbox);
        style.tag = style.tag.with(Kind::DEFAULT, tag);
        let bench = show(style, &control, false, false, cx);
        bench.update(cx, |window, cx| window.focus(&bench.field, cx));
        bench.update(cx, |window, cx| {
            window.click_at("around", gpui_kit::point(px(8.), px(8.)), cx);
        });
        let stays = bench.update(cx, |window, _| bench.field.is_focused(window));
        assert!(!stays, "{name}");
    }
}
