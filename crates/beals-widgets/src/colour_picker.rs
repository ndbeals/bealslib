//! A swatch that opens a panel to choose any colour.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::accesskit::ActionData;
use gpui_kit::base::{Button as Base, Selectable, TestSupportExt};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AccessibleAction, App, AppContext, Bounds, BoxShadow, Context, DispatchPhase, Div, ElementId,
    Entity, FocusHandle, Focusable, HitboxBehavior, Hsla, InteractiveElement, IntoElement,
    Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Point, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Window, black, canvas, div, fill, linear_color_stop, linear_gradient, point, px,
    relative, size, transparent_black, white,
};

use crate::dimmed::is_dimmed;
use crate::pending::{HasPending, Link, connect};
use crate::popover::tell_later;
use crate::style::{Drawn, focus_ring};
use crate::{
    Face, FocusRing, Hsv, Look, PendingInput, Popover, Rgba8, Side, State, Surface, TextLook, style,
};

type Handler = Rc<dyn Fn(Rgba8, &mut Window, &mut App)>;
type PickAtClose = Rc<dyn Fn(Rgba8, &mut App)>;
type OnOpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type Change = Rc<dyn Fn(&mut ColourLook)>;

const BLACK: Rgba8 = Rgba8::rgb(0, 0, 0);

/// The round cursor of the square.
const CURSOR: f32 = 13.;
/// The cursor of a strip.
const BAR: (f32, f32) = (5., 15.);
/// A square of what shows through a clear colour.
const CELL: f32 = 4.;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColourLook {
    /// The trigger. Its fill is the colour.
    pub swatch: Look,
    /// The trigger with a label, and the swatch at its end.
    pub row: Look,
    pub row_swatch: Look,
    pub panel: Surface,
    /// Between the trigger and the panel.
    pub gap: Pixels,
    /// Of the panel, with its padding and border.
    pub width: Pixels,
    /// Of the column with the text fields and presets.
    pub fields_width: Pixels,
    pub column_gap: Pixels,
    /// In the column with the square and the strips.
    pub parts_gap: Pixels,
    pub fields_gap: Pixels,
    /// The square of saturation and brightness.
    pub square: Look,
    /// Those of the hue and the opacity.
    pub strip: Look,
    /// The border of the square and the strips while the keyboard has the focus on them.
    pub focus: Hsla,
    /// The hue strip's colours, at equal distances. The first and the last are the same red.
    pub hues: Vec<Hsla>,
    /// The two colours behind the opacity strip.
    pub checks: [Hsla; 2],
    /// Filled with the colour. Without a height it takes what room there is.
    pub preview: Look,
    /// It has the selected face while it has the focus.
    pub hex: Look,
    /// Of a `#` before the field. Else it is in the text.
    pub hex_sign: Option<TextLook>,
    /// Whether a short one, such as "f80", is taken too, at Enter or when the field is left.
    pub short_hex: bool,
    /// The red, green and blue.
    pub channel: Look,
    pub channel_gap: Pixels,
    pub preset: Look,
    pub preset_columns: u16,
    pub preset_gap: Pixels,
}

/// What the pointer, the keys or typed text change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Square,
    Hue,
    Alpha,
    Hex,
}

/// The colour in the open panel. It is kept as HSV, so a drag through grey or black keeps the hue.
#[derive(Clone, Debug, PartialEq)]
struct Edit {
    hsv: Hsv,
    alpha: f32,
    with_alpha: bool,
    /// The value taken in or given out last.
    /// `None` for one that isn't set, which is shown as black in the panel.
    last: Option<Rgba8>,
    /// The value before and those given out since, until the last comes back in. The others are late then.
    awaited: Vec<Option<Rgba8>>,
    /// What runs now.
    part: Option<Part>,
    /// A drag that ended for the app only: the button is still down, and the next move goes on with it.
    paused: Option<Part>,
    by_pointer: bool,
    /// Whether the running one gave out a colour.
    changed: bool,
}

impl Edit {
    fn new(value: impl Into<Option<Rgba8>>, with_alpha: bool) -> Self {
        let value = value.into();
        let color = value.unwrap_or(BLACK);
        Edit {
            hsv: Hsv::of(color),
            alpha: f32::from(color.a) / 255.,
            with_alpha,
            last: value,
            awaited: Vec::new(),
            part: None,
            paused: None,
            by_pointer: false,
            changed: false,
        }
    }

    fn color(&self) -> Rgba8 {
        let alpha = match self.with_alpha {
            true => (self.alpha * 255.).round() as u8,
            false => 255,
        };
        self.hsv.rgba(alpha)
    }

    /// Follows the caller's value, also an old one if what was here is `given_up`. Whether that changed the colour.
    fn take_in(&mut self, value: impl Into<Option<Rgba8>>, given_up: bool) -> bool {
        let value = value.into();
        if self.awaited.last() == Some(&value) {
            self.awaited.clear();
        }
        let is_known = self.last == value || self.awaited.contains(&value);
        if self.part.is_some() || (is_known && !given_up) {
            return false;
        }
        // Else another one, which the app made of it.
        self.awaited.clear();
        self.set(value.unwrap_or(BLACK));
        self.last = value;
        true
    }

    fn set(&mut self, value: Rgba8) {
        self.hsv = self.hsv.moved_to(value);
        self.alpha = f32::from(value.a) / 255.;
    }

    fn start(&mut self, part: Part, by_pointer: bool) {
        if self.part != Some(part) {
            (self.part, self.changed) = (Some(part), false);
        }
        (self.by_pointer, self.paused) = (by_pointer, None);
    }

    /// Whether `part` is what runs, or would with the next move.
    fn runs(&self, part: Part) -> bool {
        self.part.or(self.paused) == Some(part)
    }

    /// Where the cursor of `part` is, as fractions of its width and height.
    fn place(&self, part: Part) -> (f32, f32) {
        match part {
            Part::Square => (self.hsv.s, 1. - self.hsv.v),
            Part::Hue => (self.hsv.h / 360., 0.),
            Part::Alpha | Part::Hex => (self.alpha, 0.),
        }
    }

    fn move_to(&mut self, part: Part, (x, y): (f32, f32)) {
        let (x, y) = (x.clamp(0., 1.), y.clamp(0., 1.));
        match part {
            Part::Square => (self.hsv.s, self.hsv.v) = (x, 1. - y),
            Part::Hue => self.hsv.h = x * 360.,
            Part::Alpha => self.alpha = x,
            Part::Hex => {}
        }
    }

    /// The colour to give out, if it is a new one.
    fn give_out(&mut self) -> Option<Rgba8> {
        let color = self.color();
        if self.last == Some(color) {
            return None;
        }
        if self.awaited.is_empty() {
            self.awaited.push(self.last);
        }
        self.awaited.retain(|other| *other != Some(color));
        self.awaited.push(Some(color));
        (self.last, self.changed) = (Some(color), true);
        Some(color)
    }

    /// Ends what runs. The colour that it chose, if it did.
    fn finish(&mut self) -> Option<Rgba8> {
        self.paused = None;
        let ran = self.part.take().is_some();
        (ran && std::mem::take(&mut self.changed)).then(|| self.color())
    }

    /// Ends what runs, without a colour.
    fn give_up(&mut self) {
        (self.part, self.paused, self.changed) = (None, None, false);
    }

    /// Nothing for a colour that isn't set.
    fn text(&self, sign: bool) -> String {
        if self.last.is_none() {
            return String::new();
        }
        let digits = self.color().hex(self.with_alpha);
        match sign {
            true => format!("#{digits}"),
            false => digits,
        }
    }

    /// A colour that was typed in full, or anything that is one.
    fn typed(&self, text: &str, in_full: bool) -> Option<Rgba8> {
        let digits = text.trim().trim_start_matches('#').len();
        if in_full && digits != 6 && !(self.with_alpha && digits == 8) {
            return None;
        }
        let mut color = Rgba8::parse_hex(text)?;
        if !self.with_alpha {
            color.a = 255;
        }
        Some(color)
    }
}

/// What an open panel has besides the colour.
struct Panel {
    hex: Entity<InputState>,
    square: FocusHandle,
    hue: FocusHandle,
    alpha: FocusHandle,
    _events: Vec<Subscription>,
}

struct Memory {
    edit: Edit,
    /// While it is open.
    panel: Option<Panel>,
    /// Whether the `#` is in the text.
    sign: bool,
    short_hex: bool,
    on_change: Option<Handler>,
    on_pick: Option<Handler>,
    on_pick_at_close: Option<PickAtClose>,
    link: Link,
}

impl HasPending for Memory {
    fn link(&mut self) -> &mut Link {
        &mut self.link
    }

    fn is_pending(&self, _: &App) -> bool {
        self.edit.part.is_some()
    }

    fn finish_pending(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(part) = self.edit.part else {
            return;
        };
        self.end(cx);
        if let Some(window) = window {
            self.write_hex(window, cx);
        }
        self.edit.paused = self.edit.by_pointer.then_some(part);
    }

    fn give_up_pending(&mut self) {
        self.edit.give_up();
    }
}

impl Memory {
    fn open(&mut self, value: Option<Rgba8>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.edit.hsv;
        self.edit = Edit::new(value, self.edit.with_alpha);
        // Grey and black have no hue of their own.
        let color = value.unwrap_or(BLACK);
        if before.rgba(color.a) == color {
            self.edit.hsv = before;
        }
        let hex = cx.new(|cx| InputState::new(window, cx));
        let typed = cx.subscribe_in(&hex, window, |this, hex, event, window, cx| match event {
            InputEvent::Change => this.typed(cx),
            // Another window coming to the front blurs too, but the field keeps the focus then: what is typed isn't done
            // yet.
            InputEvent::Blur if hex.focus_handle(cx).is_focused(window) => {}
            InputEvent::PressEnter { .. } | InputEvent::Blur => {
                // Not a drag that took the focus from it.
                if this.edit.part == Some(Part::Hex) {
                    this.finish(window, cx);
                }
            }
            InputEvent::Focus => {}
        });
        let mut events = vec![typed];
        let mut part = |part: Part| {
            let focus = cx.focus_handle();
            // Leaving the window ends an edit too: its release never comes.
            events.push(cx.on_focus_out(&focus, window, move |this, _, window, cx| {
                if this.edit.runs(part) {
                    this.finish(window, cx);
                }
            }));
            focus
        };
        let (square, hue, alpha) = (part(Part::Square), part(Part::Hue), part(Part::Alpha));
        self.panel = Some(Panel {
            hex,
            square,
            hue,
            alpha,
            _events: events,
        });
        self.write_hex(window, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish(window, cx);
        self.panel = None;
        cx.notify();
    }

    fn write_hex(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let text = self.edit.text(self.sign);
        panel.hex.update(cx, |hex, cx| {
            if hex.value() != text.as_str() {
                hex.set_value(text, window, cx);
            }
        });
    }

    fn hex(&self, cx: &App) -> String {
        let hex = self.panel.as_ref().map(|panel| panel.hex.read(cx).value());
        hex.map(|text| text.to_string()).unwrap_or_default()
    }

    /// Gives the colour to the app, once this is free again: its handler may draw or close the picker.
    fn change(&mut self, cx: &mut Context<Self>) {
        if let (Some(color), Some(handler)) = (self.edit.give_out(), self.on_change.clone()) {
            let call = move |window: Option<&mut Window>, cx: &mut App| {
                if let Some(window) = window {
                    handler(color, window, cx);
                }
            };
            self.link.calls.later(call, cx);
        }
        cx.notify();
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let text = self.hex(cx);
        self.edit.start(Part::Hex, false);
        self.tell_later(cx);
        if let Some(color) = self.edit.typed(&text, true) {
            self.edit.set(color);
            self.change(cx);
        }
    }

    fn move_to(
        &mut self,
        part: Part,
        to: (f32, f32),
        by_pointer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edit.part.is_some_and(|running| running != part) {
            self.finish(window, cx);
        }
        self.edit.start(part, by_pointer);
        self.tell_later(cx);
        self.edit.move_to(part, to);
        self.change(cx);
        self.write_hex(window, cx);
    }

    /// Takes a short colour from the field, if there is one: only the end of the typing tells that it isn't half of one. One
    /// in full was taken when it was typed.
    fn take_short(&mut self, cx: &App) -> bool {
        let is_typing = self.short_hex && self.edit.part == Some(Part::Hex);
        let color = is_typing.then(|| self.edit.typed(&self.hex(cx), false));
        let color = color.flatten();
        if let Some(color) = color {
            self.edit.set(color);
        }
        color.is_some()
    }

    fn pick(&self, color: Option<Rgba8>, cx: &mut App) {
        let Some(color) = color else {
            return;
        };
        let (on_pick, at_close) = (self.on_pick.clone(), self.on_pick_at_close.clone());
        let call = move |window: Option<&mut Window>, cx: &mut App| match window {
            Some(window) => {
                if let Some(on_pick) = on_pick {
                    on_pick(color, window, cx);
                }
            }
            None => {
                if let Some(at_close) = at_close {
                    at_close(color, cx);
                }
            }
        };
        self.link.calls.later(call, cx);
    }

    /// The window closed. Whatever else takes the picker away closes its panel first.
    fn drop_out(&mut self, cx: &mut App) {
        if self.take_short(cx) {
            self.edit.give_out();
        }
        let color = self.edit.finish();
        self.pick(color, cx);
        self.link.drop_out(cx);
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end(cx);
        self.write_hex(window, cx);
    }

    /// Ends what runs, and gives its colour.
    fn end(&mut self, cx: &mut Context<Self>) {
        if self.take_short(cx) {
            self.change(cx);
        }
        let color = self.edit.finish();
        self.pick(color, cx);
        self.tell_later(cx);
        cx.notify();
    }

    fn choose(&mut self, color: Rgba8, window: &mut Window, cx: &mut Context<Self>) {
        // What was being typed is given up.
        if self.edit.part == Some(Part::Hex) {
            self.edit.part = None;
        } else {
            self.finish(window, cx);
        }
        self.edit.set(color);
        self.change(cx);
        if std::mem::take(&mut self.edit.changed) {
            self.pick(Some(self.edit.color()), cx);
        }
        self.write_hex(window, cx);
        self.tell_later(cx);
    }
}

/// An arrow key's direction, as steps to the right and up. Ten times as far with Shift.
fn arrow(key: &Keystroke) -> Option<(f32, f32)> {
    let held = key.modifiers;
    if held.control || held.alt || held.platform {
        return None;
    }
    let by = if held.shift { 10. } else { 1. };
    Some(match key.key.as_str() {
        "left" => (-by, 0.),
        "right" => (by, 0.),
        "up" => (0., by),
        "down" => (0., -by),
        _ => return None,
    })
}

/// A swatch that opens a panel. The caller passes the new colour back in. One that comes back late doesn't pull the
/// panel's back: until the last one is there, those given out before are left alone.
#[derive(IntoElement)]
pub struct ColourPicker {
    id: ElementId,
    value: Option<Rgba8>,
    label: Option<SharedString>,
    alpha: bool,
    presets: Vec<Rgba8>,
    side: Side,
    disabled: bool,
    on_change: Option<Handler>,
    on_pick: Option<Handler>,
    on_pick_at_close: Option<PickAtClose>,
    on_open_change: Option<OnOpenChange>,
    pending: Option<PendingInput>,
    change: Option<Change>,
}

impl ColourPicker {
    /// The id has to name the setting too where another one's picker can come in its place: a colour that is still being
    /// chosen goes to the handlers of the last frame. With `None` for a colour that isn't set, the swatch is empty and the panel starts at black.
    pub fn new(id: impl Into<ElementId>, value: impl Into<Option<Rgba8>>) -> Self {
        ColourPicker {
            id: id.into(),
            value: value.into(),
            label: None,
            alpha: false,
            presets: Vec::new(),
            side: Side::Below,
            disabled: false,
            on_change: None,
            on_pick: None,
            on_pick_at_close: None,
            on_open_change: None,
            pending: None,
            change: None,
        }
    }

    /// Makes the trigger a row as wide as its container.
    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Whether the opacity can be chosen too. Else every colour is opaque.
    #[must_use]
    pub fn alpha(mut self, alpha: bool) -> Self {
        self.alpha = alpha;
        self
    }

    #[must_use]
    pub fn presets(mut self, presets: impl IntoIterator<Item = Rgba8>) -> Self {
        self.presets = presets.into_iter().collect();
        self
    }

    #[must_use]
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Given every new colour, also while dragging.
    #[must_use]
    pub fn on_change(mut self, handler: impl Fn(Rgba8, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Given a colour when it is chosen: at the end of a drag, a key press or typing, a preset, and at
    /// [`PendingInput::finish`]. Also if the picker isn't drawn any more in the middle of that, but not if its window closes:
    /// see [`ColourPicker::on_pick_at_close`].
    #[must_use]
    pub fn on_pick(mut self, handler: impl Fn(Rgba8, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    /// Given the colour that was being chosen when the window closed: there is no window left for
    /// [`ColourPicker::on_pick`]. An app that saves there needs this too.
    #[must_use]
    pub fn on_pick_at_close(mut self, handler: impl Fn(Rgba8, &mut App) + 'static) -> Self {
        self.on_pick_at_close = Some(Rc::new(handler));
        self
    }

    /// The panel opened or closed. A last `on_pick` comes before its closing.
    #[must_use]
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// For the colour that is being dragged or typed. The panel stays open when the app asks for it, and a drag can go on.
    #[must_use]
    pub fn pending(mut self, pending: &PendingInput) -> Self {
        self.pending = Some(pending.clone());
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl Fn(&mut ColourLook) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

impl RenderOnce for ColourPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).colour.clone();
        if let Some(change) = &self.change {
            change(&mut look);
        }
        if is_dimmed() {
            look.swatch.disabled.opacity = None;
            look.row.disabled.opacity = None;
        }
        let value = self.value.map(|value| match self.alpha {
            true => value,
            false => Rgba8 { a: 255, ..value },
        });
        let sign = look.hex_sign.is_none();
        let memory = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            cx.on_release(Memory::drop_out).detach();
            Memory {
                edit: Edit::new(value, self.alpha),
                panel: None,
                sign,
                short_hex: look.short_hex,
                on_change: None,
                on_pick: None,
                on_pick_at_close: None,
                link: Link::new(window),
            }
        });
        let shown = memory.update(cx, |memory, cx| {
            (memory.on_change, memory.on_pick) = (self.on_change, self.on_pick);
            memory.on_pick_at_close = self.on_pick_at_close;
            (memory.sign, memory.short_hex) = (sign, look.short_hex);
            memory.edit.with_alpha = self.alpha;
            if memory.panel.is_none() {
                return value;
            }
            if memory.edit.take_in(value, memory.link.given_up) {
                memory.write_hex(window, cx);
            }
            memory.edit.last.map(|_| memory.edit.color())
        });
        connect(&memory, self.pending, cx);

        let filled = self.label.is_some();
        let trigger = Trigger {
            id: self.id.clone(),
            color: shown,
            alpha: self.alpha,
            label: self.label,
            disabled: self.disabled,
            open: false,
            look: look.clone(),
        };
        let tell = tell_later(self.on_open_change);
        if self.disabled {
            // An open panel closes, as its popover isn't drawn.
            return trigger.into_any_element();
        }
        let is_open = memory.read(cx).panel.is_some();
        let opened = memory.clone();
        let id = Arc::new(self.id);
        let presets = self.presets;
        Popover::new(ElementId::NamedChild(id.clone(), "popover".into()))
            .bare()
            .gap(look.gap)
            .side(self.side)
            .open(is_open)
            .on_open_change_at_once(move |open, window, cx| {
                opened.update(cx, |memory, cx| match open {
                    true => memory.open(value, window, cx),
                    false => memory.close(window, cx),
                });
                tell(open, window, cx);
            })
            .when(filled, Styled::w_full)
            .trigger(trigger)
            .content_with(move |_, window, cx| {
                let panel = Drawing { id, look, memory };
                panel.draw(&presets, window, cx)
            })
            .into_any_element()
    }
}

#[derive(IntoElement)]
struct Trigger {
    id: ElementId,
    color: Option<Rgba8>,
    alpha: bool,
    label: Option<SharedString>,
    disabled: bool,
    open: bool,
    look: ColourLook,
}

impl Selectable for Trigger {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for Trigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = match self.label {
            Some(_) => &self.look.row,
            None => &self.look.swatch,
        };
        let state = State {
            disabled: self.disabled,
            ..State::default()
        };
        let over = State {
            hover: !self.open,
            ..state
        };
        let (mut face, mut over) = (look.face(state), look.face(over));
        let color = self.color.map(Hsla::from);
        if self.label.is_none() {
            (face.fill, over.fill) = (color.map(Into::into), color.map(Into::into));
        }
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let shape = &look.shape;
        let ringed = shape
            .focus
            .as_ref()
            .is_some_and(|ring| ring.shows(&focus, window));
        if ringed {
            for face in [&mut face, &mut over] {
                FocusRing::on_border(shape, face);
            }
        }
        let hex = match self.color {
            Some(color) => format!("#{}", color.hex(self.alpha)),
            None => "not set".to_owned(),
        };
        let name = match &self.label {
            Some(label) => format!("{label}: {hex}"),
            None => format!("Colour {hex}"),
        };
        let small = &self.look.row_swatch;
        let line = window.text_style().line_height;
        Base::new(self.id)
            .line_height(line)
            .flex_none()
            .when(self.label.is_some(), |row| {
                row.w_full().flex().items_center().justify_between()
            })
            .draw_shape(shape)
            .draw_face(&face)
            .hover(|style| style.draw_face(&over))
            .disabled(self.disabled)
            .track_focus(&focus)
            .accessibility_label(name)
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .when_some(self.label, |row, label| {
                let swatch = div().flex_none().draw_shape(&small.shape);
                let face = Face {
                    // The row's.
                    cursor: None,
                    ..small.rest.clone()
                };
                row.child(label)
                    .child(swatch.draw_face(&face).when_some(color, Styled::bg))
            })
            .when(ringed, |trigger| trigger.children(focus_ring(shape)))
    }
}

#[derive(IntoElement)]
struct Preset {
    id: ElementId,
    color: Rgba8,
    look: Look,
    memory: Entity<Memory>,
}

impl RenderOnce for Preset {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (color, memory, shape) = (self.color, self.memory, &self.look.shape);
        let focus = window.use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let ringed = (shape.focus.as_ref()).is_some_and(|ring| ring.shows(&focus, window));
        let mut face = self.look.rest.clone();
        if ringed {
            FocusRing::on_border(shape, &mut face);
        }
        Base::new(self.id)
            .draw_shape(shape)
            .draw_face(&face)
            .bg(Hsla::from(color))
            .track_focus(&focus)
            .accessibility_label(format!("#{}", color.hex(color.a < 255)))
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                memory.update(cx, |memory, cx| {
                    let mut color = color;
                    if !memory.edit.with_alpha {
                        color.a = 255;
                    }
                    memory.choose(color, window, cx);
                });
            })
            .when(ringed, |preset| preset.children(focus_ring(shape)))
    }
}

/// The open panel.
struct Drawing {
    id: Arc<ElementId>,
    look: ColourLook,
    memory: Entity<Memory>,
}

impl Drawing {
    fn child(&self, name: impl Into<SharedString>) -> ElementId {
        ElementId::NamedChild(self.id.clone(), name.into())
    }

    fn draw(self, presets: &[Rgba8], window: &Window, cx: &App) -> impl IntoElement + use<> {
        let look = &self.look;
        let memory = self.memory.read(cx);
        let (edit, color) = (&memory.edit, memory.edit.color());
        let hex = memory.panel.as_ref().map(|panel| panel.hex.clone());
        let preview = div()
            .draw_shape(&look.preview.shape)
            .draw_face(&look.preview.rest)
            .bg(Hsla::from(color))
            .map(|preview| match look.preview.shape.height {
                Some(_) => preview.flex_none(),
                None => preview.flex_1(),
            });
        let channels = [color.r, color.g, color.b].map(|channel| {
            div()
                .flex_1()
                .flex()
                .justify_center()
                .draw_shape(&look.channel.shape)
                .draw_face(&look.channel.rest)
                .child(channel.to_string())
        });
        let presets: Vec<_> = presets.iter().map(|color| self.preset(*color)).collect();
        div()
            .id(self.child("panel"))
            .test_support()
            .w(look.width)
            .draw_surface(&look.panel)
            .flex()
            .gap(look.column_gap)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(look.parts_gap)
                    .child(self.square(edit, cx))
                    .child(self.hue(edit, cx))
                    .when(edit.with_alpha, |parts| parts.child(self.opacity(edit, cx))),
            )
            .child(
                div()
                    .w(look.fields_width)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(look.fields_gap)
                    .child(preview)
                    .children(hex.map(|hex| self.hex(&hex, window, cx)))
                    .child(div().flex().gap(look.channel_gap).children(channels))
                    .when(!presets.is_empty(), |fields| {
                        let grid = div().grid().grid_cols(look.preset_columns);
                        fields.child(grid.gap(look.preset_gap).children(presets))
                    }),
            )
    }

    fn preset(&self, color: Rgba8) -> Preset {
        let hex = color.hex(color.a < 255);
        Preset {
            id: self.child(format!("preset-{hex}")),
            color,
            look: self.look.preset.clone(),
            memory: self.memory.clone(),
        }
    }

    fn hex(&self, hex: &Entity<InputState>, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let look = &self.look.hex;
        let is_focused = hex.focus_handle(cx).is_focused(window);
        let mut face = look.face(State {
            selected: is_focused,
            ..State::default()
        });
        if is_focused {
            FocusRing::on_border(&look.shape, &mut face);
        }
        let sign = self.look.hex_sign.as_ref().map(|sign| sign.draw("#"));
        let typing = hex.clone();
        let input = Input::new(hex)
            .appearance(false)
            .p_0()
            .draw_font(&look.shape.font);
        div()
            .id(self.child("hex"))
            .test_support()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .draw_shape(&look.shape)
            .draw_face(&face)
            .gap(look.shape.gap)
            // The kit's input covers its own line only: a press on the padding or the sign types too.
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !window.default_prevented() {
                    typing.update(cx, |hex, cx| hex.focus(window, cx));
                    window.prevent_default();
                }
            })
            .children(sign)
            .child(div().flex_1().min_w_0().child(input))
            .when(is_focused, |field| field.children(focus_ring(&look.shape)))
    }

    fn square(&self, edit: &Edit, cx: &App) -> impl IntoElement + use<> {
        let look = &self.look.square;
        let (Hsv { h, s, v }, inside) = (edit.hsv, look.shape.radius - look.shape.border.top);
        let pure = Hsv { h, s: 1., v: 1. }.rgba(255);
        let layer = |angle: f32, from: Hsla, to: Hsla| {
            let stops = (linear_color_stop(from, 0.), linear_color_stop(to, 1.));
            let layer = div().absolute().inset_0().rounded(inside.max(px(0.)));
            layer.bg(linear_gradient(angle, stops.0, stops.1))
        };
        let cursor = div()
            .absolute()
            .left(relative(s))
            .top(relative(1. - v))
            .ml(px(-CURSOR / 2.))
            .mt(px(-CURSOR / 2.))
            .size(px(CURSOR))
            .rounded_full()
            .border_2()
            .border_color(white())
            .shadow(vec![outline(px(1.))]);
        let has_border = look.rest.border.is_some_and(|border| border.a > 0.);
        let (s, v) = (s * 100., v * 100.);
        self.part(Part::Square, look, cx)
            .aria_label("Saturation and brightness")
            .aria_value(format!("Saturation {s:.0} %, brightness {v:.0} %"))
            .cursor_crosshair()
            // GPUI draws the border last, so over this. A clear one has nothing under it.
            .child(match has_border {
                true => layer(90., white(), pure.into())
                    .inset(-look.shape.border.top)
                    .rounded(look.shape.radius),
                false => layer(90., white(), pure.into()),
            })
            .child(layer(0., black(), transparent_black()))
            .child(cursor)
            .child(self.drags(Part::Square))
            .test_support()
    }

    fn hue(&self, edit: &Edit, cx: &App) -> impl IntoElement + use<> {
        let look = &self.look.strip;
        let last = self.look.hues.len().saturating_sub(2);
        let pieces = self.look.hues.windows(2).enumerate().map(|(ix, pair)| {
            div()
                .flex_1()
                .h_full()
                .when(ix == 0, |piece| piece.rounded_l(look.shape.radius))
                .when(ix == last, |piece| piece.rounded_r(look.shape.radius))
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(pair[0], 0.),
                    linear_color_stop(pair[1], 1.),
                ))
        });
        let pieces = div().absolute().inset_0().flex().children(pieces);
        self.strip(Part::Hue, edit, cx)
            .aria_label("Hue")
            .aria_numeric_value(f64::from(edit.hsv.h.round()))
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(360.)
            .child(pieces)
            .child(self.bar(edit.hsv.h / 360.))
            .child(self.drags(Part::Hue))
            .test_support()
    }

    fn opacity(&self, edit: &Edit, cx: &App) -> impl IntoElement + use<> {
        let mut color = edit.color();
        color.a = 255;
        let radius = self.look.strip.shape.radius;
        let shade = div()
            .absolute()
            .inset_0()
            .rounded(radius)
            .bg(linear_gradient(
                90.,
                linear_color_stop(transparent_black(), 0.),
                linear_color_stop(Hsla::from(color), 1.),
            ));
        self.strip(Part::Alpha, edit, cx)
            .aria_label("Opacity")
            .aria_numeric_value(f64::from((edit.alpha * 100.).round()))
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .child(checks(self.look.checks, radius))
            .child(shade)
            .child(self.bar(edit.alpha))
            .child(self.drags(Part::Alpha))
            .test_support()
    }

    fn strip(&self, part: Part, edit: &Edit, cx: &App) -> Stateful<Div> {
        let step = |by: f32| {
            let memory = self.memory.clone();
            let ((x, y), one) = (edit.place(part), one(part));
            move |_: Option<&ActionData>, window: &mut Window, cx: &mut App| {
                memory.update(cx, |memory, cx| {
                    memory.move_to(part, (x + by * one, y), false, window, cx);
                    memory.finish(window, cx);
                });
            }
        };
        self.part(part, &self.look.strip, cx)
            .on_a11y_action(AccessibleAction::Increment, step(1.))
            .on_a11y_action(AccessibleAction::Decrement, step(-1.))
            .cursor_pointer()
    }

    /// The cursor of a strip.
    fn bar(&self, at: f32) -> Div {
        let shape = &self.look.strip.shape;
        let border = shape.border.top + shape.border.bottom;
        let inside = shape.height.unwrap_or_default() - border;
        div()
            .absolute()
            .left(relative(at))
            .top((inside - px(BAR.1)) / 2.)
            .ml(px(-BAR.0 / 2.))
            .w(px(BAR.0))
            .h(px(BAR.1))
            .rounded(px(3.))
            .bg(white())
            .shadow(vec![outline(px(1.))])
    }

    /// The frame of the square or a strip, which the arrow keys move. Callers end the chain with `test_support`.
    fn part(&self, part: Part, look: &Look, cx: &App) -> Stateful<Div> {
        let name = match part {
            Part::Square => "square",
            Part::Hue => "hue",
            Part::Alpha | Part::Hex => "alpha",
        };
        let focus = self.memory.read(cx).focus(part);
        let has_border = look.shape.border.top > px(0.);
        let (down, up, accent) = (self.memory.clone(), self.memory.clone(), self.look.focus);
        div()
            .id(self.child(name))
            .role(Role::Slider)
            .when_some(focus, |frame, focus| {
                frame.track_focus(&focus.tab_stop(true))
            })
            .relative()
            .flex_none()
            .draw_shape(&look.shape)
            .draw_face(&look.rest)
            .focus_visible(move |style| match has_border {
                true => style.border_color(accent),
                false => style.shadow(vec![BoxShadow {
                    color: accent,
                    ..outline(px(2.))
                }]),
            })
            .on_key_down(move |event, window, cx| {
                let Some((right, above)) = arrow(&event.keystroke) else {
                    return;
                };
                cx.stop_propagation();
                down.update(cx, |memory, cx| {
                    let ((x, y), one) = (memory.edit.place(part), one(part));
                    let to = match part {
                        Part::Square => (x + right * one, y - above * one),
                        _ => (x + (right + above) * one, y),
                    };
                    memory.move_to(part, to, false, window, cx);
                });
            })
            // A held key repeats: its colour is chosen when it is let go.
            .on_key_up(move |event, window, cx| {
                let is_arrow = matches!(
                    event.keystroke.key.as_str(),
                    "left" | "right" | "up" | "down"
                );
                up.update(cx, |memory, cx| {
                    let edit = &memory.edit;
                    if is_arrow && edit.part == Some(part) && !edit.by_pointer {
                        memory.finish(window, cx);
                    }
                });
            })
    }

    /// A clear layer that makes a press and the drag after it into moves. They count anywhere in the window.
    fn drags(&self, part: Part) -> impl IntoElement + use<> {
        let memory = self.memory.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let place = move |at: Point<Pixels>| {
                    let at = at - bounds.origin;
                    (at.x / bounds.size.width, at.y / bounds.size.height)
                };
                let pressed = memory.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    if let Some(focus) = pressed.read(cx).focus(part) {
                        focus.focus(window, cx);
                    }
                    pressed.update(cx, |memory, cx| {
                        memory.move_to(part, place(event.position), true, window, cx);
                    });
                });
                let moved = memory.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    let edit = &moved.read(cx).edit;
                    if phase != DispatchPhase::Bubble || !edit.runs(part) || !edit.by_pointer {
                        return;
                    }
                    moved.update(cx, |memory, cx| match event.pressed_button {
                        Some(MouseButton::Left) => {
                            memory.move_to(part, place(event.position), true, window, cx);
                        }
                        // Let go outside the window.
                        _ => memory.finish(window, cx),
                    });
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    let edit = &memory.read(cx).edit;
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && edit.runs(part)
                        && edit.by_pointer
                    {
                        memory.update(cx, |memory, cx| memory.finish(window, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

impl Memory {
    fn focus(&self, part: Part) -> Option<FocusHandle> {
        let panel = self.panel.as_ref()?;
        Some(match part {
            Part::Square => panel.square.clone(),
            Part::Hue => panel.hue.clone(),
            Part::Alpha | Part::Hex => panel.alpha.clone(),
        })
    }
}

/// How far an arrow key goes: 1 % or 1°.
fn one(part: Part) -> f32 {
    match part {
        Part::Hue => 1. / 360.,
        Part::Square | Part::Alpha | Part::Hex => 0.01,
    }
}

/// A dark hairline around the white cursors, to show them on light colours.
fn outline(width: Pixels) -> BoxShadow {
    BoxShadow {
        color: black().opacity(0.4),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: width,
        inset: false,
    }
}

/// What shows through a clear colour. The first and last columns are plain, under the round ends.
fn checks([dark, light]: [Hsla; 2], radius: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            window.paint_quad(fill(bounds, dark).corner_radii(radius));
            let count = |length: Pixels| (length / px(CELL)).ceil() as u16;
            let columns = count(bounds.size.width);
            for row in 0..count(bounds.size.height) {
                for column in 1..columns.saturating_sub(1) {
                    if (row + column) % 2 == 1 {
                        let at = point(px(CELL) * f32::from(column), px(CELL) * f32::from(row));
                        let origin = bounds.origin + at;
                        let size = size(
                            px(CELL).min(bounds.right() - origin.x),
                            px(CELL).min(bounds.bottom() - origin.y),
                        );
                        window.paint_quad(fill(Bounds { origin, size }, light));
                    }
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba8 = Rgba8::rgb(255, 0, 0);

    #[test]
    fn grey_keeps_the_hue_and_late_values_are_left_alone() {
        let mut edit = Edit::new(RED, false);
        edit.start(Part::Hue, true);
        edit.move_to(Part::Hue, (0.5, 0.));
        let cyan = edit.give_out().unwrap();
        assert_eq!(cyan, Rgba8::rgb(0, 255, 255));
        // While it runs nothing is taken in.
        assert!(!edit.take_in(RED, false));
        assert_eq!(edit.finish(), Some(cyan));
        edit.start(Part::Square, true);
        edit.move_to(Part::Square, (0., 0.));
        let white = edit.give_out().unwrap();
        assert_eq!(white, Rgba8::rgb(255, 255, 255));
        assert_eq!(edit.finish(), Some(white));
        // Late, then the last one, both without a change.
        assert!(!edit.take_in(cyan, false) && !edit.take_in(white, false));
        assert_eq!((edit.color(), edit.hsv.h), (white, 180.));
        // An undo.
        assert!(edit.take_in(RED, false));
        assert_eq!((edit.color(), edit.hsv.h), (RED, 0.));
        // One that is known counts if what came after it is given up.
        edit.move_to(Part::Hue, (0.5, 0.));
        assert!(edit.give_out().is_some() && !edit.take_in(RED, false));
        assert!(edit.take_in(RED, true));
    }

    #[test]
    fn nothing_is_given_out_twice_or_chosen_without_a_change() {
        let mut edit = Edit::new(RED, false);
        edit.start(Part::Square, true);
        edit.move_to(Part::Square, (1., 0.));
        assert_eq!(edit.give_out(), None);
        assert_eq!(edit.finish(), None);
        assert_eq!(edit.finish(), None);
    }

    #[test]
    fn text_is_a_colour_in_full_or_short_at_the_end() {
        let edit = |alpha| Edit::new(RED, alpha);
        let blue = Rgba8::rgb(0, 0, 255);
        assert_eq!(edit(false).typed("#00F", true), None);
        assert_eq!(edit(false).typed("#00F", false), Some(blue));
        assert_eq!(edit(false).typed("0000ff", true), Some(blue));
        // Without an opacity it is dropped.
        assert_eq!(edit(false).typed("0000ff80", false), Some(blue));
        let clear = Rgba8 { a: 0x80, ..blue };
        assert_eq!(edit(true).typed("0000ff80", true), Some(clear));
        assert_eq!(edit(true).text(true), "#FF0000FF");
        assert_eq!(edit(false).text(false), "FF0000");
    }
}
