//! The controls drawn with `beals-widgets`. They write when the others do.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use beals_config::{Presence, Value};
use beals_widgets::{ColourPicker, Rgba8, Row, Segment, Segmented, Select, Slider, Switch};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Styled,
    Subscription, Window, div,
};

use super::choice::{choices, one_line, picks, sliding};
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
        // The rest asks `Controls::draws_widgets` where it is drawn, or has nothing to draw.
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
    let optional = field.item().presence == Presence::Optional;
    let (writer, chosen) = (field.clone(), value.clone());
    Segmented::new(field.id("control"), segments, value)
        .name(field.item().title.clone())
        .disabled(field.read_only(cx))
        .on_change(move |value, _, cx| match chosen.as_ref() == Some(&value) {
            true if optional => writer.clear(cx),
            true => {}
            false => writer.set(Value::Str(value), cx),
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

/// A colour that is being picked.
struct Picking {
    /// The last one that the picker gave.
    given: Cell<Option<Rgba8>>,
    /// It, if the form was changed here in another way since.
    old: Cell<Option<Rgba8>>,
    /// Whether the form was changed here since the last drawing. A short code that the picker takes as its window closes was
    /// never given, so `old` can't tell that it is one from before.
    is_late: Cell<bool>,
    _events: Subscription,
}

impl Picking {
    fn new(field: &SettingField, cx: &mut App) -> Rc<Picking> {
        Rc::new_cyclic(|picking: &Weak<Picking>| {
            let (picking, own) = (picking.clone(), field.clone());
            // The app's, not an entity's: the handler for a closed window comes after what the form said before.
            let events = cx.subscribe(field.form(), move |_, event: &FormEvent, cx| {
                if let FormEvent::Restored(at) | FormEvent::Edited(at) = event
                    && let Some(picking) = picking.upgrade()
                    && own.is_in(at, cx)
                {
                    picking.old.set(picking.given.get());
                    picking.is_late.set(true);
                }
            });
            Picking {
                given: Cell::new(None),
                old: Cell::new(None),
                is_late: Cell::new(false),
                _events: events,
            }
        })
    }
}

/// The text input of any text, with the picker before it.
fn colour(field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
    let input = super::text::text(field, window, cx);
    let value = match field.value(cx) {
        Some(Value::Str(text)) => Rgba8::parse_hex(&text),
        _ => None,
    };
    let write = |field: &SettingField, color: Rgba8, cx: &mut App| {
        let text = format!("#{}", color.hex(false).to_lowercase());
        field.set(Value::Str(text), cx);
    };
    let picking = window.use_keyed_state(field.state_id("picking"), cx, |_, cx| {
        Picking::new(field, cx)
    });
    let new = picking.read(cx).clone();
    new.is_late.set(false);
    let (chosen, closed) = (new.clone(), new.clone());
    let (dragged, picked, last) = (field.clone(), field.clone(), field.clone());
    let picker = ColourPicker::new(field.id("picker"), value)
        .unfinished(&field.unfinished("picker", window, cx))
        // Disabled, it would close its panel and lose what is being picked.
        .disabled(field.read_only(cx) && !field.has_pending(cx))
        .on_change(move |color, _, cx| {
            new.given.set(Some(color));
            new.old.set(None);
            if dragged.writes_at_once(cx) {
                write(&dragged, color, cx);
            }
        })
        .on_pick(move |color, _, cx| {
            if !picked.writes_at_once(cx) && chosen.old.get() != Some(color) {
                write(&picked, color, cx);
            }
        })
        // Also in a draft, which can outlive the window.
        .on_pick_at_close(move |color, cx| {
            if closed.old.get() != Some(color) && !closed.is_late.get() {
                write(&last, color, cx);
            }
        });
    h_flex()
        .gap_2()
        .child(div().id(per_form(field)).child(picker))
        .child(input)
        .into_any_element()
}
