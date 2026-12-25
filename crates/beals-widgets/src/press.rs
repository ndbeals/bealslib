//! Whose press a held key is. A key that is held down goes on repeating wherever the focus goes, and there it is no press.

use gpui_kit::{
    App, DispatchPhase, Global, InputEvent, InteractiveElement, KeyBinding, KeyContext,
    KeyDownEvent, KeyUpEvent, NoAction, WeakFocusHandle, Window,
};

use crate::per_window::per_window;

/// The key context of what gets Enter and Space as keys, whatever in it has the focus: no binding makes them an action, which
/// wouldn't say that the key is held.
const PRESS_AS_KEY: &str = "PressAsKey";

/// Whether the bindings for it are there, and the keys are watched.
struct Watched;

impl Global for Watched {}

/// The key of a window that went down last. Its release may have gone to where nobody told of it, as at a switch to
/// another window: so this only says which key may be held, and the next key event whether it is.
struct Down {
    key: String,
    /// What had the focus then. `None` once the press has done its work.
    by: Option<WeakFocusHandle>,
    /// Whether it did go down there. Else it may have been held before.
    is_sure: bool,
}

/// What the keys of a window did last.
#[derive(Default)]
enum Last {
    /// There was none yet, so one may be held since before the window was there.
    #[default]
    Unknown,
    Up,
    Down(Down),
}

fn last<'a>(window: &Window, cx: &'a mut App) -> &'a mut Last {
    let all = per_window(window, cx);
    if all.is_empty() {
        all.push(Last::default());
    }
    &mut all[0]
}

/// Whether a key presses what has the focus.
pub(crate) fn is_press(key: &str) -> bool {
    matches!(key, "enter" | "space")
}

pub(crate) fn watch(cx: &mut App) {
    if cx.has_global::<Watched>() {
        return;
    }
    cx.set_global(Watched);
    // In all contexts below it too, so that it is the deepest one.
    let anywhere = format!("{PRESS_AS_KEY} || ({PRESS_AS_KEY} > (Input || !Input))");
    cx.bind_keys(["enter", "space"].map(|key| KeyBinding::new(key, NoAction, Some(&anywhere))));
    cx.intercept_keystrokes(|event, window, cx| {
        let key = &event.keystroke.key;
        let focus = window.focused(cx).map(|focus| focus.downgrade());
        match last(window, cx) {
            // It may be held.
            Last::Unknown if is_press(key) => {}
            Last::Down(down) if down.key == *key => {
                // It may be another press, which no guard saw. Its repeats are nobody's where the first one was.
                if is_press(key) && down.by != focus {
                    spend(window, cx);
                }
            }
            _ => goes_down(key, false, window, cx),
        }
    })
    .detach();
}

fn goes_down(key: &str, is_sure: bool, window: &Window, cx: &mut App) {
    let by = window.focused(cx).map(|focus| focus.downgrade());
    let key = key.to_owned();
    *last(window, cx) = Last::Down(Down { key, by, is_sure });
}

/// Whether `key` is the one that went down last. It may be up again.
pub(crate) fn was_last(key: &str, window: &Window, cx: &mut App) -> bool {
    matches!(last(window, cx), Last::Down(down) if down.key == key)
}

/// Whether an Enter or a Space may be held that didn't go down where the focus is now.
fn is_foreign(window: &Window, cx: &mut App) -> bool {
    let focus = window.focused(cx).map(|focus| focus.downgrade());
    match last(window, cx) {
        Last::Unknown => true,
        Last::Up => false,
        Last::Down(down) => is_press(&down.key) && (down.by.is_none() || down.by != focus),
    }
}

/// The press has done its work. Its repeats are nobody's, also where it was.
pub(crate) fn spend(window: &mut Window, cx: &mut App) {
    if let Last::Down(down) = last(window, cx) {
        down.by = None;
        window.refresh();
    }
}

/// Keeps the repeats of a press that began elsewhere from what is in this element. As it is painted.
pub(crate) fn guard(window: &mut Window, cx: &mut App) {
    watch(cx);
    let painted = is_foreign(window, cx);
    if painted {
        let mut context = KeyContext::default();
        context.add(PRESS_AS_KEY);
        window.set_key_context(context);
    }
    window.on_key_event(move |event: &KeyDownEvent, phase, window, cx| {
        let key = &event.keystroke.key;
        if phase != DispatchPhase::Capture || !is_press(key) {
            return;
        }
        // A key since then may have drawn nothing: then no binding takes this one yet.
        let is_foreign = painted || is_foreign(window, cx);
        if !event.is_held {
            goes_down(key, true, window, cx);
            if !is_foreign {
                return;
            }
            window.refresh();
            let contexts = window.context_stack();
            if key == "space" && contexts.iter().any(|context| context.contains("Input")) {
                // Text, which no binding is for.
                return;
            }
            // Once more, now that the bindings take it. At once, as its release may be next.
            window.dispatch_event(event.clone().to_platform_input(), cx);
        } else if !is_foreign && matches!(last(window, cx), Last::Down(down) if down.is_sure) {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    });
    window.on_key_event(|event: &KeyUpEvent, phase, window, cx| {
        let key = &event.keystroke.key;
        if phase != DispatchPhase::Capture || !is_press(key) {
            return;
        }
        let was_foreign = is_foreign(window, cx);
        let last = last(window, cx);
        if !matches!(last, Last::Down(down) if down.key != *key) {
            *last = Last::Up;
        }
        if was_foreign {
            window.refresh();
        }
    });
}

/// `area` gets Enter whatever in it has the focus, once for each press.
pub(crate) fn on_enter<E: InteractiveElement>(
    area: E,
    handler: impl Fn(&mut Window, &mut App) + 'static,
    cx: &mut App,
) -> E {
    watch(cx);
    area.key_context(PRESS_AS_KEY)
        .capture_key_down(move |event, window, cx| {
            if event.keystroke.key != "enter" {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            if !event.is_held {
                handler(window, cx);
            }
        })
}
