//! What a widget holds until the user is done.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use gpui_kit::{App, Context, Entity, Window};

type Finish = Rc<dyn Fn(&mut Window, &mut App)>;
type GiveUp = Rc<dyn Fn(&mut App)>;
type OnChange = Rc<dyn Fn(bool, &mut App)>;
type Call = Box<dyn FnOnce(&mut Window, &mut App)>;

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
    fn connect(
        &self,
        finish: impl Fn(&mut Window, &mut App) + 'static,
        give_up: impl Fn(&mut App) + 'static,
    ) {
        *self.0.finish.borrow_mut() = Some(Rc::new(finish));
        *self.0.give_up.borrow_mut() = Some(Rc::new(give_up));
    }

    /// For the widget: whether it holds something now.
    fn tell(&self, is: bool, cx: &mut App) {
        let on_change = self.0.on_change.borrow().clone();
        if let Some(on_change) = on_change {
            on_change(is, cx);
        }
    }
}

/// Calls of the app's handlers, which wait until the widget's state is free again: they may draw or close the widget.
#[derive(Clone, Default)]
pub(crate) struct Calls(Rc<RefCell<VecDeque<Call>>>);

impl Calls {
    pub(crate) fn later(
        &self,
        call: impl FnOnce(&mut Window, &mut App) + 'static,
        window: &Window,
        cx: &mut App,
    ) {
        self.0.borrow_mut().push_back(Box::new(call));
        let calls = self.clone();
        window.defer(cx, move |window, cx| {
            calls.next(window, cx);
        });
    }

    fn next(&self, window: &mut Window, cx: &mut App) -> bool {
        let call = self.0.borrow_mut().pop_front();
        call.map(|call| call(window, cx)).is_some()
    }

    /// Makes those that still wait at once.
    pub(crate) fn run(&self, window: &mut Window, cx: &mut App) {
        while self.next(window, cx) {}
    }
}

/// The part of a widget's state that is for the app's [`Unfinished`].
#[derive(Default)]
pub(crate) struct Holding {
    unfinished: Option<Unfinished>,
    /// What the app heard last.
    told: bool,
    pub(crate) calls: Calls,
}

impl Holding {
    /// Whether the app passed an [`Unfinished`].
    pub(crate) fn is_watched(&self) -> bool {
        self.unfinished.is_some()
    }

    /// The widget is gone, with what it held.
    pub(crate) fn drop_out(&mut self, cx: &mut App) {
        if let (true, Some(unfinished)) = (self.told, self.unfinished.take()) {
            // After what the widget gives at its end.
            cx.defer(move |cx| unfinished.tell(false, cx));
        }
    }
}

/// The state of a widget that takes an [`Unfinished`].
pub(crate) trait Holds: Sized + 'static {
    fn holding(&mut self) -> &mut Holding;

    /// Whether there is something now.
    fn holds(&self, cx: &App) -> bool;

    /// Gives it, through [`Holding::calls`].
    fn give_all(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// Forgets it. The next drawing shows the app's value.
    fn forget(&mut self);

    /// Whether the app has yet to hear that this changed.
    fn is_news(&mut self, cx: &App) -> bool {
        let is = self.holds(cx);
        let holding = self.holding();
        holding.is_watched() && holding.told != is
    }

    /// After each change to what it holds. The app may be in the middle of an update of its own.
    fn tell_later(&mut self, cx: &mut Context<Self>) {
        if self.is_news(cx) {
            let widget = cx.weak_entity();
            cx.defer(move |cx| {
                if let Some(widget) = widget.upgrade() {
                    tell(&widget, cx);
                }
            });
        }
    }
}

fn tell<T: Holds>(widget: &Entity<T>, cx: &mut App) {
    let news = widget.update(cx, |widget, cx| {
        let is_news = widget.is_news(cx);
        let holding = widget.holding();
        holding.told ^= is_news;
        let unfinished = holding.unfinished.clone().filter(|_| is_news);
        unfinished.map(|unfinished| (unfinished, holding.told))
    });
    if let Some((unfinished, is)) = news {
        unfinished.tell(is, cx);
    }
}

/// At the end of each drawing of the widget, with what the app passed.
pub(crate) fn connect<T: Holds>(widget: &Entity<T>, unfinished: Option<Unfinished>, cx: &mut App) {
    if let Some(unfinished) = &unfinished {
        let (gives, forgets) = (widget.downgrade(), widget.downgrade());
        unfinished.connect(
            move |window, cx| {
                let Some(widget) = gives.upgrade() else {
                    return;
                };
                let calls = widget.update(cx, |widget, cx| {
                    widget.give_all(window, cx);
                    widget.holding().calls.clone()
                });
                calls.run(window, cx);
                tell(&widget, cx);
            },
            move |cx| {
                let Some(widget) = forgets.upgrade() else {
                    return;
                };
                widget.update(cx, |widget, cx| {
                    widget.forget();
                    cx.notify();
                });
                tell(&widget, cx);
            },
        );
    }
    widget.update(cx, |widget, cx| {
        let holding = widget.holding();
        holding.told &= unfinished.is_some();
        holding.unfinished = unfinished;
        // The app's new value may have replaced it.
        widget.tell_later(cx);
    });
}
