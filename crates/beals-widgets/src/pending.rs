//! Pending input: what a widget holds until the user is done.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use gpui_kit::{AnyWindowHandle, App, Context, Entity, Window};

type Finish = Rc<dyn Fn(Option<&mut Window>, &mut App)>;
type GiveUp = Rc<dyn Fn(&mut App)>;
type OnChange = Rc<dyn Fn(bool, &mut App)>;
type Call = Box<dyn FnOnce(Option<&mut Window>, &mut App)>;

/// What the user typed or picked in a widget that it hasn't given to the app yet, such as a text that waits for Enter. An
/// app that saves meanwhile asks for it with [`PendingInput::finish`]. Passed to the widget at each drawing, as a new one or
/// the same.
#[derive(Clone, Default)]
pub struct PendingInput(Rc<Inner>);

#[derive(Default)]
struct Inner {
    finish: RefCell<Option<Finish>>,
    give_up: RefCell<Option<GiveUp>>,
    on_change: RefCell<Option<OnChange>>,
}

impl PendingInput {
    /// Told when there is something, and when it was given or given up.
    #[must_use]
    pub fn on_change(self, handler: impl Fn(bool, &mut App) + 'static) -> Self {
        *self.0.on_change.borrow_mut() = Some(Rc::new(handler));
        self
    }

    /// The widget gives what it holds to its handlers, as if the user was done. They have run when this returns. Not from
    /// inside one of them.
    ///
    /// `None` is for a window that has closed. The widget's handlers for that, such as
    /// [`ColourPicker::on_pick_at_close`](crate::ColourPicker::on_pick_at_close), get it a moment later by themselves, so
    /// only an app that saves in that moment has to ask.
    pub fn finish(&self, window: Option<&mut Window>, cx: &mut App) {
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
        finish: impl Fn(Option<&mut Window>, &mut App) + 'static,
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

/// Calls of the app's handlers, which wait until the widget's state is free again: they may draw or close the widget. One
/// gets no window if that has closed by then.
#[derive(Clone)]
pub(crate) struct Calls {
    window: AnyWindowHandle,
    waiting: Rc<RefCell<VecDeque<Call>>>,
}

impl Calls {
    pub(crate) fn later(
        &self,
        call: impl FnOnce(Option<&mut Window>, &mut App) + 'static,
        cx: &mut App,
    ) {
        self.waiting.borrow_mut().push_back(Box::new(call));
        let calls = self.clone();
        cx.defer(move |cx| {
            let window = calls.window;
            let made = window.update(cx, |_, window, cx| calls.next(Some(window), cx));
            if made.is_err() {
                calls.next(None, cx);
            }
        });
    }

    fn next(&self, window: Option<&mut Window>, cx: &mut App) -> bool {
        let call = self.waiting.borrow_mut().pop_front();
        call.map(|call| call(window, cx)).is_some()
    }

    /// Makes those that still wait at once.
    fn run(&self, mut window: Option<&mut Window>, cx: &mut App) {
        while self.next(window.as_deref_mut(), cx) {}
    }
}

/// The part of a widget's state that is for the app's [`PendingInput`].
pub(crate) struct Link {
    pending: Option<PendingInput>,
    /// What the app heard last.
    told: bool,
    /// Whether the app gave up what is there. The next drawing shows its value again.
    pub(crate) given_up: bool,
    pub(crate) calls: Calls,
}

impl Link {
    pub(crate) fn new(window: &Window) -> Link {
        Link {
            pending: None,
            told: false,
            given_up: false,
            calls: Calls {
                window: window.window_handle(),
                waiting: Rc::default(),
            },
        }
    }

    /// Whether the app passed a [`PendingInput`].
    pub(crate) fn is_linked(&self) -> bool {
        self.pending.is_some()
    }

    /// The widget is gone, with what it held.
    pub(crate) fn drop_out(&mut self, cx: &mut App) {
        if let (true, Some(pending)) = (self.told, self.pending.take()) {
            // After what the widget gives at its end.
            cx.defer(move |cx| pending.tell(false, cx));
        }
    }
}

/// The state of a widget that takes a [`PendingInput`].
pub(crate) trait HasPending: Sized + 'static {
    fn link(&mut self) -> &mut Link;

    /// Whether there is something now.
    fn is_pending(&self, cx: &App) -> bool;

    /// Gives it, through [`Link::calls`]. Without a window if that has closed: the widget can outlive it for a moment.
    fn finish_pending(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>);

    /// Ends what runs, for one that has more to forget than [`Link::given_up`] tells.
    fn give_up_pending(&mut self) {}

    /// Whether the app has yet to hear that this changed.
    fn is_news(&mut self, cx: &App) -> bool {
        let is = self.is_pending(cx);
        let link = self.link();
        link.is_linked() && link.told != is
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

fn tell<T: HasPending>(widget: &Entity<T>, cx: &mut App) {
    let news = widget.update(cx, |widget, cx| {
        let is_news = widget.is_news(cx);
        let link = widget.link();
        link.told ^= is_news;
        let pending = link.pending.clone().filter(|_| is_news);
        pending.map(|pending| (pending, link.told))
    });
    if let Some((pending, is)) = news {
        pending.tell(is, cx);
    }
}

/// At the end of each drawing of the widget, with what the app passed.
pub(crate) fn connect<T: HasPending>(
    widget: &Entity<T>,
    pending: Option<PendingInput>,
    cx: &mut App,
) {
    if let Some(pending) = &pending {
        // They outlive the widget, whose last calls may still wait.
        let calls = widget.update(cx, |widget, _| widget.link().calls.clone());
        let (gives, forgets, dropped) = (widget.downgrade(), widget.downgrade(), calls.clone());
        pending.connect(
            move |mut window, cx| {
                let widget = gives.upgrade();
                if let Some(widget) = &widget {
                    let window = window.as_deref_mut();
                    widget.update(cx, |widget, cx| widget.finish_pending(window, cx));
                }
                calls.run(window, cx);
                if let Some(widget) = widget {
                    tell(&widget, cx);
                }
            },
            move |cx| {
                dropped.waiting.borrow_mut().clear();
                let Some(widget) = forgets.upgrade() else {
                    return;
                };
                widget.update(cx, |widget, cx| {
                    widget.link().given_up = true;
                    widget.give_up_pending();
                    cx.notify();
                });
                tell(&widget, cx);
            },
        );
    }
    widget.update(cx, |widget, cx| {
        let link = widget.link();
        link.told &= pending.is_some();
        link.pending = pending;
        // This drawing showed the app's value.
        link.given_up = false;
        // The app's new value may have replaced it.
        widget.tell_later(cx);
    });
}
