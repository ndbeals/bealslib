//! Scrolling with the middle button, as browsers do on Windows.

use std::time::{Duration, Instant};

use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, Edges, ElementId, Entity, IntoElement, MouseButton, MouseDownEvent, MouseUpEvent,
    ParentElement, Pixels, Point, ScrollHandle, StatefulInteractiveElement, Styled, Subscription,
    Window, anchored, deferred, div, point, px,
};

use crate::style::Drawn;
use crate::{Surface, style};

/// This near to where it began, nothing moves.
const REST: Pixels = px(12.);
/// How much faster it goes for each pixel further away, in pixels per second.
const SPEED: f32 = 8.;
const MARK: Pixels = px(28.);

#[derive(Default)]
struct Memory {
    going: Option<Going>,
}

struct Going {
    /// Where the button went down.
    from: Point<Pixels>,
    last: Instant,
    /// A window can be scrolled without being the active one, but it ends when it stops being that.
    was_active: bool,
    /// Any key ends it.
    _keys: Subscription,
}

/// `area` scrolls up and down with `scroll`, by the wheel and by the middle button: after a click, the further the
/// pointer is from there, the faster, until the next click or key. With the button held down, until it is let go.
///
/// What an area does with the middle button itself, it keeps with `cx.stop_propagation()`.
pub fn with_middle_scroll<E: StatefulInteractiveElement + ParentElement>(
    area: E,
    scroll: &ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) -> E {
    let mut area = area.overflow_y_scroll().track_scroll(scroll);
    let id = area.interactivity().element_id.clone();
    let id = id.unwrap_or_else(|| "area".into());
    let id = ElementId::NamedChild(id.into(), "middle-scroll".into());
    let memory = window.use_keyed_state(id, cx, |_, _| Memory::default());
    let from = memory.read(cx).going.as_ref().map(|going| going.from);

    let (scroll, starts) = (scroll.clone(), memory.clone());
    let (press, press_out) = (ends_at_press(&memory), ends_at_press(&memory));
    let (release, release_out) = (ends_at_release(&memory), ends_at_release(&memory));
    area.on_mouse_down(MouseButton::Middle, move |event, window, cx| {
        if scroll.max_offset().y > px(0.) {
            window.prevent_default();
            cx.stop_propagation();
            start(&starts, &scroll, event.position, window, cx);
        }
    })
    .capture_any_mouse_down(press)
    .on_mouse_down_out(press_out)
    .capture_any_mouse_up(release)
    .on_mouse_up_out(MouseButton::Middle, release_out)
    .children(from.map(|from| mark(from, cx)))
}

fn start(
    memory: &Entity<Memory>,
    scroll: &ScrollHandle,
    from: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let ended = memory.downgrade();
    let keys = cx.intercept_keystrokes(move |event, _, cx| {
        let was_going = ended.update(cx, end).unwrap_or_default();
        // It has done its work: what is around the area stays open.
        if was_going && event.keystroke.key == "escape" {
            cx.stop_propagation();
        }
    });
    let last = cx.background_executor().now();
    memory.update(cx, |memory, cx| {
        memory.going = Some(Going {
            from,
            last,
            was_active: false,
            _keys: keys,
        });
        cx.notify();
    });
    next_step(memory, scroll, window);
}

fn end(memory: &mut Memory, cx: &mut gpui_kit::Context<Memory>) -> bool {
    let was_going = memory.going.take().is_some();
    if was_going {
        cx.notify();
    }
    was_going
}

/// The press that ends it does nothing else.
fn ends_at_press(
    memory: &Entity<Memory>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
    let memory = memory.clone();
    move |_, window, cx| {
        if memory.update(cx, end) {
            window.prevent_default();
            cx.stop_propagation();
        }
    }
}

/// Only if the button was held on the way: a click goes on.
fn ends_at_release(
    memory: &Entity<Memory>,
) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + use<> {
    let memory = memory.clone();
    move |event, _, cx| {
        let from = memory.read(cx).going.as_ref().map(|going| going.from);
        let is_away = from.is_some_and(|from| (event.position.y - from.y).abs() > REST);
        if event.button == MouseButton::Middle && is_away {
            memory.update(cx, end);
        }
    }
}

fn next_step(memory: &Entity<Memory>, scroll: &ScrollHandle, window: &Window) {
    // The memory goes with the area, and then this ends.
    let (memory, scroll) = (memory.downgrade(), scroll.clone());
    window.on_next_frame(move |window, cx| {
        let Some(memory) = memory.upgrade() else {
            return;
        };
        let (now, pointer) = (cx.background_executor().now(), window.mouse_position());
        let is_going = memory.update(cx, |memory, cx| {
            let Some(going) = &mut memory.going else {
                return false;
            };
            let is_active = window.is_window_active();
            if going.was_active && !is_active {
                return !end(memory, cx);
            }
            going.was_active = is_active;
            // Not a leap after a frame that took long.
            let time = (now - going.last).min(Duration::from_millis(100));
            going.last = now;
            let old = scroll.offset();
            let y = old.y - speed(pointer.y - going.from.y) * time.as_secs_f32();
            let y = y.clamp(-scroll.max_offset().y, px(0.));
            if y != old.y {
                scroll.set_offset(point(old.x, y));
                cx.notify();
            }
            true
        });
        if is_going {
            next_step(&memory, &scroll, window);
        }
    });
}

/// Per second, for a pointer that is this far below the start.
fn speed(away: Pixels) -> Pixels {
    let beyond = (away.abs() - REST).max(px(0.));
    beyond * SPEED * away.signum()
}

fn mark(from: Point<Pixels>, cx: &App) -> impl IntoElement + use<> {
    let surface = Surface {
        padding: Edges::default(),
        ..style(cx).popover.surface.clone()
    };
    let mark = div()
        .draw_surface(&surface)
        .size(MARK)
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .child(Icon::new(IconName::ChevronsUpDown).size(px(16.)));
    let corner = from - point(MARK / 2., MARK / 2.);
    let mark = deferred(anchored().position(corner).child(mark)).with_priority(usize::MAX);
    // In a box without a size, where the content starts: the content gets no longer by it.
    div().absolute().size_0().child(mark)
}
