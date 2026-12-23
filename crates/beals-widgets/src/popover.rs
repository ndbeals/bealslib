//! What opens at a button and floats over the window.

use std::rc::Rc;

use gpui_kit::base::{Popover as Base, PopoverState, Selectable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, AnyElement, App, ElementId, Entity, FocusHandle, IntoElement, ParentElement, Pixels,
    Refineable, RenderOnce, StyleRefinement, Styled, Window, div,
};

use crate::around::Around;
use crate::style::Drawn;
use crate::{Surface, style};

type Content = Box<dyn FnOnce(&Entity<PopoverState>, &mut Window, &mut App) -> AnyElement>;
type Change = Box<dyn FnOnce(&mut PopoverLook)>;
type OnOpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;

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
    trigger: Option<Box<dyn FnOnce(Base, bool) -> Base>>,
    content: Option<Content>,
    open: Option<bool>,
    on_open_change: Option<OnOpenChange>,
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
            content: None,
            open: None,
            on_open_change: None,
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
        self.trigger = Some(Box::new(move |base, blocks| {
            base.trigger_with(move |is_open, _, _| {
                let open = is_open || trigger.is_open();
                let trigger = trigger.open(open);
                match is_open && blocks {
                    true => Around::covering(trigger).into_any_element(),
                    false => trigger.into_any_element(),
                }
            })
        }));
        self
    }

    /// Made only while it is open.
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

    #[must_use]
    pub fn on_open_change(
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
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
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
        let (bare, blocks, surface) = (self.bare, look.blocks, look.surface);
        let mut popover = Base::new(self.id)
            .anchor(anchor)
            .offset(self.gap.unwrap_or(look.gap))
            .when_some(self.open, Base::open)
            .when_some(self.focus, |popover, focus| popover.track_focus(&focus))
            .when_some(self.on_open_change, |popover, handler| {
                popover.on_open_change(move |open, window, cx| handler(*open, window, cx))
            })
            .when_some(self.content, |popover, content| {
                popover.content(move |_, window, cx| {
                    let state = cx.entity();
                    let content = content(&state, window, cx);
                    match bare {
                        true => content,
                        false => div()
                            .draw_surface(&surface)
                            .child(content)
                            .into_any_element(),
                    }
                })
            });
        popover.style().refine(&self.style);
        match self.trigger {
            Some(trigger) => trigger(popover, blocks),
            None => popover,
        }
    }
}
