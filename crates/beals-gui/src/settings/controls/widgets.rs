//! The controls drawn with `beals-widgets`. They write when the others do.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use beals_config::Value;
use beals_widgets::{
    ColourPicker, PendingInput, Rgba8, Row, Segment, Segmented, Select, Slider, Switch,
};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Styled,
    Subscription, Window, div,
};

use super::choice::{choices, choose, one_line, picks, sliding};
use super::{Kind, SettingField};
use crate::settings::form::FormEvent;
use crate::settings::tree::words;

/// `None` for one that isn't drawn here.
pub fn draw(
    kind: Kind,
    field: &SettingField,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    Some(match kind {
        Kind::Switch => switch(field, cx),
        Kind::OptionalSwitch | Kind::Select => select(field, cx),
        Kind::Segmented => segmented(field, cx),
        Kind::Colour => colour(field, window, cx),
        Kind::Slider => slider(field, window, cx),
        // `settings::parts` draws the rest with them, or there is nothing to draw.
        _ => return None,
    })
}

fn switch(field: &SettingField, cx: &App) -> AnyElement {
    let writer = field.clone();
    let on = field.value(cx) == Some(Value::Bool(true));
    Switch::new(field.id("control"), on)
        .name(field.item().title.clone())
        .disabled(field.read_only(cx))
        .on_change(move |on, _, cx| writer.set(Value::Bool(*on), cx))
        .into_any_element()
}

fn select(field: &SettingField, cx: &App) -> AnyElement {
    let value = field.value(cx);
    let rows = picks(field.item(), value.as_ref()).into_iter().map(|pick| {
        let mut row = Row::new(pick.value, pick.title);
        row.doc = Some(pick.doc).filter(|doc| !doc.trim().is_empty());
        row
    });
    let writer = field.clone();
    let select = Select::new(field.id("control"), rows, Some(value))
        .name(field.item().title.clone())
        .disabled(field.read_only(cx))
        .fill()
        .on_change(move |value, _, cx| match value {
            Some(value) => writer.set(value, cx),
            None => writer.clear(cx),
        });
    div()
        .id(per_form(field))
        .w_64()
        .max_w_full()
        .child(select)
        .into_any_element()
}

/// Around a widget that keeps its state by its id: an app can draw the same setting of another form in its place.
fn per_form(field: &SettingField) -> ElementId {
    ElementId::NamedInteger("form".into(), field.form().entity_id().as_u64())
}

fn segmented(field: &SettingField, cx: &App) -> AnyElement {
    let value = match field.value(cx) {
        Some(Value::Str(value)) => Some(value),
        _ => None,
    };
    let segments = choices(&field.item().shape).iter().map(|(choice, doc)| {
        let mut segment = Segment::new((*choice).to_owned(), words(choice));
        segment.tooltip = Some(one_line(doc)).filter(|doc| !doc.is_empty());
        segment
    });
    let (writer, chosen) = (field.clone(), value.clone());
    Segmented::new(field.id("control"), segments, value)
        .name(field.item().title.clone())
        .disabled(field.read_only(cx))
        .on_change(move |value, _, cx| {
            let new = (chosen.as_ref() != Some(&value)).then_some(value);
            choose(&writer, new, cx);
        })
        .into_any_element()
}

fn slider(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let (state, text) = sliding(field, window, cx);
    let slider = Slider::new(&state)
        .name(field.item().title.clone())
        .value_text(text)
        .disabled(field.read_only(cx));
    div().w_64().max_w_full().child(slider).into_any_element()
}

/// What the picker needs besides its value.
struct Picking {
    field: SettingField,
    /// The colour that was written here last, until the form has another.
    written: Cell<Option<Rgba8>>,
    pending: RefCell<PendingInput>,
    _events: Subscription,
}

impl Picking {
    fn new(field: &SettingField, cx: &mut App) -> Rc<Picking> {
        Rc::new_cyclic(|picking: &Weak<Picking>| {
            let picking = picking.clone();
            // The app's, not an entity's: the handler for a closed window comes after what the form said before.
            let events = cx.subscribe(field.form(), move |_, event: &FormEvent, cx| {
                if let Some(picking) = picking.upgrade() {
                    picking.follow(event, cx);
                }
            });
            Picking {
                field: field.clone(),
                written: Cell::new(None),
                pending: RefCell::default(),
                _events: events,
            }
        })
    }

    /// Another colour than the picker's own is newer than what is being picked, also than a short code that isn't typed to
    /// its end. As for a text input, only a change of exactly this setting counts.
    fn follow(&self, event: &FormEvent, cx: &mut App) {
        let written = self.written.get();
        if written.is_some() && written == color_of(&self.field, cx) {
            return;
        }
        // Whatever took it away, such as a discard or the file: the same colour can come again from elsewhere.
        self.written.set(None);
        if let FormEvent::Edited(at) = event
            && self.field.path().as_ref() == Some(at)
        {
            self.give_up(cx);
        }
    }

    fn give_up(&self, cx: &mut App) {
        let pending = self.pending.borrow().clone();
        pending.give_up(cx);
    }

    /// The colour is chosen.
    fn pick(&self, color: Rgba8, cx: &mut App) {
        if self.field.read_only(cx) {
            // The form takes none, so the picker shows the form's again.
            self.give_up(cx);
        } else if color_of(&self.field, cx) != Some(color) {
            // While typing or dragging, a form that was read-only then didn't take it.
            self.write(color, cx);
        }
    }

    fn write(&self, color: Rgba8, cx: &mut App) {
        if self.field.read_only(cx) {
            return;
        }
        self.written.set(Some(color));
        let text = format!("#{}", color.hex(false).to_lowercase());
        self.field.set(Value::Str(text), cx);
    }
}

fn color_of(field: &SettingField, cx: &App) -> Option<Rgba8> {
    match field.value(cx) {
        Some(Value::Str(text)) => Rgba8::parse_hex(&text),
        _ => None,
    }
}

/// The text input of any text, with the picker before it.
fn colour(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let input = super::text::text(field, window, cx);
    let picking = window.use_keyed_state(field.state_id("picking"), cx, |_, cx| {
        Picking::new(field, cx)
    });
    let picking = picking.read(cx).clone();
    let pending = field.pending_widget("picker", window, cx);
    picking.pending.replace(pending.clone());
    let (picked, last) = (picking.clone(), picking.clone());
    let picker = ColourPicker::new(field.id("picker"), color_of(field, cx))
        .pending(&pending)
        // Disabled, it would close its panel and lose what is being picked.
        .disabled(field.read_only(cx) && !field.has_pending(cx))
        .on_change(move |color, _, cx| {
            if picking.field.writes_at_once(cx) {
                picking.write(color, cx);
            }
        })
        .on_pick(move |color, _, cx| picked.pick(color, cx))
        // Also in a draft, which can outlive the window.
        .on_pick_at_close(move |color, cx| last.write(color, cx));
    h_flex()
        .gap_2()
        .child(div().id(per_form(field)).child(picker))
        .child(input)
        .into_any_element()
}
