//! Menus, under a button and at a right click.

use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{
    DeferredPopover, GlobalState, POPUP_PRIORITY, PopoverState, Selectable, TestSupportExt,
    layer_priority,
};
use gpui_kit::component::Icon;
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, AnyElement, App, AvailableSpace, Bounds, Context, Edges, ElementId, Entity,
    FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Point,
    RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window,
    anchored, canvas, deferred, div, point, px,
};

use crate::around::Around;
use crate::middle_scroll::with_middle_scroll;
use crate::popover::tell_later;
use crate::press::is_press;
use crate::rows::{Step, by_letter};
use crate::select::line;
use crate::style::Drawn;
use crate::{Kind, LineLook, Look, Looks, Popover, Side, State, Surface, style};

type Action = Rc<dyn Fn(&mut Window, &mut App)>;
type Change = Box<dyn FnOnce(&mut MenuLook)>;
type OnOpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type Entries = Rc<dyn Fn(&mut App) -> Vec<MenuEntry>>;

/// Between a menu and the window's edge.
const MARGIN: Pixels = px(8.);

#[derive(Clone, Debug)]
pub struct MenuLook {
    pub list: Surface,
    /// Between the trigger and the menu.
    pub gap: Pixels,
    pub min_width: Pixels,
    pub max_width: Option<Pixels>,
    /// Else as high as the window lets it be. More rows scroll.
    pub max_height: Option<Pixels>,
    /// With more rows than this, a menu is at most this high, and half as high as the window.
    pub long: Option<(usize, Pixels)>,
    /// Whether a menu that scrolls has a scrollbar.
    pub scrollbar: bool,
    /// By the kind of the item. The lit row has the hover face, also when the keys are on it.
    pub row: Looks<Look>,
    /// Between rows.
    pub row_gap: Pixels,
    pub line: LineLook,
    /// Whether the labels of a menu with an icon anywhere are all in line.
    pub icon_column: bool,
    /// At the end of a row with a menu of its own: its icon, size and colour.
    pub chevron: (SharedString, Pixels, Option<gpui_kit::Hsla>),
    /// Between the label and that, in place of the row's gap.
    pub chevron_gap: Pixels,
    /// Between a menu and the one that its row opens.
    pub sub_gap: Pixels,
}

/// What a menu shows. Ids are made from the labels, so those of one menu differ.
#[derive(Clone)]
pub enum MenuEntry {
    Item(MenuItem),
    /// A row that opens a menu of its own.
    Sub {
        label: SharedString,
        icon: Option<Icon>,
        entries: Rc<[MenuEntry]>,
    },
    Line,
}

impl MenuEntry {
    pub fn sub(label: impl Into<SharedString>, entries: Vec<MenuEntry>) -> Self {
        MenuEntry::Sub {
            label: label.into(),
            icon: None,
            entries: entries.into(),
        }
    }

    fn label(&self) -> Option<&SharedString> {
        match self {
            MenuEntry::Item(MenuItem { label, .. }) | MenuEntry::Sub { label, .. } => Some(label),
            MenuEntry::Line => None,
        }
    }

    fn icon(&self) -> Option<&Icon> {
        match self {
            MenuEntry::Item(MenuItem { icon, .. }) | MenuEntry::Sub { icon, .. } => icon.as_ref(),
            MenuEntry::Line => None,
        }
    }

    fn sub_entries(&self) -> Option<&Rc<[MenuEntry]>> {
        match self {
            MenuEntry::Sub { entries, .. } => Some(entries),
            MenuEntry::Item(_) | MenuEntry::Line => None,
        }
    }

    fn can(&self) -> bool {
        match self {
            MenuEntry::Item(item) => !item.off,
            MenuEntry::Sub { .. } => true,
            MenuEntry::Line => false,
        }
    }
}

impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> Self {
        MenuEntry::Item(item)
    }
}

#[derive(Clone)]
pub struct MenuItem {
    label: SharedString,
    icon: Option<Icon>,
    kind: Kind,
    off: bool,
    action: Action,
}

impl MenuItem {
    /// The menu is closed by the time `action` runs, so it can open a dialog.
    pub fn new(
        label: impl Into<SharedString>,
        action: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        MenuItem {
            label: label.into(),
            icon: None,
            kind: Kind::DEFAULT,
            off: false,
            action: Rc::new(action),
        }
    }

    #[must_use]
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// One of [`MenuLook::row`].
    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// Shown, but not to be chosen.
    #[must_use]
    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }
}

/// What an open menu keeps between frames.
struct Memory {
    /// Made when it opened.
    entries: Option<Rc<[MenuEntry]>>,
    /// The lit row, and in it the lit row of its own menu, and so on. A menu is open while its row is lit.
    path: Vec<usize>,
    /// Of each open menu, the first one first.
    scrolls: Vec<ScrollHandle>,
    focus: FocusHandle,
    /// Of a right click, in the element.
    at: Point<Pixels>,
    /// Where the open menus are, the first one first.
    places: Vec<Bounds<Pixels>>,
    /// While a row's menu is open: a click in it isn't one outside of the popover.
    nested: Option<DeferredPopover>,
}

impl Memory {
    fn new(cx: &mut Context<Self>) -> Self {
        Memory {
            entries: None,
            path: Vec::new(),
            scrolls: vec![ScrollHandle::new()],
            focus: cx.focus_handle(),
            at: Point::default(),
            places: Vec::new(),
            nested: None,
        }
    }

    fn open(&mut self, entries: Vec<MenuEntry>, by_keys: bool, cx: &mut Context<Self>) {
        let entries: Rc<[MenuEntry]> = entries.into();
        self.path.clear();
        self.scrolls = vec![ScrollHandle::new()];
        if by_keys {
            self.path.extend(Step::First.from(None, &can(&entries)));
        }
        self.entries = Some(entries).filter(|entries| !entries.is_empty());
        self.watch(cx);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.entries = None;
        self.nested = None;
        cx.notify();
    }

    fn light(&mut self, path: Vec<usize>, cx: &mut Context<Self>) {
        if self.path != path {
            // The menu of another row starts at its top.
            let same = self.path.iter().zip(&path).take_while(|(a, b)| a == b);
            self.scrolls.truncate(same.count() + 1);
            self.scrolls.resize_with(path.len() + 1, ScrollHandle::new);
            self.path = path;
            self.watch(cx);
            cx.notify();
        }
    }

    /// Closes the menus from this depth on.
    fn cut(&mut self, depth: usize, cx: &mut Context<Self>) {
        if self.path.len() > depth {
            let path = self.path[..depth].to_vec();
            self.light(path, cx);
        }
    }

    fn watch(&mut self, cx: &mut Context<Self>) {
        let lit = self.path.first();
        let entries = self.entries.as_ref();
        let opened = lit.and_then(|row| entries?.get(*row)?.sub_entries());
        match (opened.is_some(), self.nested.is_some()) {
            (true, false) => self.nested = Some(GlobalState::register_deferred_popover(cx)),
            (false, _) => self.nested = None,
            (true, true) => {}
        }
    }

    /// The entries of the menu that the last lit row is in, and that row.
    fn level(&self) -> Option<(Rc<[MenuEntry]>, Option<usize>)> {
        let mut entries = self.entries.clone()?;
        let Some((last, before)) = self.path.split_last() else {
            return Some((entries, None));
        };
        for row in before {
            entries = entries.get(*row)?.sub_entries()?.clone();
        }
        Some((entries, Some(*last)))
    }

    /// Brings the lit row into view, after a key.
    fn scroll(&self) {
        if let Some(row) = self.path.last() {
            self.scrolls[self.path.len() - 1].scroll_to_item(*row);
        }
    }

    /// Lights `row` in the menu that the last lit row is in.
    fn step(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        let mut path = self.path.clone();
        path.pop();
        path.extend(row);
        self.light(path, cx);
        self.scroll();
    }

    fn enter(&mut self, entries: &[MenuEntry], cx: &mut Context<Self>) {
        let mut path = self.path.clone();
        path.extend(Step::First.from(None, &can(entries)));
        self.light(path, cx);
        self.scroll();
    }
}

fn can(entries: &[MenuEntry]) -> Vec<bool> {
    entries.iter().map(MenuEntry::can).collect()
}

/// A menu that opens at a trigger, mostly a [`Button`](crate::Button).
#[derive(IntoElement)]
pub struct Menu<T: Selectable + IntoElement + 'static> {
    id: ElementId,
    trigger: T,
    entries: Entries,
    side: Side,
    at_end: bool,
    on_open_change: Option<OnOpenChange>,
    change: Option<Change>,
}

impl<T: Selectable + IntoElement + 'static> Menu<T> {
    /// `entries` runs when it opens.
    pub fn new(
        id: impl Into<ElementId>,
        trigger: T,
        entries: impl Fn(&mut App) -> Vec<MenuEntry> + 'static,
    ) -> Self {
        Menu {
            id: id.into(),
            trigger,
            entries: Rc::new(entries),
            side: Side::Below,
            at_end: false,
            on_open_change: None,
            change: None,
        }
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

    /// The menu opened or closed, in whatever way. The closing comes after the action of an item.
    #[must_use]
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl FnOnce(&mut MenuLook) + 'static) -> Self {
        self.change = Some(Box::new(change));
        self
    }
}

impl<T: Selectable + IntoElement + 'static> RenderOnce for Menu<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let memory = window.use_keyed_state(self.id.clone(), cx, |_, cx| Memory::new(cx));
        let mut look = style(cx).menu.clone();
        if let Some(change) = self.change {
            change(&mut look);
        }
        let look = Rc::new(look);
        popover(
            self.id,
            &memory,
            look.clone(),
            Some(self.entries),
            self.on_open_change,
            cx,
        )
        .gap(look.gap)
        .side(self.side)
        .when(self.at_end, Popover::at_end)
        .trigger(self.trigger)
    }
}

/// `element` opens a menu at a right click, and at Shift+F10 while the focus is in it. `entries` runs when it opens.
/// The menu of an element inside wins over its parent's. The element needs an id if there can be several from the same
/// line of code.
#[track_caller]
pub fn with_context_menu<E>(
    element: E,
    entries: impl Fn(&mut App) -> Vec<MenuEntry> + 'static,
) -> impl IntoElement
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    ContextMenu {
        element,
        entries: Rc::new(entries),
        caller: *Location::caller(),
    }
}

#[derive(IntoElement)]
struct ContextMenu<E: InteractiveElement + ParentElement + Styled + IntoElement + 'static> {
    element: E,
    entries: Entries,
    caller: Location<'static>,
}

impl<E: InteractiveElement + ParentElement + Styled + IntoElement + 'static> RenderOnce
    for ContextMenu<E>
{
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = match self.element.interactivity().element_id.clone() {
            Some(id) => ElementId::NamedChild(id.into(), "context-menu".into()),
            None => ElementId::CodeLocation(self.caller),
        };
        let memory = window.use_keyed_state(id.clone(), cx, |_, cx| Memory::new(cx));
        let look = Rc::new(style(cx).context_menu.clone());

        let bounds = Rc::new(Cell::new(Bounds::default()));
        let opens = {
            let (memory, entries) = (memory.clone(), self.entries);
            Rc::new(move |at, by_keys, window: &mut Window, cx: &mut App| {
                let (memory, entries) = (memory.clone(), entries.clone());
                // After an open one has closed at the same click.
                window.defer(cx, move |_, cx| {
                    let entries = entries(cx);
                    memory.update(cx, |memory, cx| {
                        memory.at = at;
                        memory.open(entries, by_keys, cx);
                    });
                });
            })
        };
        let (clicked, pressed) = (opens.clone(), opens);
        let (at_click, at_press) = (bounds.clone(), bounds.clone());

        let spot = memory.read(cx).at;
        let menu = popover(id, &memory, look, None, None, cx)
            .gap(px(0.))
            .absolute()
            .left(spot.x)
            .top(spot.y)
            .trigger(Spot);
        if self.element.style().position.is_none() {
            self.element = self.element.relative();
        }
        let element = self
            .element
            .on_action(move |_: &ShowContextMenu, window, cx| {
                let corner = point(px(0.), at_press.get().size.height);
                pressed(corner, true, window, cx);
            })
            .child(
                canvas(move |now, _, _| bounds.set(now), |_, (), _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .child(menu);
        Around::on_right(element, move |at, window, cx| {
            clicked(at - at_click.get().origin, false, window, cx);
        })
    }
}

/// Where a right click was.
#[derive(IntoElement)]
struct Spot;

impl Selectable for Spot {
    fn selected(self, _: bool) -> Self {
        self
    }

    fn is_selected(&self) -> bool {
        false
    }
}

impl RenderOnce for Spot {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().size_0()
    }
}

/// The popover of a menu. With `entries` its trigger opens it.
fn popover(
    id: ElementId,
    memory: &Entity<Memory>,
    look: Rc<MenuLook>,
    entries: Option<Entries>,
    on_open_change: Option<OnOpenChange>,
    cx: &App,
) -> Popover {
    let id = Arc::new(id);
    let opened = memory.read(cx).entries.clone();
    let focus = memory.read(cx).focus.clone();
    let (changed, memory) = (memory.clone(), memory.clone());
    let tell = tell_later(on_open_change);
    Popover::new(ElementId::NamedChild(id.clone(), "popover".into()))
        .bare()
        .focus(&focus)
        .open(opened.is_some())
        .on_open_change_at_once(move |open, window, cx| match (&entries, open) {
            (Some(entries), true) => {
                let entries = entries(cx);
                let by_keys = window.last_input_was_keyboard();
                changed.update(cx, |memory, cx| memory.open(entries, by_keys, cx));
                if changed.read(cx).entries.is_some() {
                    tell(true, window, cx);
                }
            }
            // Without entries it never opened.
            _ if changed.read(cx).entries.is_some() => {
                changed.update(cx, Memory::close);
                tell(false, window, cx);
            }
            _ => {}
        })
        .content_with(move |popover, window, cx| {
            div().children(opened.map(|entries| {
                let level = Level {
                    id,
                    entries,
                    before: Vec::new(),
                    look,
                    memory,
                    popover: popover.clone(),
                };
                level.root(window, cx)
            }))
        })
}

/// One menu: the first, or that of a row.
#[derive(Clone)]
struct Level {
    id: Arc<ElementId>,
    entries: Rc<[MenuEntry]>,
    /// The rows that lead here.
    before: Vec<usize>,
    look: Rc<MenuLook>,
    memory: Entity<Memory>,
    popover: Entity<PopoverState>,
}

impl Level {
    /// With the keys of all of them.
    fn root(self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let (memory, popover) = (self.memory.clone(), self.popover.clone());
        let focus = memory.read(cx).focus.clone();
        div()
            .id("keys")
            .track_focus(&focus)
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if on_key(&memory, &popover, event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(self.draw(window, cx))
    }

    fn draw(self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let look = self.look.clone();
        let depth = self.before.len();
        let path = self.memory.read(cx).path.clone();
        let scroll = self.memory.read(cx).scrolls.get(depth).cloned();
        let lit = path.get(depth).copied();
        let column = look.icon_column && self.entries.iter().any(|entry| entry.icon().is_some());
        let most = window.viewport_size().height - 2. * MARGIN;
        let most = look.max_height.map_or(most, |height| height.min(most));
        let most = match look.long {
            Some((rows, height)) if self.entries.len() > rows => {
                most.min(height).min(window.viewport_size().height / 2.)
            }
            _ => most,
        };
        let rows: Vec<AnyElement> = (0..self.entries.len())
            .map(|at| self.row(at, lit == Some(at), column))
            .collect();
        let (memory, pressed) = (self.memory.clone(), self.memory);
        let menu = div()
            .id(ElementId::NamedChild(self.id, "menu".into()))
            .test_support()
            .role(Role::Menu)
            .occlude()
            .flex()
            .flex_col()
            .gap(look.row_gap)
            .draw_surface(&look.list)
            .min_w(look.min_width)
            .when_some(look.max_width, Styled::max_w)
            .max_h(most)
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .when(depth > 0, |menu| {
                menu.on_mouse_down_out(move |event, _, cx| {
                    pressed.update(cx, |memory, cx| {
                        // The menus that this one's rows opened are outside of it.
                        let mut after = memory.places.iter().skip(depth);
                        if !after.any(|at| at.contains(&event.position)) {
                            memory.cut(depth - 1, cx);
                        }
                    });
                })
            })
            .children(rows);
        let menu = match &scroll {
            Some(scroll) => with_middle_scroll(menu, scroll, window, cx),
            None => menu.overflow_y_scroll(),
        };
        let place = canvas(
            move |bounds, _, cx| {
                memory.update(cx, |memory, _| {
                    memory.places.truncate(depth);
                    memory.places.push(bounds);
                });
            },
            |_, (), _, _| {},
        );
        div()
            .relative()
            .child(place.absolute().top_0().left_0().size_full())
            .child(menu)
            .when_some(scroll.filter(|_| look.scrollbar), |menu, scroll| {
                menu.vertical_scrollbar(&scroll)
            })
    }

    fn row(&self, at: usize, is_lit: bool, column: bool) -> AnyElement {
        let (look, entry) = (&self.look, &self.entries[at]);
        let Some(label) = entry.label().cloned() else {
            return line(&look.line).into_any_element();
        };
        let kind = match entry {
            MenuEntry::Item(item) => item.kind,
            MenuEntry::Sub { .. } | MenuEntry::Line => Kind::DEFAULT,
        };
        let row = look.row.get(kind);
        let gap = row.shape.gap;
        let face = row.face(State {
            hover: is_lit,
            disabled: !entry.can(),
            ..State::default()
        });
        let id = ElementId::NamedChild(self.id.clone(), label.clone());
        let icon = match entry.icon().cloned() {
            Some(icon) => Some(icon.when_some(face.icon, Styled::text_color)),
            None => column.then(Icon::empty),
        };
        let text = div().flex_1().min_w_0().truncate().child(label.clone());

        let mut path = self.before.clone();
        path.push(at);
        let depth = self.before.len();
        let (moved, left) = (self.memory.clone(), self.memory.clone());
        let (own, over) = (path.clone(), path.clone());
        let can = entry.can();
        let sub = entry.sub_entries().cloned();
        let has_sub = sub.is_some();
        let on_click = match entry {
            MenuEntry::Item(item) if can => {
                let (popover, action) = (self.popover.clone(), item.action.clone());
                Some(Rc::new(move |window: &mut Window, cx: &mut App| {
                    popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                    action(window, cx);
                }) as Action)
            }
            MenuEntry::Sub { .. } => {
                let (memory, path) = (self.memory.clone(), path.clone());
                Some(Rc::new(move |_: &mut Window, cx: &mut App| {
                    memory.update(cx, |memory, cx| memory.light(path.clone(), cx));
                }) as Action)
            }
            _ => None,
        };

        div()
            .id(id.clone())
            .test_support()
            .role(Role::MenuItem)
            .aria_label(label)
            .when(has_sub, |row| row.aria_expanded(is_lit))
            .when(is_lit, |row| row.aria_active_descendant())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .whitespace_nowrap()
            .draw_shape(&row.shape)
            .draw_face(&face)
            .gap(row.shape.gap)
            .on_mouse_move(move |_, _, cx| {
                moved.update(cx, |memory, cx| match can {
                    true => memory.light(own.clone(), cx),
                    false => memory.cut(depth, cx),
                });
            })
            .on_hover(move |hovered, window, cx| {
                // The menu of a row stays while the pointer goes there.
                if !hovered && !has_sub && !window.last_input_was_keyboard() {
                    left.update(cx, |memory, cx| {
                        if memory.path == over {
                            memory.cut(depth, cx);
                        }
                    });
                }
            })
            .when_some(on_click, |row, action| {
                row.on_click(move |_, window, cx| action(window, cx))
            })
            .children(icon.map(|icon| icon.size(row.shape.icon).flex_none()))
            .child(text)
            .when(has_sub, |row| {
                let (path, side, color) = look.chevron.clone();
                let icon = Icon::empty().path(path).size(side).flex_none();
                let icon = icon.ml(look.chevron_gap - gap);
                row.child(icon.when_some(color, Styled::text_color))
            })
            .when_some(sub.filter(|_| is_lit), |row, entries| {
                row.child(attached(Level {
                    id: Arc::new(id),
                    entries,
                    before: path,
                    ..self.clone()
                }))
            })
            .into_any_element()
    }
}

/// A menu next to its row, with its first row in line with it.
fn attached(level: Level) -> impl IntoElement {
    let look = level.look.clone();
    let (padding, border) = (look.list.padding, look.list.border_width);
    let priority = layer_priority(POPUP_PRIORITY + 1 + level.before.len());
    canvas(
        move |row, window, cx| {
            let target = row.extend(Edges {
                top: padding.top + border,
                bottom: padding.bottom + border,
                left: padding.left + border + look.sub_gap,
                right: padding.right + border + look.sub_gap,
            });
            let menu = anchored()
                .attach(target, Anchor::TopRight)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(Edges::all(MARGIN))
                .child(level.draw(window, cx));
            let mut menu = deferred(menu).with_priority(priority).into_any_element();
            menu.prepaint_as_root(row.origin, AvailableSpace::min_size(), window, cx);
            menu
        },
        |_, mut menu, window, cx| menu.paint(window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn on_key(
    memory: &Entity<Memory>,
    popover: &Entity<PopoverState>,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some((entries, lit)) = memory.read(cx).level() else {
        return false;
    };
    let typed = &event.keystroke;
    if let Some(step) = Step::of(&typed.key) {
        let row = step.from(lit, &can(&entries));
        memory.update(cx, |memory, cx| memory.step(row, cx));
        return true;
    }
    if event.is_held && is_press(&typed.key) {
        // Of the press that opened it.
        return true;
    }
    let entry = lit.and_then(|row| entries.get(row));
    match (typed.key.as_str(), entry) {
        ("left", _) => memory.update(cx, |memory, cx| {
            memory.cut((memory.path.len().max(2)) - 1, cx);
        }),
        ("right" | "enter" | "space", Some(MenuEntry::Sub { entries, .. })) => {
            memory.update(cx, |memory, cx| memory.enter(entries, cx));
        }
        ("enter" | "space", Some(MenuEntry::Item(item))) if !item.off => {
            popover.update(cx, |popover, cx| popover.dismiss(window, cx));
            (item.action)(window, cx);
        }
        ("right" | "enter" | "space", _) => {}
        _ => {
            let rows = entries.iter().enumerate().filter(|(_, entry)| entry.can());
            let labels = rows.filter_map(|(at, entry)| Some((at, entry.label()?.as_ref())));
            let Some(row) = by_letter(typed, lit, labels) else {
                return false;
            };
            memory.update(cx, |memory, cx| memory.step(Some(row), cx));
        }
    }
    true
}
