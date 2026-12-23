//! One value of a few, all of them in sight.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Edges, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    Role, SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use crate::dimmed::is_dimmed;
use crate::style::Drawn;
use crate::{Button, Face, Kind, Look, State, style};

type OnChange<V> = Rc<dyn Fn(V, &mut Window, &mut App)>;
type Change = Rc<dyn Fn(&mut SegmentedLook)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SegmentedLook {
    /// Around the segments. Only its rest and disabled faces are drawn.
    pub track: Look,
    /// The value's segment has the selected face, a refused one the disabled face. In a disabled control each looks
    /// as at rest, on the disabled track.
    pub segment: Look,
    /// The value's segment while the control is muted, over the selected face.
    pub muted: Face,
    /// Between segments.
    pub gap: Pixels,
    /// The track's padding and the gap in one that fills its row, if they differ.
    pub filled: Option<(Edges<Pixels>, Pixels)>,
}

#[derive(Clone)]
pub struct Segment<V> {
    pub value: V,
    /// Also a part of its id, so each has its own.
    pub label: SharedString,
    pub icon: Option<Icon>,
    pub tooltip: Option<SharedString>,
    /// Why it can't be chosen now: its tooltip.
    pub refused: Option<SharedString>,
}

impl<V> Segment<V> {
    pub fn new(value: V, label: impl Into<SharedString>) -> Self {
        Segment {
            value,
            label: label.into(),
            icon: None,
            tooltip: None,
            refused: None,
        }
    }
}

/// One of a few values. The caller passes the new one back in.
#[derive(Clone, IntoElement)]
pub struct Segmented<V: Clone + PartialEq + 'static> {
    id: ElementId,
    segments: Vec<Segment<V>>,
    value: Option<V>,
    kind: Kind,
    disabled: bool,
    muted: bool,
    fill: bool,
    name: Option<SharedString>,
    on_change: Option<OnChange<V>>,
    change: Option<Change>,
}

impl<V: Clone + PartialEq + 'static> Segmented<V> {
    pub fn new(
        id: impl Into<ElementId>,
        segments: impl IntoIterator<Item = Segment<V>>,
        value: Option<V>,
    ) -> Self {
        Segmented {
            id: id.into(),
            segments: segments.into_iter().collect(),
            value,
            kind: Kind::DEFAULT,
            disabled: false,
            muted: false,
            fill: false,
            name: None,
            on_change: None,
            change: None,
        }
    }

    /// For screen readers: what its segments are of.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Shows a value that isn't set here, but comes from elsewhere. Nothing can be clicked.
    #[must_use]
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// As wide as its container, with segments of equal width.
    #[must_use]
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// Given the value of the clicked segment, also if it is the value already.
    #[must_use]
    pub fn on_change(mut self, handler: impl Fn(V, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl Fn(&mut SegmentedLook) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

impl<V: Clone + PartialEq + 'static> RenderOnce for Segmented<V> {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).segmented.get(self.kind).clone();
        if let Some(change) = &self.change {
            change(&mut look);
        }
        if is_dimmed() {
            look.track.disabled.opacity = None;
        }
        if let Some((padding, gap)) = look.filled.filter(|_| self.fill) {
            look.track.shape.padding = padding;
            look.gap = gap;
        }
        let off = self.disabled || self.muted;
        if self.muted {
            look.segment.selected = look.muted.over(&look.segment.selected);
        }
        let parent = Arc::new(self.id.clone());
        let segments = self.segments.into_iter().map(|segment| {
            let active = self.value.as_ref() == Some(&segment.value);
            let mut own = look.segment.clone();
            // The one in force stays readable, also when it couldn't be chosen again.
            if off || active {
                own.disabled = Face {
                    cursor: own.disabled.cursor,
                    ..Face::default()
                };
            }
            let handler = self.on_change.clone();
            let value = segment.value;
            let id = ElementId::NamedChild(parent.clone(), segment.label.clone());
            Button::new(id)
                .label(segment.label)
                .when_some(segment.icon, Button::icon)
                .toggled(active)
                .disabled(off || segment.refused.is_some())
                .when_some(segment.refused.or(segment.tooltip), Button::tooltip)
                .when(self.fill, Styled::flex_1)
                .when_some(handler, |button, handler| {
                    button.on_click(move |_, window, cx| handler(value.clone(), window, cx))
                })
                .look(move |look| *look = own.clone())
        });
        let face = look.track.face(State {
            disabled: self.disabled,
            ..State::default()
        });
        div()
            .id(self.id)
            .role(Role::Group)
            .when_some(self.name, |group, name| group.aria_label(name))
            .flex()
            .flex_none()
            .items_center()
            .draw_shape(&look.track.shape)
            .draw_face(&face)
            .gap(look.gap)
            .when(self.fill, Styled::w_full)
            .children(segments)
    }
}
