//! What opens at a button and floats over the window.

use std::mem;
use std::rc::Rc;

use gpui_kit::base::actions::Confirm;
use gpui_kit::base::{Popover as Base, PopoverState, Selectable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, AnyElement, App, Div, ElementId, Entity, FocusHandle, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Refineable, RenderOnce, StyleRefinement, Styled,
    WeakEntity, Window, canvas, div, px,
};

use crate::around::Around;
use crate::per_window::per_window;
use crate::style::Drawn;
use crate::{Surface, style};

type Content = Box<dyn FnOnce(&Entity<PopoverState>, &mut Window, &mut App) -> AnyElement>;
type Change = Box<dyn FnOnce(&mut PopoverLook)>;
type OnOpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// The open popovers of the window, with menus, selects and pickers, the newest last.
pub(crate) fn opened<'a>(window: &Window, cx: &'a mut App) -> &'a mut Opened {
    per_window(window, cx)
}

pub(crate) type Opened = Vec<WeakEntity<PopoverState>>;

/// Closes the newest open popover, menu, select or colour picker of the window. For what is in a popover: a list that
/// was open in it has closed when its handler runs.
pub fn close_popover(window: &mut Window, cx: &mut App) {
    if let Some(newest) = opened(window, cx).pop() {
        dismiss(&newest, window, cx);
    }
}

/// Closes every open popover, menu, select and colour picker of the window: another page comes, or covers them.
pub fn close_popovers(window: &mut Window, cx: &mut App) {
    close_others(&[], window, cx);
}

/// Closes those that aren't among `stay`.
pub(crate) fn close_others(stay: &[WeakEntity<PopoverState>], window: &mut Window, cx: &mut App) {
    let all = mem::take(opened(window, cx));
    let (stay, go) = all.into_iter().partition(|popover| stay.contains(popover));
    *opened(window, cx) = stay;
    let go: Opened = go;
    for popover in go.iter().rev() {
        dismiss(popover, window, cx);
    }
}

fn dismiss(popover: &WeakEntity<PopoverState>, window: &mut Window, cx: &mut App) {
    // Else it is gone.
    if let Some(popover) = popover.upgrade() {
        popover.update(cx, |popover, cx| popover.dismiss(window, cx));
    }
}

/// The app hears of it after what the same press or key does, such as a choice. It can also be in the middle of an update
/// of its own when it closes one.
pub(crate) fn tell_later(handler: Option<OnOpenChange>) -> OnOpenChange {
    Rc::new(move |open, window, cx| {
        if let Some(handler) = handler.clone() {
            window.defer(cx, move |window, cx| handler(open, window, cx));
        }
    })
}

/// What a popover keeps between frames.
#[derive(Default)]
struct Memory {
    /// Its closing hasn't been told yet.
    open: bool,
    /// What the app hears next: until then its own flag is an old one.
    telling: Option<bool>,
    on_open_change: Option<OnOpenChange>,
    popover: Option<WeakEntity<PopoverState>>,
    /// Of the row that it is under.
    width: Pixels,
}

impl Memory {
    /// Whom to tell.
    fn close(&mut self, window: &Window, cx: &mut App) -> Option<OnOpenChange> {
        self.open = false;
        if let Some(popover) = self.popover.take() {
            opened(window, cx).retain(|other| *other != popover);
        }
        self.on_open_change.clone()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopoverLook {
    pub surface: Surface,
    /// Between the trigger and the surface.
    pub gap: Pixels,
    /// Whether a press outside only closes it, also a menu or a select. Else what is there gets the press too.
    pub blocks: bool,
}

/// Where a popover opens. Where it doesn't fit it is moved into the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Below,
    Above,
}

/// A trigger, mostly a [`Button`](crate::Button), and what it opens. Escape and a click outside close it, and the
/// focus goes back to where it was.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: Option<Box<dyn FnOnce(bool) -> AnyElement>>,
    row: Option<Div>,
    content: Option<Content>,
    open: Option<bool>,
    on_open_change: Option<OnOpenChange>,
    later: bool,
    side: Side,
    at_end: bool,
    gap: Option<Pixels>,
    focus: Option<FocusHandle>,
    bare: bool,
    change: Option<Change>,
    style: StyleRefinement,
}

impl Popover {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Popover {
            id: id.into(),
            trigger: None,
            row: None,
            content: None,
            open: None,
            on_open_change: None,
            later: false,
            side: Side::Below,
            at_end: false,
            gap: None,
            focus: None,
            bare: false,
            change: None,
            style: StyleRefinement::default(),
        }
    }

    /// It is selected while the popover is open.
    #[must_use]
    pub fn trigger(mut self, trigger: impl Selectable + IntoElement + 'static) -> Self {
        self.trigger = Some(Box::new(move |is_open| {
            let open = is_open || trigger.is_open();
            trigger.open(open).into_any_element()
        }));
        self
    }

    /// Puts the trigger at the end of `row`. The popover opens under the whole row and is as wide as it.
    #[must_use]
    pub fn row(mut self, row: Div) -> Self {
        self.row = Some(row);
        self
    }

    /// Made only while it is open. It can close the popover with [`close_popover`].
    #[must_use]
    pub fn content<E: IntoElement>(
        self,
        content: impl FnOnce(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content_with(move |_, window, cx| content(window, cx))
    }

    /// The same for content that closes the popover.
    pub(crate) fn content_with<E: IntoElement>(
        mut self,
        content: impl FnOnce(&Entity<PopoverState>, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.content = Some(Box::new(move |state, window, cx| {
            content(state, window, cx).into_any_element()
        }));
        self
    }

    /// For an app that keeps what is open: [`Popover::on_open_change`] then has to pass the new value back.
    #[must_use]
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Told once at every closing, also by the app itself, or if the popover isn't drawn any more, but not if its window
    /// closes. It comes after what the same press or key does. What the app opens itself isn't told.
    #[must_use]
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.later = true;
        self.on_open_change_at_once(handler)
    }

    /// For a widget that keeps for itself what is open.
    #[must_use]
    pub(crate) fn on_open_change_at_once(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    #[must_use]
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    /// In line with the trigger's end, not its start.
    #[must_use]
    pub fn at_end(mut self) -> Self {
        self.at_end = true;
        self
    }

    /// Instead of the look's.
    #[must_use]
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = Some(gap);
        self
    }

    /// What gets the focus when it opens.
    #[must_use]
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    /// Without a surface: the content draws its own.
    #[must_use]
    pub(crate) fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl FnOnce(&mut PopoverLook) + 'static) -> Self {
        self.change = Some(Box::new(change));
        self
    }
}

/// Of the box around the trigger: `flex_1`, margins and the like.
impl Styled for Popover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).popover.clone();
        if let Some(change) = self.change {
            change(&mut look);
        }
        let anchor = match (self.side, self.at_end) {
            (Side::Below, false) => Anchor::TopLeft,
            (Side::Below, true) => Anchor::TopRight,
            (Side::Above, false) => Anchor::BottomLeft,
            (Side::Above, true) => Anchor::BottomRight,
        };
        let key = ElementId::NamedChild(self.id.clone().into(), "memory".into());
        let memory = window.use_keyed_state(key, cx, |window, cx| {
            // It isn't drawn any more.
            cx.on_release_in(window, |memory: &mut Memory, window, cx| {
                if memory.open
                    && let Some(handler) = memory.close(window, cx)
                {
                    handler(false, window, cx);
                }
            })
            .detach();
            Memory::default()
        });
        let flag = self
            .open
            .map(|open| memory.read(cx).telling.unwrap_or(open));
        let later = self.later;
        let told = memory.update(cx, |memory, cx| {
            memory.on_open_change = self.on_open_change;
            let closed = memory.open && flag == Some(false);
            let told = closed.then(|| memory.close(window, cx)).flatten();
            memory.open = flag.unwrap_or(memory.open);
            told
        });
        if let Some(handler) = told {
            window.defer(cx, move |window, cx| handler(false, window, cx));
        }
        let has_row = self.row.is_some();
        // The base popover would open at a press anywhere in the row, so its state is kept here.
        let open = flag.or(has_row.then(|| memory.read(cx).open));
        let changed = {
            let memory = memory.clone();
            Rc::new(move |open: bool, window: &mut Window, cx: &mut App| {
                let handler = memory.update(cx, |memory, cx| {
                    cx.notify();
                    if !open {
                        return memory.close(window, cx);
                    }
                    // Also while the app keeps it: the next frame may be without it.
                    memory.open = true;
                    memory.on_open_change.clone()
                });
                let Some(handler) = handler else {
                    return;
                };
                if !later {
                    return handler(open, window, cx);
                }
                memory.update(cx, |memory, _| memory.telling = Some(open));
                let memory = memory.clone();
                window.defer(cx, move |window, cx| {
                    memory.update(cx, |memory, cx| {
                        memory.telling = None;
                        cx.notify();
                    });
                    handler(open, window, cx);
                });
            })
        };
        let width = has_row.then(|| memory.read(cx).width);
        let (bare, blocks, surface) = (self.bare, look.blocks, look.surface);
        let (kept, tells) = (memory.clone(), changed.clone());
        let popover = Base::new(self.id)
            .anchor(anchor)
            .offset(self.gap.unwrap_or(look.gap))
            .when_some(open, Base::open)
            .when_some(self.focus, |popover, focus| popover.track_focus(&focus))
            .on_open_change(move |open, window, cx| tells(*open, window, cx))
            .when_some(self.content, |popover, content| {
                popover.content(move |_, window, cx| {
                    let state = cx.entity();
                    kept.update(cx, |memory, cx| {
                        let popover = state.downgrade();
                        let all = opened(window, cx);
                        if !all.contains(&popover) {
                            all.push(popover.clone());
                        }
                        memory.popover = Some(popover);
                    });
                    let content = content(&state, window, cx);
                    match bare {
                        true => content,
                        false => div()
                            .draw_surface(&surface)
                            .when_some(width, Styled::w)
                            .child(content)
                            .into_any_element(),
                    }
                })
            });
        let trigger = self.trigger.unwrap_or_else(|| {
            // Nothing to open it with.
            Box::new(|_| div().into_any_element())
        });
        let covered = move |trigger: AnyElement, is_open| match is_open && blocks {
            true => Around::covering(trigger).into_any_element(),
            false => trigger,
        };
        let Some(row) = self.row else {
            let mut popover =
                popover.trigger_with(move |is_open, _, _| covered(trigger(is_open), is_open));
            popover.style().refine(&self.style);
            return popover.into_any_element();
        };

        // The popover hangs at a line along the row's edge, which nothing presses.
        let is_open = open == Some(true);
        let measure = {
            let memory = memory.clone();
            canvas(
                move |bounds, _, cx| {
                    memory.update(cx, |memory, cx| {
                        if memory.width != bounds.size.width {
                            memory.width = bounds.size.width;
                            cx.notify();
                        }
                    });
                },
                |_, (), _, _| {},
            )
        };
        let line = popover
            .trigger_with(move |is_open, _, _| {
                covered(measure.w_full().h(px(0.)).into_any_element(), is_open)
            })
            .absolute()
            .left_0()
            .right_0()
            .map(|line| match self.side {
                Side::Below => line.bottom_0(),
                Side::Above => line.top_0(),
            });
        let toggles = Rc::new(move |window: &mut Window, cx: &mut App| {
            // Unless this very press closed it, as one outside of it.
            if memory.read(cx).open == is_open {
                changed(!is_open, window, cx);
            }
        });
        let by_key = toggles.clone();
        // As the base popover has it around a trigger.
        let trigger = div()
            .flex()
            .key_context("Popover")
            .on_action(move |_: &Confirm, window, cx| by_key(window, cx))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                toggles(window, cx);
            })
            .child(trigger(is_open));
        let mut around = div().relative().w_full();
        around.style().refine(&self.style);
        around
            .child(row.w_full().child(trigger))
            .child(line)
            .into_any_element()
    }
}
