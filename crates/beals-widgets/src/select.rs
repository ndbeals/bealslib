//! One value of a list that opens under a field.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::actions::Confirm;
use gpui_kit::base::{PopoverState, Selectable, TestTextExt};
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState, MoveDown, MoveUp};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, Bounds, BoxShadow, Context, Div, Edges, ElementId, Entity, FocusHandle,
    Focusable, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Pixels, RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, TestSupportExt, Window, canvas, div, point, px, rems,
};

use crate::dialog::{ENTER_AS_KEY, bind_enter_as_key};
use crate::dimmed::is_dimmed;
use crate::middle_scroll::with_middle_scroll;
use crate::popover::tell_later;
use crate::rows::{Step, by_letter};
use crate::style::{Drawn, focus_ring};
use crate::{Face, FocusRing, Kind, Look, Popover, Side, State, Surface, TextLook, style};

type OnChange<V> = Rc<dyn Fn(V, &mut Window, &mut App)>;
type Action = Rc<dyn Fn(&mut Window, &mut App)>;
type OnOpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type Change = Rc<dyn Fn(&mut SelectLook)>;
type Custom<V> = Rc<dyn Fn(SharedString) -> V>;

/// Between a list and the window's edge.
const MARGIN: Pixels = px(8.);

/// A line between rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineLook {
    pub color: Hsla,
    pub margin: Edges<Pixels>,
}

/// A dot of the app's colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DotLook {
    pub size: Pixels,
    /// To what follows it in the field.
    pub gap: Pixels,
    /// The field's left padding when it has one, if that is another.
    pub left: Option<Pixels>,
    /// How far it glows in its colour.
    pub glow: Pixels,
}

/// The search field over a list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchLook {
    /// It has the selected face while it has the focus.
    pub field: Look,
    pub margin: Edges<Pixels>,
    pub icon: Option<SharedString>,
    pub placeholder: Option<Hsla>,
    /// The placeholder's text, if it isn't "Filter…". A select that takes typed text has another.
    pub hint: Option<SharedString>,
    /// Whether it has a button that empties it.
    pub clears: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectLook {
    /// The field. Its icon is the chevron's, and [`Shape::gap`](crate::Shape::gap) is between all in it.
    pub trigger: Look,
    /// Over the field's face while the list is open.
    pub open: Face,
    /// The placeholder's text. Else as a value's.
    pub placeholder: Option<Hsla>,
    /// Of [`Select::prefix`].
    pub prefix: TextLook,
    pub dot: DotLook,
    pub chevron: Option<SharedString>,
    pub list: Surface,
    /// Between the field and the list.
    pub gap: Pixels,
    pub min_width: Pixels,
    /// Whether the list gets wider than the field for its rows.
    pub grows: bool,
    /// Of the rows, without the search field. More of them scroll.
    pub max_height: Pixels,
    /// Whether a list that scrolls has a scrollbar.
    pub scrollbar: bool,
    pub search: SearchLook,
    /// A list with more rows than this can always be searched.
    pub search_over: Option<usize>,
    /// The value's row has the selected face. If the keys' face is the same, only while no other row is lit.
    pub row: Look,
    /// Over the face of the row that the keys are on.
    pub keys: Face,
    /// Whether the first row that a search finds has that face too. Enter takes it either way.
    pub lights_first: bool,
    /// An icon at the end of the value's row, with its size.
    pub check: Option<(SharedString, Pixels)>,
    pub detail: TextLook,
    pub badge: Surface,
    pub heading: TextLook,
    /// Whether headings are in capitals.
    pub heading_capitals: bool,
    pub line: LineLook,
    /// Above the first row of a list with an [`Entry::Line`] in it, also at its start, where no line is drawn.
    pub divided_top: Pixels,
    /// Shown instead of rows if a search finds none, with [`SelectLook::empty_icon`] in the text's place.
    pub empty: TextLook,
    pub empty_icon: Option<(SharedString, Pixels)>,
    /// Of [`Select::footer`].
    pub footer: Look,
}

/// A row of a [`Select`].
#[derive(Clone)]
pub struct Row<V> {
    pub value: V,
    /// Also a part of its id.
    pub label: SharedString,
    pub icon: Option<Icon>,
    pub dot: Option<Hsla>,
    /// Under the label, with the look of a detail. It can take several lines.
    pub doc: Option<SharedString>,
    /// Dim text at the end. A search looks at it too.
    pub detail: Option<SharedString>,
    pub badge: Option<SharedString>,
    /// Its label's font family, in a list of fonts.
    pub family: Option<SharedString>,
    /// Shown, but not to be chosen.
    pub off: bool,
}

impl<V> Row<V> {
    pub fn new(value: V, label: impl Into<SharedString>) -> Self {
        Row {
            value,
            label: label.into(),
            icon: None,
            dot: None,
            doc: None,
            detail: None,
            badge: None,
            family: None,
            off: false,
        }
    }

    fn matches(&self, query: &str) -> bool {
        let has = |text: &SharedString| text.to_lowercase().contains(query);
        has(&self.label) || self.detail.as_ref().is_some_and(has)
    }
}

#[derive(Clone)]
#[expect(clippy::large_enum_variant, reason = "nearly all are rows")]
pub enum Entry<V> {
    Row(Row<V>),
    Line,
    Heading(SharedString),
}

impl<V> Entry<V> {
    pub fn new(value: V, label: impl Into<SharedString>) -> Self {
        Entry::Row(Row::new(value, label))
    }

    fn row(&self) -> Option<&Row<V>> {
        match self {
            Entry::Row(row) => Some(row),
            Entry::Line | Entry::Heading(_) => None,
        }
    }
}

impl<V> From<Row<V>> for Entry<V> {
    fn from(row: Row<V>) -> Self {
        Entry::Row(row)
    }
}

/// The places of the entries that a search shows: no heading without rows, and lines only between rows.
fn found<V>(entries: &[Entry<V>], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut found = Vec::new();
    let (mut line, mut heading) = (None, None);
    for (ix, entry) in entries.iter().enumerate() {
        match entry {
            Entry::Line => (line, heading) = (Some(ix), None),
            Entry::Heading(_) => heading = Some(ix),
            Entry::Row(row) if query.is_empty() || row.matches(&query) => {
                let line = line.take().filter(|_| !found.is_empty());
                found.extend(line.into_iter().chain(heading.take()));
                found.push(ix);
            }
            Entry::Row(_) => {}
        }
    }
    found
}

/// What a select keeps between frames.
struct Memory {
    open: bool,
    /// The lit row, among those shown.
    row: Option<usize>,
    /// Whether the keys lit it, not the pointer.
    by_keys: bool,
    query: Option<(Entity<InputState>, Subscription)>,
    text: SharedString,
    scroll: ScrollHandle,
    field: FocusHandle,
    list: FocusHandle,
    /// Where the field is.
    place: Bounds<Pixels>,
    /// Where the open list is, once it has been measured.
    side: Option<Side>,
    /// Of the rows, where there is less room than they need.
    max_height: Option<Pixels>,
}

impl Memory {
    fn new(cx: &mut Context<Self>) -> Self {
        Memory {
            open: false,
            row: None,
            by_keys: false,
            query: None,
            text: SharedString::default(),
            scroll: ScrollHandle::new(),
            field: cx.focus_handle(),
            list: cx.focus_handle(),
            place: Bounds::default(),
            side: None,
            max_height: None,
        }
    }

    /// The search field, else the list.
    fn focus(&self, cx: &App) -> FocusHandle {
        match &self.query {
            Some((query, _)) => query.focus_handle(cx),
            None => self.list.clone(),
        }
    }

    fn open(
        &mut self,
        row: Option<usize>,
        searches: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open = true;
        (self.side, self.max_height) = (None, None);
        self.row = row;
        self.by_keys = window.last_input_was_keyboard();
        self.text = SharedString::default();
        self.scroll = ScrollHandle::new();
        if let Some(row) = row {
            self.scroll.scroll_to_item(row);
        }
        self.query = searches.then(|| {
            let query = cx.new(|cx| InputState::new(window, cx));
            let typing = cx.observe(&query, |this, query, cx| {
                let text = SharedString::from(query.read(cx).value().to_string());
                if this.text != text {
                    this.text = text;
                    this.row = None;
                    this.scroll.scroll_to_item(0);
                }
                cx.notify();
            });
            (query, typing)
        });
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.query = None;
        cx.notify();
    }

    /// Puts a list of this height where there is room for it: on the other side if it doesn't fit on the wanted one,
    /// and with fewer rows in view if it fits on neither.
    fn fit(&mut self, height: Pixels, wanted: Side, gap: Pixels, window: &Window) {
        let room = |side| {
            let room = match side {
                Side::Below => window.viewport_size().height - self.place.bottom(),
                Side::Above => self.place.top(),
            };
            room - gap - MARGIN
        };
        let other = match wanted {
            Side::Below => Side::Above,
            Side::Above => Side::Below,
        };
        let side = match height > room(wanted) && room(other) > room(wanted) {
            true => other,
            false => wanted,
        };
        let over = height - room(side);
        if over > px(0.) {
            let rows = self.scroll.bounds().size.height;
            self.max_height = Some((rows - over).max(px(0.)));
            if let Some(row) = self.row {
                self.scroll.scroll_to_item(row);
            }
        }
        self.side = Some(side);
    }

    fn light(&mut self, row: Option<usize>, by_keys: bool, cx: &mut Context<Self>) {
        if (self.row, self.by_keys) == (row, by_keys) {
            return;
        }
        (self.row, self.by_keys) = (row, by_keys);
        if let Some(row) = row.filter(|_| by_keys) {
            self.scroll.scroll_to_item(row);
        }
        cx.notify();
    }
}

/// One value of a list. The caller passes the new one back in; what is open and searched for is kept here.
#[derive(IntoElement)]
pub struct Select<V: Clone + PartialEq + 'static> {
    id: ElementId,
    entries: Vec<Entry<V>>,
    value: Option<V>,
    kind: Kind,
    name: Option<SharedString>,
    placeholder: SharedString,
    prefix: Option<SharedString>,
    dot: Option<Hsla>,
    searchable: bool,
    list_width: Option<Pixels>,
    side: Side,
    fill: bool,
    disabled: bool,
    custom: Option<Custom<V>>,
    footer: Option<(SharedString, Option<Icon>, Action)>,
    on_open_change: Option<OnOpenChange>,
    on_change: Option<OnChange<V>>,
    change: Option<Change>,
}

impl<V: Clone + PartialEq + 'static> Select<V> {
    pub fn new(
        id: impl Into<ElementId>,
        entries: impl IntoIterator<Item = impl Into<Entry<V>>>,
        value: Option<V>,
    ) -> Self {
        Select {
            id: id.into(),
            entries: entries.into_iter().map(Into::into).collect(),
            value,
            kind: Kind::DEFAULT,
            name: None,
            placeholder: "Select…".into(),
            prefix: None,
            dot: None,
            searchable: false,
            list_width: None,
            side: Side::Below,
            fill: false,
            disabled: false,
            custom: None,
            footer: None,
            on_open_change: None,
            on_change: None,
            change: None,
        }
    }

    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// For screen readers: what the value is of.
    #[must_use]
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Shown while no entry has the value.
    #[must_use]
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// A small label in the field, before the value.
    #[must_use]
    pub fn prefix(mut self, text: impl Into<SharedString>) -> Self {
        self.prefix = Some(text.into());
        self
    }

    /// A dot before the value.
    #[must_use]
    pub fn dot(mut self, color: Option<Hsla>) -> Self {
        self.dot = color;
        self
    }

    #[must_use]
    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    /// Else the field's width.
    #[must_use]
    pub fn list_width(mut self, width: Pixels) -> Self {
        self.list_width = Some(width);
        self
    }

    #[must_use]
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    /// As wide as its container.
    #[must_use]
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Also takes text that no row has, typed in the search field.
    #[must_use]
    pub fn custom(mut self, value: impl Fn(SharedString) -> V + 'static) -> Self {
        self.custom = Some(Rc::new(value));
        self
    }

    /// A row under the others that does something else: "New profile".
    #[must_use]
    pub fn footer(
        mut self,
        label: impl Into<SharedString>,
        icon: Option<Icon>,
        action: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.footer = Some((label.into(), icon, Rc::new(action)));
        self
    }

    /// The list opened or closed, in whatever way. An app can get new entries at the opening. The closing comes after
    /// `on_change`.
    #[must_use]
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Given the chosen value, also if it is the value already. The list is closed by then.
    #[must_use]
    pub fn on_change(mut self, handler: impl Fn(V, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Changes the look of this one only.
    #[must_use]
    pub fn look(mut self, change: impl Fn(&mut SelectLook) + 'static) -> Self {
        self.change = Some(Rc::new(change));
        self
    }
}

impl<V: Clone + PartialEq + 'static> RenderOnce for Select<V> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut look = style(cx).select.get(self.kind).clone();
        if let Some(change) = &self.change {
            change(&mut look);
        }
        if is_dimmed() {
            look.trigger.disabled.opacity = None;
        }
        let memory = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            bind_enter_as_key(cx);
            Memory::new(cx)
        });

        let rows = self.entries.iter().filter_map(Entry::row);
        let chosen = self.value.as_ref().and_then(|value| {
            let mut rows = rows.clone();
            rows.find(|row| row.value == *value)
        });
        let over = look.search_over.is_some_and(|most| rows.count() > most);
        let searches = self.searchable || self.custom.is_some() || over;
        let shown = found(&self.entries, "");
        let start = self.value.as_ref().and_then(|value| {
            let is_it = |ix: &usize| {
                let row = self.entries[*ix].row();
                row.is_some_and(|row| row.value == *value && !row.off)
            };
            shown.iter().position(is_it)
        });
        let tell = tell_later(self.on_open_change);

        let trigger = Trigger {
            id: self.id.clone(),
            text: chosen.map_or(self.placeholder, |row| row.label.clone()),
            is_value: chosen.is_some(),
            family: chosen.and_then(|row| row.family.clone()),
            name: self.name.clone(),
            prefix: self.prefix,
            dot: self.dot,
            fill: self.fill,
            disabled: self.disabled,
            open: false,
            look: look.clone(),
            memory: memory.clone(),
        };
        if self.disabled {
            // An open list closes, as its popover isn't drawn.
            return trigger.into_any_element();
        }

        let list = List {
            id: Arc::new(self.id.clone()),
            entries: self.entries,
            value: self.value,
            name: self.name,
            width: self.list_width,
            side: self.side,
            custom: self.custom,
            footer: self.footer,
            on_change: self.on_change,
            memory: memory.clone(),
            look: look.clone(),
        };
        let focus = memory.read(cx).focus(cx);
        let is_open = memory.read(cx).open;
        let side = memory.read(cx).side.unwrap_or(self.side);
        Popover::new(ElementId::NamedChild(Arc::new(self.id), "popover".into()))
            .bare()
            .gap(look.gap)
            .side(side)
            .focus(&focus)
            .open(is_open)
            .on_open_change_at_once(move |open, window, cx| {
                if open {
                    memory.update(cx, |memory, cx| memory.open(start, searches, window, cx));
                    // The search field is new.
                    memory.read(cx).focus(cx).focus(window, cx);
                } else {
                    memory.update(cx, Memory::close);
                }
                tell(open, window, cx);
            })
            .when(self.fill, Styled::w_full)
            .trigger(trigger)
            .content_with(move |popover, window, cx| list.draw(popover, window, cx))
            .into_any_element()
    }
}

#[derive(IntoElement)]
struct Trigger {
    id: ElementId,
    text: SharedString,
    is_value: bool,
    family: Option<SharedString>,
    name: Option<SharedString>,
    prefix: Option<SharedString>,
    dot: Option<Hsla>,
    fill: bool,
    disabled: bool,
    open: bool,
    look: SelectLook,
    memory: Entity<Memory>,
}

impl Selectable for Trigger {
    fn selected(mut self, selected: bool) -> Self {
        self.open = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.open
    }
}

impl RenderOnce for Trigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = self.look;
        let mut shape = look.trigger.shape.clone();
        if let Some(left) = look.dot.left.filter(|_| self.dot.is_some()) {
            shape.padding.left = left;
        }
        let state = State {
            disabled: self.disabled,
            ..State::default()
        };
        let mut face = look.trigger.face(state);
        if self.open {
            face = look.open.over(&face);
        }
        let mut over = look.trigger.face(State {
            hover: true,
            ..state
        });
        let focus = self.memory.read(cx).field.clone();
        let always = shape.focus.as_ref().is_some_and(|ring| ring.always);
        let shows = |ring: &FocusRing| ring.shows(&focus, window);
        let ringed = shape.focus.as_ref().is_some_and(shows) || (always && self.open);
        if ringed {
            for face in [&mut face, &mut over] {
                FocusRing::on_border(&shape, face);
            }
        }

        let color = match self.is_value {
            true => None,
            false => look.placeholder,
        };
        let text = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .when_some(color, Styled::text_color)
            .when_some(self.family, Styled::font_family)
            .child(self.text.clone());
        let chevron = look.chevron.map(|path| {
            let icon = Icon::empty().path(path).size(shape.icon).flex_none();
            icon.when_some(face.icon, Styled::text_color)
        });
        let measure = {
            let memory = self.memory;
            canvas(
                move |bounds, _, cx| {
                    memory.update(cx, |memory, cx| {
                        let is_new = memory.place.size.width != bounds.size.width;
                        memory.place = bounds;
                        if is_new && memory.open {
                            cx.notify();
                        }
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let border = shape.border;
        // The canvas measures inside the border.
        let measure = measure
            .top(-border.top)
            .left(-border.left)
            .right(-border.right)
            .w_auto();
        div()
            .id(self.id)
            .test_support()
            .role(Role::ComboBox)
            .aria_expanded(self.open)
            .aria_value(self.text)
            .when_some(self.name, |field, name| field.aria_label(name))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .when(shape.shrinks, |field| field.flex_shrink(1.).min_w_0())
            .when(self.fill, Styled::w_full)
            .draw_shape(&shape)
            .draw_face(&face)
            .gap(shape.gap)
            .when(!self.disabled, |field| {
                let own = focus.clone();
                field
                    .when(!self.open, |field| {
                        field.hover(|style| style.draw_face(&over))
                    })
                    .track_focus(&focus.tab_stop(true))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        // Or the focus leaves a text field for good.
                        window.prevent_default();
                        if always {
                            own.focus(window, cx);
                        }
                    })
                    .on_key_down(move |event, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "up" | "down")
                            && !event.keystroke.modifiers.modified()
                        {
                            cx.stop_propagation();
                            // As Enter: its popover opens it.
                            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
                        }
                    })
            })
            .children(self.dot.map(|color| {
                let dot = dot(&look.dot, color);
                dot.mr(look.dot.gap - shape.gap)
            }))
            .children(self.prefix.map(|text| look.prefix.draw(text)))
            .child(text)
            .children(chevron)
            .child(measure)
            .when(ringed, |field| field.children(focus_ring(&shape)))
    }
}

fn dot(look: &DotLook, color: Hsla) -> Div {
    let glow = BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: look.glow,
        spread_radius: px(0.),
        inset: false,
    };
    div()
        .flex_none()
        .size(look.size)
        .rounded_full()
        .bg(color)
        .when(look.glow > px(0.), |dot| dot.shadow(vec![glow]))
}

#[derive(Clone, Copy)]
enum Key {
    Step(Step),
    Enter,
}

type OnKey = Rc<dyn Fn(Key, &mut Window, &mut App)>;

/// The open list.
struct List<V> {
    id: Arc<ElementId>,
    entries: Vec<Entry<V>>,
    value: Option<V>,
    name: Option<SharedString>,
    width: Option<Pixels>,
    side: Side,
    custom: Option<Custom<V>>,
    footer: Option<(SharedString, Option<Icon>, Action)>,
    on_change: Option<OnChange<V>>,
    memory: Entity<Memory>,
    look: SelectLook,
}

impl<V: Clone + PartialEq + 'static> List<V> {
    fn child(&self, name: impl Into<SharedString>) -> ElementId {
        ElementId::NamedChild(self.id.clone(), name.into())
    }

    /// Adds the typed text as a row, unless there is one with it.
    fn add_custom(&mut self, typed: &str) -> Option<usize> {
        let (typed, custom) = (typed.trim(), self.custom.as_ref()?);
        let is_it = |row: &Row<V>| row.label.to_lowercase() == typed.to_lowercase();
        if typed.is_empty() || self.entries.iter().filter_map(Entry::row).any(is_it) {
            return None;
        }
        let value = custom(typed.to_owned().into());
        let label = format!("Use “{typed}”");
        self.entries.push(Entry::new(value, label));
        Some(self.entries.len() - 1)
    }

    fn draw(
        mut self,
        popover: &Entity<PopoverState>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<V> {
        let memory = self.memory.read(cx);
        let (text, by_keys) = (memory.text.clone(), memory.by_keys);
        let (scroll, focus) = (memory.scroll.clone(), memory.list.clone());
        let (width, mut lit) = (memory.place.size.width, memory.row);
        let (is_placed, most) = (memory.side.is_some(), memory.max_height);
        let query = memory.query.as_ref().map(|(query, _)| query.clone());

        let mut shown = found(&self.entries, &text);
        let custom = self.add_custom(&text);
        shown.extend(custom);

        let close: Action = {
            let popover = popover.clone();
            Rc::new(move |window, cx| popover.update(cx, |popover, cx| popover.dismiss(window, cx)))
        };
        // What each row does, and the footer after them.
        let mut actions: Vec<Option<Action>> = Vec::with_capacity(shown.len() + 1);
        for ix in &shown {
            let row = self.entries[*ix].row().filter(|row| !row.off);
            actions.push(row.map(|row| {
                let (close, handler) = (close.clone(), self.on_change.clone());
                let value = row.value.clone();
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    close(window, cx);
                    if let Some(handler) = &handler {
                        handler(value.clone(), window, cx);
                    }
                }) as Action
            }));
        }
        if let Some((_, _, action)) = &self.footer {
            let (close, action) = (close.clone(), action.clone());
            actions.push(Some(Rc::new(move |window, cx| {
                close(window, cx);
                action(window, cx);
            })));
        }
        let can: Vec<bool> = actions.iter().map(Option::is_some).collect();
        lit = lit.filter(|row| can.get(*row) == Some(&true));
        // Not the footer.
        let first = can[..shown.len()].iter().position(|can| *can);
        let is_value = |ix: &usize| {
            let row = self.entries[*ix].row();
            row.is_some_and(|row| self.value.as_ref() == Some(&row.value))
        };
        let value = shown.iter().position(is_value).filter(|row| can[*row]);
        // Enter takes the first row that a search finds.
        let searched = lit.is_none() && !text.trim().is_empty();
        if searched {
            lit = first;
        }
        let by_keys = by_keys || searched;
        let takes = lit;
        if searched && !self.look.lights_first {
            lit = None;
        }

        let on_key: OnKey = {
            let (memory, actions) = (self.memory.clone(), actions.clone());
            Rc::new(move |key, window, cx| match key {
                Key::Step(step) => {
                    let row = step.from(lit, &can);
                    memory.update(cx, |memory, cx| memory.light(row, true, cx));
                }
                Key::Enter => {
                    let action = takes
                        .or(value)
                        .or(first)
                        .and_then(|row| actions[row].clone());
                    if let Some(action) = action {
                        action(window, cx);
                    }
                }
            })
        };

        let rows = self.rows(&shown, custom, &actions, lit, by_keys);
        let is_empty = shown.is_empty();
        let mut entries = self.entries.iter();
        let has_line = entries.any(|entry| matches!(entry, Entry::Line));
        let options = div()
            .id(self.child("options"))
            .test_support()
            .role(Role::ListBox)
            .when_some(self.name.clone(), |list, name| list.aria_label(name))
            .flex()
            .flex_col()
            .when(!is_empty && has_line, |list| list.pt(self.look.divided_top))
            .max_h(most.unwrap_or(self.look.max_height))
            .children(rows)
            .when(is_empty, |list| list.child(self.nothing()));
        let options = with_middle_scroll(options, &scroll, window, cx);
        let options = div()
            .relative()
            .flex()
            .flex_col()
            .child(options)
            .when(self.look.scrollbar, |list| list.vertical_scrollbar(&scroll));
        let footer = self.footer.as_ref().map(|(label, icon, _)| {
            let (id, look) = (self.child("+footer"), &self.look.footer);
            let at = shown.len();
            let row = self.row(id, look, at, false, &actions, lit, by_keys, false);
            let icon = icon.clone().map(|icon| {
                let icon = icon.size(look.shape.icon).flex_none();
                icon.when_some(look.rest.icon, Styled::text_color)
            });
            let label = div().flex_1().whitespace_nowrap().child(label.clone());
            div()
                .child(line(&self.look.line))
                .child(row.children(icon).child(label))
        });

        let look = &self.look;
        let search = query.map(|query| self.search(&query, window, cx));
        let letters: Vec<(usize, SharedString)> = shown
            .iter()
            .enumerate()
            .filter_map(|(at, ix)| Some((at, self.entries[*ix].row()?)))
            .filter(|(_, row)| !row.off)
            .map(|(at, row)| (at, row.label.clone()))
            .collect();
        let (up, down, enter) = (on_key.clone(), on_key.clone(), on_key.clone());
        let lists = self.memory.clone();
        let measure = {
            let (memory, wanted, gap) = (self.memory.clone(), self.side, look.gap);
            let border = 2. * look.list.border_width;
            canvas(
                move |bounds, window, cx| {
                    if memory.read(cx).side.is_none() {
                        memory.update(cx, |memory, cx| {
                            memory.fit(bounds.size.height + border, wanted, gap, window);
                            // Not in the middle of a frame.
                            let memory = cx.entity();
                            cx.defer(move |cx| memory.update(cx, |_, cx| cx.notify()));
                        });
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        div()
            .id(self.child("list"))
            .test_support()
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_col()
            .draw_surface(&look.list)
            // Where it goes isn't known in its first frame.
            .when(!is_placed, |list| list.opacity(0.))
            .map(|list| match (self.width, look.grows) {
                (Some(width), _) => list.w(width),
                (None, true) => {
                    let list = list.min_w(width.max(look.min_width));
                    list.max_w(window.viewport_size().width - 2. * MARGIN)
                }
                (None, false) => list.w(width.max(look.min_width)),
            })
            // A click on a heading doesn't take the focus from the search.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            // The search field has its own meaning for these.
            .capture_action(move |_: &MoveUp, window, cx| {
                cx.stop_propagation();
                up(Key::Step(Step::Up), window, cx);
            })
            .capture_action(move |_: &MoveDown, window, cx| {
                cx.stop_propagation();
                down(Key::Step(Step::Down), window, cx);
            })
            .key_context(ENTER_AS_KEY)
            .capture_key_down(move |event, window, cx| {
                if event.keystroke.key != "enter" {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                // A held one is of the press that opened it.
                if !event.is_held {
                    enter(Key::Enter, window, cx);
                }
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if !focus.is_focused(window) {
                    return;
                }
                let typed = &event.keystroke;
                if let Some(step) = Step::of(&typed.key) {
                    on_key(Key::Step(step), window, cx);
                } else if typed.key == "space" {
                    if !event.is_held {
                        on_key(Key::Enter, window, cx);
                    }
                } else {
                    let labels = letters.iter().map(|(at, label)| (*at, label.as_ref()));
                    let Some(row) = by_letter(typed, lit, labels) else {
                        return;
                    };
                    lists.update(cx, |memory, cx| memory.light(Some(row), true, cx));
                }
                cx.stop_propagation();
            })
            .children(search)
            .child(options)
            .children(footer)
            .child(measure)
    }

    fn rows(
        &self,
        shown: &[usize],
        custom: Option<usize>,
        actions: &[Option<Action>],
        lit: Option<usize>,
        by_keys: bool,
    ) -> Vec<gpui_kit::AnyElement> {
        let look = &self.look;
        let one_light = look.keys == look.row.selected;
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let rows = shown.iter().enumerate().map(|(at, ix)| {
            let row = match &self.entries[*ix] {
                Entry::Line => return line(&look.line).into_any_element(),
                Entry::Heading(text) => {
                    let text = match look.heading_capitals {
                        true => text.to_uppercase().into(),
                        false => text.clone(),
                    };
                    let heading = look.heading.draw(text);
                    return heading.whitespace_nowrap().into_any_element();
                }
                Entry::Row(row) => row,
            };
            let nth = seen.entry(row.label.as_ref()).or_default();
            *nth += 1;
            let id = match (custom == Some(*ix), *nth) {
                (true, _) => self.child("+custom"),
                (false, 1) => self.child(row.label.clone()),
                (false, nth) => self.child(format!("{}#{nth}", row.label)),
            };
            let is_value = self.value.as_ref() == Some(&row.value);
            let moved = one_light && lit.is_some_and(|lit| lit != at);
            let face = look.row.face(State {
                selected: is_value && !moved,
                disabled: row.off,
                ..State::default()
            });
            let icon = row.icon.clone().map(|icon| {
                let icon = icon.size(look.row.shape.icon).flex_none();
                icon.when_some(face.icon, Styled::text_color)
            });
            let label = div()
                .flex_1()
                .min_w_0()
                .when_some(row.family.clone(), Styled::font_family)
                .child(div().truncate().child(row.label.clone()))
                .children(row.doc.clone().map(|doc| {
                    // A list grows with its rows, but a long one takes more lines instead.
                    let doc = look.detail.draw(doc);
                    doc.whitespace_normal().max_w(rems(20.))
                }));
            let detail = row.detail.clone().map(|text| look.detail.draw(text));
            let badge = row.badge.clone().map(|text| {
                let badge = div().flex_none().whitespace_nowrap();
                badge.draw_surface(&look.badge).child(text)
            });
            let check = look.check.clone().map(|(path, side)| {
                let icon = Icon::empty().path(path).size(side).flex_none();
                icon.when(!is_value, Styled::invisible)
            });
            self.row(id, &look.row, at, is_value, actions, lit, by_keys, moved)
                .children(row.dot.map(|color| dot(&look.dot, color)))
                .children(icon)
                .child(label)
                .children(detail)
                .children(badge)
                .children(check)
                .into_any_element()
        });
        rows.collect()
    }

    /// The box of a row, lit by the pointer or the keys.
    #[expect(clippy::too_many_arguments, reason = "a row and what is around it")]
    fn row(
        &self,
        id: ElementId,
        look: &Look,
        at: usize,
        selected: bool,
        actions: &[Option<Action>],
        lit: Option<usize>,
        by_keys: bool,
        moved: bool,
    ) -> impl ParentElement + IntoElement + use<V> {
        let action = actions[at].clone();
        let is_lit = lit == Some(at);
        let mut face = look.face(State {
            hover: is_lit,
            selected: selected && !moved,
            disabled: action.is_none(),
            ..State::default()
        });
        if is_lit && by_keys {
            face = self.look.keys.clone().over(&face);
        }
        let (moved, left) = (self.memory.clone(), self.memory.clone());
        div()
            .id(id)
            .test_support()
            .role(Role::ListBoxOption)
            .aria_selected(selected)
            .when(is_lit, |row| row.aria_active_descendant())
            .flex()
            .flex_none()
            .items_center()
            .whitespace_nowrap()
            .draw_shape(&look.shape)
            .draw_face(&face)
            .gap(look.shape.gap)
            .when_some(action, |row, action| {
                row.on_click(move |_, window, cx| action(window, cx))
                    .on_mouse_move(move |_, _, cx| {
                        moved.update(cx, |memory, cx| memory.light(Some(at), false, cx));
                    })
                    .on_hover(move |over, window, cx| {
                        // Rows that scroll away by the keys leave the light alone.
                        if !over && !window.last_input_was_keyboard() {
                            left.update(cx, |memory, cx| {
                                if memory.row == Some(at) && !memory.by_keys {
                                    memory.light(None, false, cx);
                                }
                            });
                        }
                    })
            })
    }

    fn nothing(&self) -> Div {
        match &self.look.empty_icon {
            None => self.look.empty.draw("No matches").whitespace_nowrap(),
            Some((path, side)) => {
                let icon = Icon::empty().path(path.clone()).size(*side);
                self.look.empty.around().flex().justify_center().child(icon)
            }
        }
    }

    fn search(&self, query: &Entity<InputState>, window: &Window, cx: &App) -> Div {
        let look = &self.look.search;
        let face = look.field.face(State {
            selected: query.focus_handle(cx).is_focused(window),
            ..State::default()
        });
        let size = look.field.shape.font.size;
        let hint = match self.custom {
            Some(_) => "Filter or type a value…",
            None => look.hint.as_deref().unwrap_or("Filter…"),
        }
        .to_owned();
        let hint = query.read(cx).value().is_empty().then(|| {
            div()
                .absolute()
                .inset_0()
                // Over the field's own room too, before it is cut.
                .right(-look.field.shape.padding.right)
                .flex()
                .items_center()
                .when_some(look.placeholder, Styled::text_color)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(hint.clone())
                        .test_text(hint),
                )
        });
        let icon = look.icon.clone().map(|path| {
            let icon = Icon::empty().path(path).size(look.field.shape.icon);
            let icon = icon.flex_none();
            icon.when_some(face.icon, Styled::text_color)
        });
        let input = Input::new(query)
            .appearance(false)
            .cleanable(look.clears)
            .p_0()
            .when_some(size, Styled::text_size);
        let input = div().relative().flex_1().min_w_0().child(input);
        div()
            .flex()
            .flex_none()
            .items_center()
            .mt(look.margin.top)
            .mr(look.margin.right)
            .mb(look.margin.bottom)
            .ml(look.margin.left)
            .draw_shape(&look.field.shape)
            .draw_face(&face)
            .gap(look.field.shape.gap)
            .children(icon)
            .child(input.children(hint))
    }
}

pub(crate) fn line(look: &LineLook) -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .mt(look.margin.top)
        .mr(look.margin.right)
        .mb(look.margin.bottom)
        .ml(look.margin.left)
        .bg(look.color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<Entry<u8>> {
        let mut detailed = Row::new(3, "Speakers");
        detailed.detail = Some("auto".into());
        vec![
            Entry::Heading("Empty".into()),
            Entry::Line,
            Entry::Heading("Mics".into()),
            Entry::new(1, "Yeti"),
            Entry::new(2, "Webcam"),
            Entry::Line,
            Entry::Heading("Outputs".into()),
            detailed.into(),
            Entry::Line,
        ]
    }

    #[test]
    fn a_search_leaves_no_heading_or_line_alone() {
        let entries = entries();
        assert_eq!(found(&entries, ""), [2, 3, 4, 5, 6, 7]);
        assert_eq!(found(&entries, " YET "), [2, 3]);
        // By the detail.
        assert_eq!(found(&entries, "auto"), [6, 7]);
        assert_eq!(found(&entries, "e"), [2, 3, 4, 5, 6, 7]);
        assert!(found(&entries, "zzz").is_empty());
    }
}
