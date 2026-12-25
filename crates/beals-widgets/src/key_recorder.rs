//! A field that takes the next keys that are pressed, such as for a shortcut.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt, App, ClickEvent, Context, Edges, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement, IntoElement, Keystroke, ParentElement, Pixels, Refineable, RenderOnce,
    SharedString, StyleRefinement, Styled, Subscription, WeakEntity, WeakFocusHandle, Window, div,
    px,
};

use crate::button::Button;
use crate::per_window::per_window;
use crate::style::Drawn;
use crate::{Face, Font, InputLook, Kind, Look, Shape, TextLook, style};

type Accepts = Rc<dyn Fn(&Keystroke) -> bool>;
type Change = Rc<dyn Fn(&mut RecorderLook)>;
type OnRecord = Rc<dyn Fn(&Keystroke, &mut Window, &mut App)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecorderLook {
    /// The field. `selected` is its face while it records.
    pub field: Look,
    /// What it says without keys.
    pub empty: TextLook,
    /// What it asks for while it records.
    pub prompt: TextLook,
    /// At its end.
    pub hint: TextLook,
    /// The box of each key. It has only the one face, `rest`.
    pub key: Look,
    /// Between the keys.
    pub key_gap: Pixels,
    /// The dot that blinks before the prompt: its side, none without one.
    pub dot: Pixels,
    pub dot_color: Hsla,
}

impl RecorderLook {
    /// In the look of a text field: `muted` for what isn't a key, and `recording` for the dot and the border while it records.
    #[must_use]
    pub fn of(input: &InputLook, muted: Hsla, recording: Hsla) -> RecorderLook {
        let quiet = TextLook {
            color: Some(muted),
            ..TextLook::default()
        };
        let mut hint = quiet.clone();
        hint.font.size = Some(px(11.));
        let mut field = input.field.clone();
        field.selected.border = Some(recording);
        let shape = Shape {
            padding: Edges {
                top: px(1.),
                right: px(5.),
                bottom: px(1.),
                left: px(5.),
            },
            border: Edges::all(px(1.)),
            radius: field.shape.radius * 0.5,
            font: Font {
                size: Some(px(12.)),
                line: Some(px(16.)),
                ..Font::default()
            },
            ..Shape::default()
        };
        let rest = Face {
            text: field.rest.text,
            border: field.rest.border,
            ..Face::default()
        };
        RecorderLook {
            field,
            empty: quiet,
            prompt: TextLook::default(),
            hint,
            key: Look {
                shape,
                rest,
                ..Look::default()
            },
            key_gap: px(4.),
            dot: px(8.),
            dot_color: recording,
        }
    }
}

/// Shows the keys that are set. A click, or Enter, records the next ones: until then every key goes to it, before the app's
/// own shortcuts, so that Ctrl+Z is recorded and nothing is undone.
///
/// - A modifier alone waits for a key.
/// - Escape ends it without a change, and so does a click elsewhere, or going to another window. Escape with a modifier is
///   recorded.
/// - What had the focus before a click gets it back.
///
/// The app makes its own text from the [`Keystroke`]: how keys are called is in its users' files.
#[derive(IntoElement)]
pub struct KeyRecorder {
    id: ElementId,
    keys: Vec<SharedString>,
    kind: Kind,
    name: Option<SharedString>,
    placeholder: SharedString,
    prompt: SharedString,
    hint: Option<SharedString>,
    disabled: bool,
    accepts: Option<Accepts>,
    on_record: Option<OnRecord>,
    change: Option<Change>,
    style: StyleRefinement,
}

impl KeyRecorder {
    pub fn new(id: impl Into<ElementId>) -> Self {
        KeyRecorder {
            id: id.into(),
            keys: Vec::new(),
            kind: Kind::DEFAULT,
            name: None,
            placeholder: "Set keys".into(),
            prompt: "Press the keys\u{2026}".into(),
            hint: None,
            disabled: false,
            accepts: None,
            on_record: None,
            change: None,
            style: StyleRefinement::default(),
        }
    }

    /// The keys that are set now, each in a box of its own, as the app calls them.
    #[must_use]
    pub fn keys<T: Into<SharedString>>(mut self, keys: impl IntoIterator<Item = T>) -> Self {
        self.keys = keys.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// What the keys are for, to screen readers.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Without keys.
    #[must_use]
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// While it records.
    #[must_use]
    pub fn prompt(mut self, text: impl Into<SharedString>) -> Self {
        self.prompt = text.into();
        self
    }

    /// At the field's end, while it doesn't record.
    #[must_use]
    pub fn hint(mut self, text: impl Into<SharedString>) -> Self {
        self.hint = Some(text.into());
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Which keys can be set, such as only those with a modifier. It goes on waiting after others.
    #[must_use]
    pub fn accepts(mut self, accepts: impl Fn(&Keystroke) -> bool + 'static) -> Self {
        self.accepts = Some(Rc::new(accepts));
        self
    }

    /// Given the key with its modifiers, once it doesn't record any more.
    #[must_use]
    pub fn on_record(
        mut self,
        handler: impl Fn(&Keystroke, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_record = Some(Rc::new(handler));
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl Fn(&mut RecorderLook) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

/// Over the look: for its width, margins and the like.
impl Styled for KeyRecorder {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

#[derive(Clone, PartialEq)]
enum Now {
    Idle,
    Recording,
    /// It is done, but this key may still be held down. Its repeats aren't for the app: Ctrl+Z would undo something, and
    /// Escape close the dialog around the field.
    Held(String),
}

struct Memory {
    now: Now,
    focus: FocusHandle,
    /// What had the focus before the press that started it, or nothing had. `None`: a key started it.
    before: Option<Option<WeakFocusHandle>>,
    /// Takes every key of the window.
    keys: Option<Subscription>,
    accepts: Option<Accepts>,
    on_record: Option<OnRecord>,
    _left: [Subscription; 2],
}

impl Memory {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Memory {
        let focus = cx.focus_handle();
        let left = [
            cx.on_blur(&focus, window, Memory::stop),
            cx.observe_window_activation(window, |memory, window, cx| {
                if !window.is_window_active() {
                    memory.stop(window, cx);
                }
            }),
        ];
        Memory {
            now: Now::Idle,
            focus,
            before: None,
            keys: None,
            accepts: None,
            on_record: None,
            _left: left,
        }
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (memory, own) = (cx.weak_entity(), window.window_handle());
        self.now = Now::Recording;
        self.keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == own
                && let Some(memory) = memory.upgrade()
            {
                take(&memory, &event.keystroke, window, cx);
            }
        }));
        *recording(window, cx) = vec![cx.weak_entity()];
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.now == Now::Idle {
            return;
        }
        self.now = Now::Idle;
        self.keys = None;
        if let Some(before) = self.before.take()
            && self.focus.is_focused(window)
        {
            match before.and_then(|before| before.upgrade()) {
                Some(before) => window.focus(&before, cx),
                None => window.blur(cx),
            }
        }
        cx.notify();
    }
}

/// The recorder of the window that has the focus, and gives it back once it is done.
fn recording<'a>(window: &Window, cx: &'a mut App) -> &'a mut Vec<WeakEntity<Memory>> {
    per_window(window, cx)
}

/// A key while it records, before anything else gets it.
fn take(memory: &Entity<Memory>, keystroke: &Keystroke, window: &mut Window, cx: &mut App) {
    if let Now::Held(key) = &memory.read(cx).now {
        match *key == keystroke.key {
            true => cx.stop_propagation(),
            // The other one was let go of without the window's knowing.
            false => memory.update(cx, |memory, cx| memory.stop(window, cx)),
        }
        return;
    }
    cx.stop_propagation();
    if is_modifier(&keystroke.key) {
        return;
    }
    let is_cancel = keystroke.key == "escape" && !keystroke.modifiers.modified();
    let accepts = memory.read(cx).accepts.clone();
    if !is_cancel && accepts.is_some_and(|accepts| !accepts(keystroke)) {
        return;
    }
    let on_record = memory.update(cx, |memory, cx| {
        memory.now = Now::Held(keystroke.key.clone());
        cx.notify();
        memory.on_record.clone()
    });
    if let Some(on_record) = on_record.filter(|_| !is_cancel) {
        on_record(keystroke, window, cx);
    }
}

/// GPUI also gives these as keys, when one is let go of and no other was pressed.
fn is_modifier(key: &str) -> bool {
    matches!(
        key,
        "" | "shift" | "control" | "alt" | "platform" | "function"
    )
}

impl RenderOnce for KeyRecorder {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).recorder.get(self.kind).clone();
        if let Some(change) = &self.change {
            change(&mut look);
        }
        let key = ElementId::NamedChild(self.id.clone().into(), "recorder".into());
        let memory = window.use_keyed_state(key, cx, Memory::new);
        let (is_recording, focus) = memory.update(cx, |memory, cx| {
            (memory.accepts, memory.on_record) = (self.accepts, self.on_record);
            if self.disabled {
                memory.stop(window, cx);
            }
            (memory.now == Now::Recording, memory.focus.clone())
        });

        let says = match (is_recording, self.keys.is_empty()) {
            (true, _) => self.prompt.clone(),
            (false, true) => self.placeholder.clone(),
            (false, false) => self.keys.join("+").into(),
        };
        let name = match self.name {
            Some(name) => format!("{name}: {says}").into(),
            None => says.clone(),
        };
        let content = div().flex().items_center().gap(look.field.shape.gap);
        let content = if is_recording {
            let dot = (look.dot > Pixels::ZERO).then(|| {
                let dot = div().flex_none().size(look.dot).rounded_full();
                let blinks = Animation::new(Duration::from_secs(1)).repeat();
                let blink = |at: f32| if at < 0.5 { 1. } else { 0.25 };
                dot.bg(look.dot_color)
                    .with_animation("blink", blinks, move |dot, at| dot.opacity(blink(at)))
            });
            content.children(dot).child(look.prompt.draw(says))
        } else {
            let keys = self.keys.into_iter().map(|key| {
                div()
                    .flex_none()
                    .draw_shape(&look.key.shape)
                    .draw_face(&look.key.rest)
                    .child(key)
            });
            let keys: Vec<_> = keys.collect();
            content
                .map(|content| match keys.is_empty() {
                    true => content.child(look.empty.draw(says)),
                    false => {
                        let row = div().flex().flex_wrap().min_w_0().gap(look.key_gap);
                        content.child(row.children(keys))
                    }
                })
                .when_some(self.hint, |content, hint| {
                    content.child(div().flex_1()).child(look.hint.draw(hint))
                })
        };

        let field = look.field;
        let [starts, presses, leaves, lets_go] = [(); 4].map(|()| memory.clone());
        let button = Button::new(self.id)
            .focus(focus)
            .content(content)
            .name(name)
            .toggled(is_recording)
            .disabled(self.disabled)
            .look(move |look| *look = field.clone())
            .flex_auto()
            .on_click(move |event, window, cx| {
                starts.update(cx, |memory, cx| {
                    if memory.now == Now::Recording {
                        return;
                    }
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        memory.before = None;
                    }
                    memory.start(window, cx);
                });
            });
        let mut around = div()
            .flex()
            .capture_any_mouse_down(move |_, window, cx| {
                if presses.read(cx).now != Now::Idle {
                    return;
                }
                // Another one gives the focus back first.
                for other in std::mem::take(recording(window, cx)) {
                    _ = other.update(cx, |other, cx| other.stop(window, cx));
                }
                // The press may give the field the focus.
                let before = window.focused(cx).map(|focus| focus.downgrade());
                presses.update(cx, |memory, _| memory.before = Some(before));
            })
            .on_mouse_down_out(move |_, window, cx| {
                leaves.update(cx, |memory, cx| memory.stop(window, cx));
            })
            .on_key_up(move |_, window, cx| {
                lets_go.update(cx, |memory, cx| {
                    if matches!(memory.now, Now::Held(_)) {
                        memory.stop(window, cx);
                    }
                });
            })
            .child(button);
        around.style().refine(&self.style);
        around
    }
}
