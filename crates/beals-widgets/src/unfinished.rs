//! What a widget holds until the user is done.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{App, Window};

type Finish = Rc<dyn Fn(&mut Window, &mut App)>;
type GiveUp = Rc<dyn Fn(&mut App)>;
type OnChange = Rc<dyn Fn(bool, &mut App)>;

/// What the user typed or picked in a widget that it hasn't given to the app yet, such as a text that waits for Enter. An
/// app that saves meanwhile asks for it with [`Unfinished::finish`]. Passed to the widget at each drawing, as a new one or
/// the same.
#[derive(Clone, Default)]
pub struct Unfinished(Rc<Inner>);

#[derive(Default)]
struct Inner {
    finish: RefCell<Option<Finish>>,
    give_up: RefCell<Option<GiveUp>>,
    on_change: RefCell<Option<OnChange>>,
}

impl Unfinished {
    /// Told when there is something, and when it was given or given up.
    #[must_use]
    pub fn on_change(self, handler: impl Fn(bool, &mut App) + 'static) -> Self {
        *self.0.on_change.borrow_mut() = Some(Rc::new(handler));
        self
    }

    /// The widget gives what it holds to its handlers, as if the user was done. They have run when this returns. Not from
    /// inside one of them.
    pub fn finish(&self, window: &mut Window, cx: &mut App) {
        let finish = self.0.finish.borrow().clone();
        if let Some(finish) = finish {
            finish(window, cx);
        }
    }

    /// The widget forgets what it holds, and shows the app's value again.
    pub fn give_up(&self, cx: &mut App) {
        let give_up = self.0.give_up.borrow().clone();
        if let Some(give_up) = give_up {
            give_up(cx);
        }
    }

    /// For the widget that it is passed to, at each drawing. The two must not keep the widget's state alive.
    pub(crate) fn connect(
        &self,
        finish: impl Fn(&mut Window, &mut App) + 'static,
        give_up: impl Fn(&mut App) + 'static,
    ) {
        *self.0.finish.borrow_mut() = Some(Rc::new(finish));
        *self.0.give_up.borrow_mut() = Some(Rc::new(give_up));
    }

    /// For the widget: whether it holds something now.
    pub(crate) fn tell(&self, is: bool, cx: &mut App) {
        let on_change = self.0.on_change.borrow().clone();
        if let Some(on_change) = on_change {
            on_change(is, cx);
        }
    }
}
