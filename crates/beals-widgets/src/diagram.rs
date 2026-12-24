//! Boxes that feed each other, from left to right.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::TestTextExt;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Background, Bounds, Div, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, PathBuilder, Pixels, Point,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    canvas, div, point, px,
};

use crate::style::Drawn;
use crate::{Font, MenuEntry, Surface, style, with_context_menu};

type OnSelect = Rc<dyn Fn(Option<SharedString>, &mut Window, &mut App)>;
type BoxMenu = Rc<dyn Fn(&SharedString, &mut App) -> Vec<MenuEntry>>;

/// How far the zoom goes.
const ZOOM: (f32, f32) = (0.25, 3.);

/// Sizes at a zoom of 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagramLook {
    /// What the boxes lie on.
    pub canvas: Surface,
    pub width: Pixels,
    /// The height of a box's title.
    pub header: Pixels,
    /// Of each of its rows.
    pub row: Pixels,
    pub column_gap: Pixels,
    pub row_gap: Pixels,
    /// Around all, before it is moved.
    pub margin: Pixels,
    pub radius: Pixels,
    pub font: Font,
    /// Of a box with [`DiagramBox::mono`].
    pub mono: Option<SharedString>,
    pub fill: Background,
    pub text: Hsla,
    /// Of the rows.
    pub muted: Hsla,
    /// The border of the chosen box, 3 wide. The others' has their own colour.
    pub chosen: Hsla,
    /// The width of the lines between boxes.
    pub line: Pixels,
}

/// A box, with those that feed it at its left.
#[derive(Clone, Debug, PartialEq)]
pub struct DiagramBox {
    /// Each box has its own.
    pub key: SharedString,
    pub title: SharedString,
    /// Before the title: a letter or a sign for its kind.
    pub mark: Option<SharedString>,
    pub color: Hsla,
    /// Whether the title is code.
    pub mono: bool,
    /// Each with what it is and what feeds it.
    pub inputs: Vec<(SharedString, DiagramBox)>,
}

/// The place of a box, without zoom.
struct Placed<'a> {
    node: &'a DiagramBox,
    x: Pixels,
    y: Pixels,
}

/// A line from a box to a row of another, both by their place in the list.
struct Line {
    from: usize,
    to: usize,
    row: usize,
}

struct Layout<'a> {
    look: &'a DiagramLook,
    boxes: Vec<Placed<'a>>,
    depths: Vec<usize>,
    lines: Vec<Line>,
}

impl<'a> Layout<'a> {
    fn of(root: &'a DiagramBox, look: &'a DiagramLook) -> Layout<'a> {
        let mut layout = Layout {
            look,
            boxes: Vec::new(),
            depths: Vec::new(),
            lines: Vec::new(),
        };
        layout.place(root, 0, px(0.));
        // The result is at the right.
        let deepest = layout.depths.iter().copied().max().unwrap_or_default();
        for (placed, depth) in layout.boxes.iter_mut().zip(&layout.depths) {
            placed.x = (look.width + look.column_gap) * (deepest - depth) as f32;
        }
        layout
    }

    fn height(&self, node: &DiagramBox) -> Pixels {
        self.look.header + self.look.row * node.inputs.len() as f32
    }

    /// Of all that feeds it.
    fn span(&self, node: &DiagramBox) -> Pixels {
        let gaps = node.inputs.len().saturating_sub(1) as f32;
        let inputs = node.inputs.iter().map(|(_, input)| self.extent(input));
        inputs.fold(self.look.row_gap * gaps, |sum, height| sum + height)
    }

    /// Of the box and all at its left. No other box is beside them.
    fn extent(&self, node: &DiagramBox) -> Pixels {
        self.height(node).max(self.span(node))
    }

    /// Gives its place in the list.
    fn place(&mut self, node: &'a DiagramBox, depth: usize, top: Pixels) -> usize {
        let extent = self.extent(node);
        let index = self.boxes.len();
        let y = top + (extent - self.height(node)) / 2.;
        self.boxes.push(Placed { node, x: px(0.), y });
        self.depths.push(depth);
        let mut next = top + (extent - self.span(node)) / 2.;
        for (row, (_, input)) in node.inputs.iter().enumerate() {
            let from = self.place(input, depth + 1, next);
            self.lines.push(Line {
                from,
                to: index,
                row,
            });
            next += self.extent(input) + self.look.row_gap;
        }
        index
    }
}

/// Where the diagram is, from the corner of what it is in.
struct Memory {
    pan: Point<Pixels>,
    zoom: f32,
    /// Where the pointer was last, while it moves the diagram.
    drag: Option<Point<Pixels>>,
}

/// The new place of the diagram, if what is under `at` stays there.
fn zoomed(pan: Point<Pixels>, zoom: f32, at: Point<Pixels>, new: f32) -> Point<Pixels> {
    at + (pan - at) * (new / zoom)
}

/// Boxes and the lines between them, placed by itself. A drag of the background or the wheel moves it, Ctrl and the wheel
/// zoom. It fills what it is in. What a box means is the caller's, who passes the chosen one back in and has the keys: put
/// it in an element with a key context, and give that the focus with [`Diagram::focus`].
#[derive(IntoElement)]
pub struct Diagram {
    id: ElementId,
    root: Option<DiagramBox>,
    selected: Option<SharedString>,
    focus: Option<FocusHandle>,
    on_select: Option<OnSelect>,
    menu: Option<BoxMenu>,
}

impl Diagram {
    pub fn new(id: impl Into<ElementId>, root: Option<DiagramBox>) -> Self {
        Diagram {
            id: id.into(),
            root,
            selected: None,
            focus: None,
            on_select: None,
            menu: None,
        }
    }

    #[must_use]
    pub fn selected(mut self, key: Option<SharedString>) -> Self {
        self.selected = key;
        self
    }

    /// Gets the focus at a press on it.
    #[must_use]
    pub fn focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    /// Given the key of the box that is pressed, or nothing at a press beside them.
    #[must_use]
    pub fn on_select(
        mut self,
        handler: impl Fn(Option<SharedString>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// What a right click on a box opens.
    #[must_use]
    pub fn menu(
        mut self,
        entries: impl Fn(&SharedString, &mut App) -> Vec<MenuEntry> + 'static,
    ) -> Self {
        self.menu = Some(Rc::new(entries));
        self
    }
}

/// What a box needs besides its place.
struct Drawing<'a> {
    id: Arc<ElementId>,
    look: &'a DiagramLook,
    zoom: f32,
    selected: Option<&'a SharedString>,
    press: OnSelect,
    menu: Option<BoxMenu>,
}

impl Drawing<'_> {
    fn draw(&self, node: &DiagramBox) -> AnyElement {
        let (look, zoom) = (self.look, self.zoom);
        let chosen = self.selected == Some(&node.key);
        let border = if chosen { px(3.) } else { px(1.) } * zoom;
        let line = |height: Pixels| {
            let line = div().flex().flex_none().items_center().h(height * zoom);
            line.gap(px(6.) * zoom).px(px(8.) * zoom)
        };
        let title = div()
            .min_w_0()
            .truncate()
            .when_some(look.mono.clone().filter(|_| node.mono), Styled::font_family)
            .child(node.title.clone())
            .test_text(node.title.clone());
        let rows = node.inputs.iter().map(|(what, input)| {
            let text = match what.is_empty() {
                true => input.title.clone(),
                false => format!("{what}: {}", input.title).into(),
            };
            let text = div().min_w_0().truncate().child(text);
            line(look.row).text_color(look.muted).child(text)
        });
        let (left, right) = (self.press.clone(), self.press.clone());
        let (left_key, right_key) = (node.key.clone(), node.key.clone());
        let body = div()
            .id(ElementId::NamedChild(self.id.clone(), node.key.clone()))
            .test_support()
            .role(Role::Button)
            .aria_label(node.title.clone())
            .aria_selected(chosen)
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(look.radius * zoom)
            .border(border)
            .border_color(if chosen { look.chosen } else { node.color })
            .bg(look.fill)
            .text_color(look.text)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                left(Some(left_key.clone()), window, cx);
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                right(Some(right_key.clone()), window, cx);
            })
            .child(
                line(look.header - px(2.))
                    .bg(node.color.opacity(0.25))
                    .children(
                        node.mark
                            .clone()
                            .map(|mark| div().flex_none().text_color(node.color).child(mark)),
                    )
                    .child(title),
            )
            .children(rows);
        match self.menu.clone() {
            Some(menu) => {
                let key = node.key.clone();
                with_context_menu(body, move |cx| menu(&key, cx)).into_any_element()
            }
            None => body.into_any_element(),
        }
    }
}

/// The lines' ends and colours, from the diagram's corner.
fn lines(layout: &Layout, zoom: f32) -> Vec<(Point<Pixels>, Point<Pixels>, Hsla)> {
    let look = layout.look;
    let ends = layout.lines.iter().map(|line| {
        let (from, to) = (&layout.boxes[line.from], &layout.boxes[line.to]);
        let start = point(from.x + look.width, from.y + layout.height(from.node) / 2.);
        let row = look.header + look.row * (line.row as f32 + 0.5);
        let end = point(to.x, to.y + row);
        (start * zoom, end * zoom, from.node.color)
    });
    ends.collect()
}

impl RenderOnce for Diagram {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = style(cx).diagram.clone();
        let memory = window.use_keyed_state(self.id.clone(), cx, |_, _| Memory {
            pan: point(look.margin, look.margin),
            zoom: 1.,
            drag: None,
        });
        let Memory { pan, zoom, .. } = *memory.read(cx);
        let (on_select, focus) = (self.on_select, self.focus);
        let press = Rc::new(move |key, window: &mut Window, cx: &mut App| {
            if let Some(focus) = &focus {
                window.prevent_default();
                window.focus(focus, cx);
            }
            if let Some(on_select) = &on_select {
                on_select(key, window, cx);
            }
        });
        let layout = self.root.as_ref().map(|root| Layout::of(root, &look));
        let drawing = Drawing {
            id: Arc::new(self.id.clone()),
            look: &look,
            zoom,
            selected: self.selected.as_ref(),
            press: press.clone(),
            menu: self.menu,
        };
        let mut boxes: Vec<Div> = Vec::new();
        let mut ends = Vec::new();
        if let Some(layout) = &layout {
            ends = lines(layout, zoom);
            for placed in &layout.boxes {
                let at = pan + point(placed.x, placed.y) * zoom;
                let place = div().absolute().left(at.x).top(at.y);
                let place = place.w(look.width * zoom);
                let place = place.h(layout.height(placed.node) * zoom);
                boxes.push(place.child(drawing.draw(placed.node)));
            }
        }
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let (seen, width) = (bounds.clone(), look.line * zoom);
        let drawn_lines = canvas(
            move |bounds, _, _| seen.set(bounds),
            move |bounds, (), window, _| {
                for (start, end, color) in ends {
                    let [start, end] = [start, end].map(|at| bounds.origin + pan + at);
                    let bend = point((end.x - start.x) / 2., px(0.));
                    let mut path = PathBuilder::stroke(width);
                    path.move_to(start);
                    path.cubic_bezier_to(end, start + bend, end - bend);
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        );
        let font = Font {
            size: look.font.size.map(|size| size * zoom),
            line: look.font.line.map(|line| line * zoom),
            ..look.font.clone()
        };
        let stop = |memory: &Entity<Memory>| {
            let memory = memory.clone();
            move |cx: &mut App| memory.update(cx, |memory, _| memory.drag = None)
        };
        let (starts, moves, scrolls) = (memory.clone(), memory.clone(), memory.clone());
        let (up, up_out) = (stop(&memory), stop(&memory));
        div()
            .id(self.id)
            .test_support()
            .relative()
            .size_full()
            .overflow_hidden()
            .draw_surface(&look.canvas)
            .draw_font(&font)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                starts.update(cx, |memory, _| memory.drag = Some(event.position));
                press(None, window, cx);
            })
            .on_mouse_move(move |event, _, cx| {
                if moves.read(cx).drag.is_none() {
                    return;
                }
                let is_held = event.pressed_button == Some(MouseButton::Left);
                moves.update(cx, |memory, cx| {
                    let last = memory.drag.take();
                    if let Some(last) = last.filter(|_| is_held) {
                        memory.pan += event.position - last;
                        memory.drag = Some(event.position);
                        cx.notify();
                    }
                });
            })
            .on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(cx))
            .on_scroll(move |event, _, cx| {
                cx.stop_propagation();
                let delta = event.delta.pixel_delta(px(20.));
                let at = event.position - bounds.get().origin;
                let zooms = event.modifiers.secondary(cx);
                scrolls.update(cx, |memory, cx| {
                    if zooms {
                        let by = 1. + f32::from(delta.y) / 200.;
                        let new = (memory.zoom * by).clamp(ZOOM.0, ZOOM.1);
                        memory.pan = zoomed(memory.pan, memory.zoom, at, new);
                        memory.zoom = new;
                    } else {
                        memory.pan += delta;
                    }
                    cx.notify();
                });
            })
            .child(drawn_lines.absolute().top_0().left_0().size_full())
            .children(boxes)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px, red};

    use super::{DiagramBox, DiagramLook, Layout, zoomed};

    fn node(title: &'static str, inputs: Vec<DiagramBox>) -> DiagramBox {
        DiagramBox {
            key: title.into(),
            title: title.into(),
            mark: None,
            color: red(),
            mono: false,
            inputs: inputs.into_iter().map(|input| ("".into(), input)).collect(),
        }
    }

    fn look() -> DiagramLook {
        DiagramLook {
            width: px(180.),
            header: px(28.),
            row: px(24.),
            column_gap: px(60.),
            row_gap: px(16.),
            ..DiagramLook::default()
        }
    }

    #[test]
    fn boxes_never_overlap_and_the_result_is_at_the_right() {
        let deep = node("e", vec![node("f", vec![]), node("g", vec![])]);
        let root = node(
            "a",
            vec![
                node("b", vec![node("c", vec![]), node("d", vec![deep])]),
                node("h", vec![]),
            ],
        );
        let look = look();
        let layout = Layout::of(&root, &look);
        assert_eq!((layout.boxes.len(), layout.lines.len()), (8, 7));
        let right = |placed: &super::Placed| placed.x + look.width;
        let bottom = |placed: &super::Placed| placed.y + layout.height(placed.node);
        for (at, a) in layout.boxes.iter().enumerate() {
            assert!(at == 0 || right(a) <= layout.boxes[0].x);
            for b in &layout.boxes[at + 1..] {
                let apart =
                    right(a) <= b.x || right(b) <= a.x || bottom(a) <= b.y || bottom(b) <= a.y;
                assert!(apart, "{} and {}", a.node.key, b.node.key);
            }
        }
    }

    #[test]
    fn a_box_is_in_the_middle_of_what_feeds_it() {
        let root = node(
            "or",
            vec![node("a", vec![]), node("b", vec![]), node("c", vec![])],
        );
        let look = look();
        let layout = Layout::of(&root, &look);
        let middle = |at: usize| layout.boxes[at].y + layout.height(layout.boxes[at].node) / 2.;
        assert_eq!(middle(0), middle(2));
    }

    #[test]
    fn what_is_under_the_pointer_stays_at_a_zoom() {
        let (pan, at) = (point(px(10.), px(20.)), point(px(110.), px(70.)));
        // 100 and 50 from the corner, then twice that.
        let new = zoomed(pan, 1., at, 2.);
        assert_eq!(new, point(px(-90.), px(-30.)));
    }
}
