//! Which control draws a setting, and what the control is given.

mod choice;
mod lists;
mod tags;
mod text;
#[cfg(feature = "widgets")]
mod widgets;

use std::cell::RefCell;
use std::rc::Rc;

use beals_config::{FileType, Hints, KeyPath, Node, Presence, ReadCx, Seg, Shape, Value};
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, IntoElement, SharedString, Window};

use super::items::{Entry, entries, id_of};
use super::pending::FinishPending;
use super::values::{at, child_at, is_same_setting, resolved};
use super::view::find;
use super::{Descriptions, Form, Item, Problem, SaveMode, Section, Tree, TreeOptions};

type Draw = Rc<dyn Fn(&SettingField, &mut Window, &mut App) -> AnyElement>;
type DrawPane = Rc<dyn Fn(&Entity<Form>, &mut Window, &mut App) -> AnyElement>;
type ChangeHints = Rc<dyn Fn(&mut Hints)>;
type DrawRow = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;
type OpenFile = Rc<dyn Fn(&KeyPath, &mut Window, &mut App)>;

/// An app's own controls, hints and rows. Cheap to clone. Without any, each setting has the control of its shape.
///
/// A control is looked for by path ([`Controls::at`]), then by name ([`Controls::named`], for `custom = ".."` in
/// the derive), then by type ([`Controls::for_type`]), then by the kind of shape ([`Controls::for_kind`]), and then
/// the crate's own for the shape. In a path, `*` stands for one key or index: `profiles.*.name`. Of two for the same
/// thing, the later one counts.
///
/// The crate has some by name: `slider` (a number with a range), `password`, `multiline` and `colour` (texts) and
/// `segmented` (a choice). An app's own of the same name wins.
#[derive(Clone, Default)]
pub struct Controls(Rc<Inner>);

#[derive(Clone, Default)]
struct Inner {
    at: Vec<(Pattern, Draw)>,
    named: Vec<(&'static str, Draw)>,
    types: Vec<(&'static str, Draw)>,
    kinds: Vec<(ShapeKind, Draw)>,
    hints: Vec<(Pattern, ChangeHints)>,
    wide: Vec<Pattern>,
    lists: Vec<(Pattern, ListOptions)>,
    rows: Vec<Row>,
    panes: Vec<(String, DrawPane)>,
    badges: Vec<(String, DrawPane)>,
    open_file: Option<OpenFile>,
    #[cfg(feature = "widgets")]
    widgets: bool,
}

/// What the user can do with a list or map of tables, as far as its shape allows it.
#[derive(Clone)]
pub struct ListOptions {
    pub add: bool,
    pub remove: bool,
    pub reorder: bool,
    /// What an item is called, by its value. `None`: by its fields, see `item_title` in the derive.
    pub title: Option<ItemTitle>,
}

/// What a list's item is called, by its value.
pub type ItemTitle = Rc<dyn Fn(&Value) -> String>;

impl Default for ListOptions {
    fn default() -> Self {
        ListOptions {
            add: true,
            remove: true,
            reorder: true,
            title: None,
        }
    }
}

/// A row that isn't a setting.
#[derive(Clone)]
pub(super) struct Row {
    pub section: String,
    pub id: &'static str,
    pub title: SharedString,
    pub draw: DrawRow,
}

impl Controls {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws the crate's own controls with `beals-widgets`, in the style that the app gave those. An app's own
    /// controls still win.
    #[cfg(feature = "widgets")]
    #[must_use]
    pub fn with_widgets(mut self) -> Self {
        self.inner().widgets = true;
        self
    }

    /// The control of the setting at `path`.
    #[must_use]
    pub fn at<E: IntoElement>(
        mut self,
        path: &str,
        draw: impl Fn(&SettingField, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.inner().at.push((Pattern::new(path), any(draw)));
        self
    }

    /// The control of every setting with `custom = "<name>"`.
    #[must_use]
    pub fn named<E: IntoElement>(
        mut self,
        name: &'static str,
        draw: impl Fn(&SettingField, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.inner().named.push((name, any(draw)));
        self
    }

    /// The control of every setting of a type, by the name of the type that derives `FileType`.
    #[must_use]
    pub fn for_type<E: IntoElement>(
        mut self,
        type_name: &'static str,
        draw: impl Fn(&SettingField, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.inner().types.push((type_name, any(draw)));
        self
    }

    /// The control of every setting of this kind, such as each switch. One with `custom = ".."` keeps the control of
    /// that name.
    #[must_use]
    pub fn for_kind<E: IntoElement>(
        mut self,
        kind: ShapeKind,
        draw: impl Fn(&SettingField, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.inner().kinds.push((kind, any(draw)));
        self
    }

    /// Changes the hints of a setting, such as one of a type that the derive isn't on.
    #[must_use]
    pub fn hint(mut self, path: &str, change: impl Fn(&mut Hints) + 'static) -> Self {
        self.inner()
            .hints
            .push((Pattern::new(path), Rc::new(change)));
        self
    }

    /// Puts the control at `path` below its title, over the whole width.
    #[must_use]
    pub fn wide(mut self, path: &str) -> Self {
        self.inner().wide.push(Pattern::new(path));
        self
    }

    /// What the user can do with the list or map at `path`, and what its items are called.
    #[must_use]
    pub fn list(mut self, path: &str, options: ListOptions) -> Self {
        self.inner().lists.push((Pattern::new(path), options));
        self
    }

    /// Adds a row that isn't a setting, such as a secret or a preview, at the end of a section, by
    /// [`Section::id`](super::Section::id). In a section that the settings don't have, it isn't shown, with a warning
    /// in the log.
    #[must_use]
    pub fn row<E: IntoElement>(
        mut self,
        section: &str,
        id: &'static str,
        title: impl Into<SharedString>,
        draw: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.inner().rows.push(Row {
            section: section.to_owned(),
            id,
            title: title.into(),
            draw: Rc::new(move |window, cx| draw(window, cx).into_any_element()),
        });
        self
    }

    /// Docks a pane, such as a preview, beside a section and those inside it. It stays in view while the settings
    /// scroll. In a narrow window it is above them. The page pads it.
    #[must_use]
    pub fn beside<E: IntoElement>(
        mut self,
        section: &str,
        draw: impl Fn(&Entity<Form>, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.inner().panes.push((section.to_owned(), pane(draw)));
        self
    }

    /// Something small after a section's name, such as a connection's state.
    #[must_use]
    pub fn badge<E: IntoElement>(
        mut self,
        section: &str,
        draw: impl Fn(&Entity<Form>, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.inner().badges.push((section.to_owned(), pane(draw)));
        self
    }

    /// What the button of a setting without a control does: it is edited in the file.
    #[must_use]
    pub fn on_open_file(
        mut self,
        open: impl Fn(&KeyPath, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.inner().open_file = Some(Rc::new(open));
        self
    }

    /// The settings of a config type, with these hints. A table that has a control of its own is one item.
    #[must_use]
    pub fn tree(&self, shape: &Shape) -> Tree {
        self.tree_at(shape, &KeyPath::default())
    }

    /// [`Controls::tree`] of what is at `prefix`, such as a list's item.
    #[must_use]
    pub fn tree_at(&self, shape: &Shape, prefix: &KeyPath) -> Tree {
        let Inner {
            at, types, hints, ..
        } = &*self.0;
        let whole = |path: &KeyPath, type_name: Option<&'static str>| {
            at.iter().any(|(pattern, _)| pattern.fits(path))
                || types.iter().any(|(name, _)| type_name == Some(name))
        };
        let change = |path: &KeyPath, changed: &mut Hints| {
            for (_, change) in hints.iter().filter(|(pattern, _)| pattern.fits(path)) {
                change(changed);
            }
        };
        // Else a row for a table with only a secret would have no place.
        // Not "General" in each item of a list.
        let is_root = prefix.0.is_empty();
        let keep =
            |section: &str| (is_root || section != "group:") && self.rows(section).next().is_some();
        let options = TreeOptions {
            whole: Some(&whole),
            hints: Some(&change),
            keep: Some(&keep),
        };
        Tree::with(shape, prefix, &options)
    }

    /// The rows that the app added to a section.
    pub(super) fn rows<'a>(&'a self, section: &'a str) -> impl Iterator<Item = &'a Row> {
        self.0.rows.iter().filter(move |row| row.section == section)
    }

    /// Whether something in the items of this list or map, or in this table of several kinds, is advanced.
    pub(super) fn has_advanced_inside(&self, item: &Item) -> bool {
        self.advanced_within(item, 0)
    }

    fn advanced_within(&self, item: &Item, depth: u8) -> bool {
        let mut path = item.path.clone();
        let shape = match &item.shape {
            Shape::List { item, .. } => {
                path.0.push(Seg::Index(0));
                resolved(item).0
            }
            Shape::Map { value, .. } => {
                path.0.push(Seg::Key("*".to_owned()));
                resolved(value).0
            }
            Shape::Tagged { .. } => item.shape.clone(),
            _ => return false,
        };
        let tables: Vec<Shape> = match shape {
            Shape::Table(_) => vec![shape],
            Shape::Tagged { variants, .. } => {
                let tables = variants.into_iter();
                tables.map(|(_, table)| Shape::Table(table)).collect()
            }
            _ => return false,
        };
        // A type can have a list of itself.
        depth < 4
            && tables.iter().any(|table| {
                let tree = self.tree_at(table, &path);
                tree.items().any(|(_, inner)| {
                    inner.hints.advanced || self.advanced_within(inner, depth + 1)
                })
            })
    }

    /// The rows whose section isn't there.
    pub(super) fn lost_rows(&self, sections: &[Section]) -> impl Iterator<Item = &Row> {
        let rows = self.0.rows.iter();
        rows.filter(|row| find(sections, &row.section).is_none())
    }

    pub(super) fn pane(&self, section: &str) -> Option<&DrawPane> {
        let mut panes = self.0.panes.iter().rev();
        panes.find(|(id, _)| id == section).map(|(_, draw)| draw)
    }

    pub(super) fn badge_of(&self, section: &str) -> Option<&DrawPane> {
        let mut badges = self.0.badges.iter().rev();
        badges.find(|(id, _)| id == section).map(|(_, draw)| draw)
    }

    pub(super) fn list_options(&self, path: &KeyPath) -> ListOptions {
        let mut lists = self.0.lists.iter().rev();
        let own = lists.find(|(pattern, _)| pattern.fits(path));
        own.map(|(_, options)| options.clone()).unwrap_or_default()
    }

    /// What is in the list or map `item`, with the app's own titles.
    pub(super) fn entries(&self, item: &Item, value: &Value) -> Vec<Entry> {
        let mut entries = entries(item, value);
        if let Some(title) = self.list_options(&item.path).title {
            for entry in &mut entries {
                if let Some(value) = at(value, std::slice::from_ref(&entry.at)) {
                    (entry.title, entry.is_titled) = (title(value), true);
                }
            }
        }
        entries
    }

    /// Whether the crate draws `item` as a list with a detail pane.
    pub(super) fn is_list(&self, item: &Item) -> bool {
        let levels = [Level::Path, Level::Name, Level::Type, Level::Kind];
        let own = levels.iter().any(|level| self.own(item, *level).is_some());
        !own && Kind::of_shape(item) == Kind::Items
    }

    /// Whether `beals-widgets` draws the page.
    #[cfg(feature = "widgets")]
    pub(super) fn draws_widgets(&self) -> bool {
        self.0.widgets
    }

    fn inner(&mut self) -> &mut Inner {
        Rc::make_mut(&mut self.0)
    }

    /// The app's control for `item` at this level.
    fn own(&self, item: &Item, level: Level) -> Option<&Draw> {
        fn by_name<'a>(draws: &'a [(&str, Draw)], name: Option<&str>) -> Option<&'a Draw> {
            let mut draws = draws.iter().rev();
            draws
                .find(|(other, _)| name == Some(other))
                .map(|(_, draw)| draw)
        }
        match level {
            Level::Path => {
                let mut at = self.0.at.iter().rev();
                at.find(|(pattern, _)| pattern.fits(&item.path))
                    .map(|(_, draw)| draw)
            }
            Level::Name => by_name(&self.0.named, item.custom),
            Level::Type => by_name(&self.0.types, item.type_name),
            Level::Kind => {
                let kind = ShapeKind::of(&item.shape)?;
                let mut kinds = self.0.kinds.iter().rev();
                kinds
                    .find(|(other, _)| *other == kind)
                    .map(|(_, draw)| draw)
            }
            Level::Shape => None,
        }
    }
}

fn any<E: IntoElement>(draw: impl Fn(&SettingField, &mut Window, &mut App) -> E + 'static) -> Draw {
    Rc::new(move |field, window, cx| draw(field, window, cx).into_any_element())
}

fn pane<E: IntoElement>(
    draw: impl Fn(&Entity<Form>, &mut Window, &mut App) -> E + 'static,
) -> DrawPane {
    Rc::new(move |form, window, cx| draw(form, window, cx).into_any_element())
}

/// `profiles.*.name`: keys and indexes, and `*` for any one of them.
#[derive(Clone)]
struct Pattern(Vec<String>);

impl Pattern {
    fn new(text: &str) -> Pattern {
        Pattern(text.split('.').map(str::to_owned).collect())
    }

    fn fits(&self, path: &KeyPath) -> bool {
        let fits = |(part, seg): (&String, &Seg)| {
            part == "*"
                || match seg {
                    Seg::Key(key) => part == key,
                    Seg::Index(index) => *part == index.to_string(),
                }
        };
        self.0.len() == path.0.len() && self.0.iter().zip(&path.0).all(fits)
    }
}

/// Where the search for a control starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Path,
    Name,
    Type,
    Kind,
    Shape,
}

/// A kind of setting, for [`Controls::for_kind`]. An optional one is of the same kind: its
/// [`Item::presence`](super::Item) tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Bool,
    Int,
    Float,
    Str,
    /// An enum without data.
    Choice,
    /// A list of such enums.
    Choices,
    /// A list of texts or numbers.
    Values,
    /// Any other list, and one whose items each mean something by their place.
    Items,
    /// A table whose keys aren't fixed.
    Map,
    /// An enum with data.
    Tagged,
}

impl ShapeKind {
    /// `None` for a table with a control of its own, and for what can hold anything.
    fn of(shape: &Shape) -> Option<ShapeKind> {
        Some(match shape {
            Shape::Bool => ShapeKind::Bool,
            Shape::Int(_) => ShapeKind::Int,
            Shape::Float(_) => ShapeKind::Float,
            Shape::Str(_) => ShapeKind::Str,
            Shape::Choice { .. } => ShapeKind::Choice,
            Shape::List { fixed: true, .. } => ShapeKind::Items,
            Shape::List { item, .. } => match resolved(item).0 {
                Shape::Choice { .. } => ShapeKind::Choices,
                Shape::Str(_) | Shape::Int(_) | Shape::Float(_) => ShapeKind::Values,
                _ => ShapeKind::Items,
            },
            Shape::Map { .. } => ShapeKind::Map,
            Shape::Tagged { .. } => ShapeKind::Tagged,
            Shape::Table(_) | Shape::OneOf(_) | Shape::Named(..) | Shape::Any => return None,
        })
    }
}

/// The controls that the crate has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Switch,
    /// Not set, on or off.
    OptionalSwitch,
    Number,
    Text,
    Select,
    Checks,
    Tags,
    Slider,
    Password,
    Multiline,
    Segmented,
    Colour,
    /// A list or map of tables.
    Items,
    /// A map of anything else that has a control.
    Pairs,
    /// One table of several kinds.
    Tagged,
    /// There is no control for it.
    InFile,
}

impl Kind {
    fn of_shape(item: &Item) -> Kind {
        match &item.shape {
            Shape::Bool if item.presence == Presence::Optional => Kind::OptionalSwitch,
            Shape::Bool => Kind::Switch,
            Shape::Int(_) | Shape::Float(_) => Kind::Number,
            Shape::Str(_) => Kind::Text,
            Shape::Choice { .. } => Kind::Select,
            // One of a fixed list's items can't be added or removed.
            Shape::List { item, fixed, .. } => match resolved(item).0 {
                Shape::Table(_) | Shape::Tagged { .. } => Kind::Items,
                Shape::Choice { .. } if !fixed => Kind::Checks,
                Shape::Str(_) | Shape::Int(_) | Shape::Float(_) if !fixed => Kind::Tags,
                _ => Kind::InFile,
            },
            Shape::Map { value, .. } => match resolved(value).0 {
                Shape::Table(_) | Shape::Tagged { .. } => Kind::Items,
                Shape::Map { .. } | Shape::OneOf(_) | Shape::Any => Kind::InFile,
                _ => Kind::Pairs,
            },
            Shape::Tagged { .. } => Kind::Tagged,
            _ => Kind::InFile,
        }
    }

    /// The crate's control with this name, if it can draw `shape`.
    fn named(name: &str, shape: &Shape) -> Option<Kind> {
        /// A slider works with `f32`s, which have every whole number up to this one. A number without a range has
        /// that of its type, which mostly goes further.
        const FURTHEST: f64 = 16_777_216.0;
        #[allow(
            clippy::cast_precision_loss,
            reason = "only compared with a smaller number"
        )]
        let furthest = match shape {
            Shape::Int(range) => (*range.start() as f64)
                .abs()
                .max((*range.end() as f64).abs()),
            Shape::Float(range) => range.start().abs().max(range.end().abs()),
            _ => f64::INFINITY,
        };
        match (name, shape) {
            ("slider", _) if furthest <= FURTHEST => Some(Kind::Slider),
            ("password", Shape::Str(_)) => Some(Kind::Password),
            ("multiline", Shape::Str(_)) => Some(Kind::Multiline),
            ("colour", Shape::Str(_)) => Some(Kind::Colour),
            ("segmented", Shape::Choice { .. }) => Some(Kind::Segmented),
            _ => None,
        }
    }

    fn draw(self, field: &SettingField, window: &mut Window, cx: &mut App) -> AnyElement {
        #[cfg(feature = "widgets")]
        if field.controls.draws_widgets()
            && let Some(control) = widgets::draw(self, field, window, cx)
        {
            return control;
        }
        match self {
            Kind::Switch => choice::switch(field, window, cx),
            Kind::OptionalSwitch | Kind::Select => choice::select(field, window, cx),
            Kind::Segmented => choice::segmented(field, window, cx),
            Kind::Checks => choice::checks(field, window, cx),
            Kind::Slider => choice::slider(field, window, cx),
            Kind::Colour => choice::colour(field, window, cx),
            Kind::Number => text::number(field, window, cx),
            Kind::Text => text::text(field, window, cx),
            Kind::Password => text::password(field, window, cx),
            Kind::Multiline => text::multiline(field, window, cx),
            Kind::Tags => tags::tags(field, window, cx),
            Kind::Items => lists::items(field, window, cx),
            Kind::Pairs => lists::pairs(field, window, cx),
            Kind::Tagged => lists::tagged(field, window, cx),
            Kind::InFile => tags::in_file(field, window, cx),
        }
    }
}

/// How the rows inside a control are drawn: as those around it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Look {
    pub descriptions: Descriptions,
    /// Whether advanced settings are shown.
    pub advanced: bool,
}

/// Which item of a list or map a setting is in. An item can move while its control is on the page, and what is typed
/// there must not end up in another one.
pub(super) struct Anchor {
    /// Where the item's index or key is in the path.
    depth: usize,
    /// `None` for a map.
    id_key: Option<&'static str>,
    /// Its id or key. It changes when the user edits that.
    name: RefCell<String>,
}

impl Anchor {
    /// Where the item is in `list` now. `at` is where it was.
    fn find(&self, list: &Value, at: &Seg) -> Option<Seg> {
        let name = &*self.name.borrow();
        match (list, self.id_key) {
            (Value::List(items), Some(key)) => {
                let is_it = |item: &Value| id_of(item, key).as_ref() == Some(name);
                // Two can have the same id while the user is typing one.
                if let Seg::Index(index) = at
                    && items.get(*index).is_some_and(is_it)
                {
                    return Some(at.clone());
                }
                items.iter().position(is_it).map(Seg::Index)
            }
            (Value::Table(entries), None) => {
                let mut keys = entries.iter().map(|(key, _)| key);
                keys.any(|key| key == name).then(|| Seg::Key(name.clone()))
            }
            _ => None,
        }
    }
}

/// One setting, for its control: its value, its default and what is wrong with it.
#[derive(Clone)]
pub struct SettingField {
    form: Entity<Form>,
    item: Rc<Item>,
    pub(super) controls: Controls,
    level: Level,
    /// The items it is in, the outermost first. Not those of lists without ids: there an item is its place.
    inside: Vec<Rc<Anchor>>,
    pub(super) look: Look,
    /// Where the problems are that the rows inside this one show, in the frame that is drawn now.
    pub(super) said: Rc<RefCell<Vec<KeyPath>>>,
}

impl SettingField {
    #[must_use]
    pub fn new(form: &Entity<Form>, item: &Rc<Item>, controls: &Controls) -> Self {
        SettingField {
            form: form.clone(),
            item: item.clone(),
            controls: controls.clone(),
            level: Level::Path,
            inside: Vec::new(),
            look: Look {
                descriptions: Descriptions::default(),
                advanced: true,
            },
            said: Rc::default(),
        }
    }

    /// The setting `item` inside this one, in the list's item that `anchor` says.
    fn child(&self, item: Rc<Item>, anchor: Option<&Rc<Anchor>>) -> SettingField {
        let mut inside = self.inside.clone();
        inside.extend(anchor.cloned());
        SettingField {
            item,
            inside,
            level: Level::Path,
            ..self.clone()
        }
    }

    /// Where the setting is now. `None` if an item that it was in is gone.
    pub(super) fn path(&self, cx: &App) -> Option<KeyPath> {
        let mut path = self.item.path.clone();
        for anchor in &self.inside {
            let list = KeyPath(path.0[..anchor.depth].to_vec());
            let list = self.form.read(cx).get(&list)?;
            path.0[anchor.depth] = anchor.find(&list, &path.0[anchor.depth])?;
        }
        Some(path)
    }

    /// Whether a change at `at` is one of this setting.
    pub(super) fn is_in(&self, at: &KeyPath, cx: &App) -> bool {
        let path = self.path(cx);
        let path = path.as_ref().unwrap_or(&self.item.path);
        path.0.starts_with(&at.0)
    }

    /// Whether the form has this setting at `path` now. Something else can have changed the kind of the table that it was
    /// in, and the new one can have another setting of the same name.
    fn is_at(&self, path: &KeyPath, cx: &App) -> bool {
        let form = self.form.read(cx);
        let draft = form.get(&KeyPath::default());
        let draft = draft.unwrap_or(Value::Table(Vec::new()));
        child_at(form.shape(), &draft, &path.0)
            .is_some_and(|child| is_same_setting(&child.shape, &self.item.shape))
    }

    /// Changes the form at this setting, unless it is gone, or the item that it was in.
    fn change(&self, cx: &mut App, change: impl FnOnce(&mut Form, &KeyPath, &mut Context<Form>)) {
        if let Some(path) = self.path(cx).filter(|path| self.is_at(path, cx)) {
            self.form.update(cx, |form, cx| change(form, &path, cx));
            self.follow_id(&path, cx);
        }
    }

    /// A press on a control need not take the focus, so another one can still have pending input. The user has gone on,
    /// so it is saved with this change.
    fn finish_others(&self, cx: &mut App) {
        if !self.writes_at_once(cx) {
            self.form.update(cx, |_, cx| cx.emit(FinishPending));
        }
    }

    /// After a change to the id of the item that this is in, the item is known by the new one.
    fn follow_id(&self, path: &KeyPath, cx: &App) {
        if let Some(anchor) = self.inside.last()
            && let [Seg::Key(key)] = &path.0[anchor.depth + 1..]
            && anchor.id_key == Some(key)
        {
            let item = KeyPath(path.0[..=anchor.depth].to_vec());
            let item = self.form.read(cx).get(&item);
            if let Some(id) = item.and_then(|item| id_of(&item, key)) {
                *anchor.name.borrow_mut() = id;
            }
        }
    }

    #[must_use]
    pub fn item(&self) -> &Rc<Item> {
        &self.item
    }

    #[must_use]
    pub fn form(&self) -> &Entity<Form> {
        &self.form
    }

    /// The draft's value, or the default. `None` for an optional setting that isn't set.
    #[must_use]
    pub fn value(&self, cx: &App) -> Option<Value> {
        self.form.read(cx).get(&self.path(cx)?)
    }

    pub fn set(&self, value: Value, cx: &mut App) {
        self.change(cx, |form, path, cx| form.set(path, value, cx));
        self.finish_others(cx);
    }

    /// Takes an optional setting out: "Not set".
    pub fn clear(&self, cx: &mut App) {
        self.change(cx, |form, path, cx| form.clear(path, cx));
        self.finish_others(cx);
    }

    /// The value as a `V`. `None` if there is none, or it isn't one.
    #[must_use]
    pub fn read<V: FileType>(&self, cx: &App) -> Option<V> {
        V::from_node(&Node::from_value(&self.value(cx)?), &mut ReadCx::new())
    }

    pub fn write<V: FileType>(&self, value: &V, cx: &mut App) {
        self.set(value.to_value(), cx);
    }

    /// [`SettingField::write`], for a control to keep.
    pub fn writer<V: FileType>(&self) -> impl Fn(&V, &mut App) + 'static {
        let field = self.clone();
        move |value, cx| field.write(value, cx)
    }

    /// Keeps a text that is no value for this setting, with the reason.
    pub fn refuse(&self, text: String, message: String, cx: &mut App) {
        self.change(cx, |form, path, cx| form.refuse(path, text, message, cx));
    }

    /// The text that was refused for this setting itself, not for one inside it, with the reason.
    pub(super) fn refused(&self, cx: &App) -> Option<Problem> {
        let path = self.path(cx)?;
        let mut problems = self.form.read(cx).problems().iter();
        problems
            .find(|problem| problem.path == path && problem.text.is_some())
            .cloned()
    }

    /// Forgets a refused text: it was replaced or deleted.
    pub(super) fn take_back(&self, cx: &mut App) {
        if self.refused(cx).is_some() {
            self.change(cx, |form, path, cx| form.take_back(path, cx));
        }
    }

    #[must_use]
    pub fn problem(&self, cx: &App) -> Option<Problem> {
        self.form.read(cx).problem(&self.path(cx)?).cloned()
    }

    #[must_use]
    pub fn can_reset(&self, cx: &App) -> bool {
        let path = self.path(cx);
        path.is_some_and(|path| self.form.read(cx).can_reset(&path))
    }

    pub fn reset(&self, cx: &mut App) {
        self.change(cx, |form, path, cx| form.reset(path, cx));
        self.finish_others(cx);
    }

    /// Whether it can't be changed. A control then only shows it.
    #[must_use]
    pub fn read_only(&self, cx: &App) -> bool {
        self.form.read(cx).read_only().is_some()
    }

    /// Whether a control writes while the user types or drags, or only when they are done: each write is a save
    /// with [`SaveMode::Each`].
    #[must_use]
    pub fn writes_at_once(&self, cx: &App) -> bool {
        self.form.read(cx).mode() == SaveMode::Draft
    }

    /// An element id of this setting's own, `<part>:<path>`.
    #[must_use]
    pub fn id(&self, part: &'static str) -> ElementId {
        ElementId::Name(format!("{part}:{}", self.item.path).into())
    }

    /// Where a control's own state is kept. Per form too: an app can draw the same setting of another one in its place.
    pub(super) fn state_id(&self, part: &str) -> ElementId {
        let mut path = self.item.path.clone();
        for anchor in self.inside.iter().filter(|anchor| anchor.id_key.is_some()) {
            // The item can move while the user types in it. Its detail pane keeps it apart from the others.
            path.0[anchor.depth] = Seg::Key("*".to_owned());
        }
        let name = format!("{part}:{path}");
        ElementId::NamedInteger(name.into(), self.form.entity_id().as_u64())
    }

    /// The control that applies.
    pub fn control(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let first = SettingField {
            level: Level::Path,
            ..self.clone()
        };
        first.default_control(window, cx)
    }

    /// The control that this setting would have without the one that is being drawn: for one that adds to it.
    pub fn default_control(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        for (level, next) in [
            (Level::Path, Level::Name),
            (Level::Name, Level::Type),
            (Level::Type, Level::Kind),
            (Level::Kind, Level::Shape),
        ] {
            if level < self.level {
                continue;
            }
            if let Some(draw) = self.controls.own(&self.item, level).cloned() {
                let inner = SettingField {
                    level: next,
                    ..self.clone()
                };
                return draw(&inner, window, cx);
            }
            let name = self.item.custom.filter(|_| level == Level::Name);
            if let Some(kind) = name.and_then(|name| Kind::named(name, &self.item.shape)) {
                return kind.draw(self, window, cx);
            }
        }
        Kind::of_shape(&self.item).draw(self, window, cx)
    }

    /// Whether the control goes below the title, over the whole width.
    pub(super) fn is_wide(&self) -> bool {
        let Item {
            path,
            shape,
            custom,
            ..
        } = &*self.item;
        self.controls
            .0
            .wide
            .iter()
            .any(|pattern| pattern.fits(path))
            || match custom {
                Some(_) if self.controls.own(&self.item, Level::Name).is_some() => false,
                custom => matches!(
                    custom
                        .and_then(|name| Kind::named(name, shape))
                        .unwrap_or_else(|| Kind::of_shape(&self.item)),
                    Kind::Multiline
                        | Kind::Checks
                        | Kind::Tags
                        | Kind::Items
                        | Kind::Pairs
                        | Kind::Tagged
                ),
            }
    }

    /// What the button of a setting without a control does.
    fn open_file(&self) -> Option<&OpenFile> {
        self.controls.0.open_file.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use beals_config::{
        FileType, KeyPath, KeyRule, MapOptions, Presence, Seg, Shape, StrRule, Value,
    };
    use gpui_kit::component::button::Button;
    use gpui_kit::{IntoElement, ParentElement, TestAppContext, div};

    use super::{Controls, Kind, Pattern, SettingField, ShapeKind};
    use crate::settings::testing::{Page, both};
    use crate::settings::values::resolved;
    use crate::settings::{Item, SaveMode, Tree, key_path};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    enum Mode {
        #[default]
        Fast,
        Slow,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Point {
        x: i64,
        y: i64,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Shapes {
        on: bool,
        maybe: Option<bool>,
        count: i64,
        ratio: f32,
        name: String,
        mode: Mode,
        modes: Vec<Mode>,
        words: Vec<String>,
        numbers: Vec<i64>,
        #[file(fixed)]
        pair: Vec<i64>,
        points: Vec<Point>,
        #[file(custom = "slider", range = 0..=9)]
        slider: i64,
        #[file(custom = "slider")]
        endless: i64,
        #[file(custom = "password")]
        password: String,
        #[file(custom = "multiline")]
        multiline: String,
        #[file(custom = "colour")]
        colour: String,
        #[file(custom = "segmented")]
        segmented: Mode,
        #[file(custom = "colour")]
        no_colour: i64,
        #[file(custom = "theirs")]
        theirs: Point,
    }

    fn kind(item: &Item) -> Kind {
        let named = item.custom.and_then(|name| Kind::named(name, &item.shape));
        named.unwrap_or_else(|| Kind::of_shape(item))
    }

    #[test]
    fn each_shape_has_its_control() {
        let tree = Tree::new(&Shapes::shape());
        let kinds = tree
            .items()
            .map(|(_, item)| (item.path.to_string(), kind(item)));
        let expected = [
            ("on", Kind::Switch),
            ("maybe", Kind::OptionalSwitch),
            ("count", Kind::Number),
            ("ratio", Kind::Number),
            ("name", Kind::Text),
            ("mode", Kind::Select),
            ("modes", Kind::Checks),
            ("words", Kind::Tags),
            ("numbers", Kind::Tags),
            ("pair", Kind::InFile),
            ("points", Kind::Items),
            ("slider", Kind::Slider),
            // Without a range, a slider has no ends.
            ("endless", Kind::Number),
            ("password", Kind::Password),
            ("multiline", Kind::Multiline),
            ("colour", Kind::Colour),
            ("segmented", Kind::Segmented),
            ("no_colour", Kind::Number),
            ("theirs", Kind::InFile),
        ];
        let expected = expected.map(|(path, kind)| (path.to_owned(), kind));
        assert_eq!(kinds.collect::<Vec<_>>(), expected);
        let any = Item {
            shape: Shape::Any,
            presence: Presence::Optional,
            ..(**tree.items().next().unwrap().1).clone()
        };
        assert_eq!(kind(&any), Kind::InFile);
    }

    #[test]
    fn each_shape_has_its_kind() {
        #[derive(Clone, Debug, PartialEq, FileType)]
        #[file(tag = "kind")]
        enum Data {
            A { a: i64 },
        }
        let list = |item: Shape, fixed| Shape::List {
            item: Box::new(item),
            id_key: None,
            kind_key: None,
            fixed,
            shipped: None,
            variants: None,
        };
        let text = || Shape::Str(StrRule::default());
        let map = Shape::Map {
            keys: KeyRule::ANY,
            value: Box::new(text()),
            options: MapOptions::default(),
        };
        for (shape, kind) in [
            (Shape::Bool, Some(ShapeKind::Bool)),
            (Shape::Int(0..=9), Some(ShapeKind::Int)),
            (Shape::Float(0.0..=1.0), Some(ShapeKind::Float)),
            (text(), Some(ShapeKind::Str)),
            (resolved(&Mode::shape()).0, Some(ShapeKind::Choice)),
            (list(Mode::shape(), false), Some(ShapeKind::Choices)),
            (list(text(), false), Some(ShapeKind::Values)),
            (list(text(), true), Some(ShapeKind::Items)),
            (list(Point::shape(), false), Some(ShapeKind::Items)),
            (map, Some(ShapeKind::Map)),
            (resolved(&Data::shape()).0, Some(ShapeKind::Tagged)),
            (resolved(&Point::shape()).0, None),
            (Shape::Any, None),
        ] {
            assert_eq!(ShapeKind::of(&shape), kind, "{shape:?}");
        }
    }

    #[gpui_kit::test]
    fn a_control_for_a_kind_replaces_all_but_those_with_their_own(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Host {
            a: bool,
            b: Option<bool>,
            at_path: bool,
            #[file(custom = "mine")]
            by_name: bool,
            count: i64,
        }
        let button = |label: &'static str| {
            move |field: &super::SettingField, _: &mut _, _: &mut _| {
                let writes = field.clone();
                Button::new(field.id("control"))
                    .label(format!("{label} {}", field.item().path))
                    .on_click(move |_, _, cx| writes.write(&true, cx))
            }
        };
        let controls = Controls::new()
            .at("at_path", button("path"))
            .named("mine", button("name"))
            .for_kind(ShapeKind::Bool, button("kind"));
        let page = Page::open(&Host::default(), SaveMode::Draft, controls, cx);
        for label in ["kind a", "kind b", "path at_path", "name by_name"] {
            page.click_label(label, cx);
        }
        for path in ["a", "b", "at_path", "by_name"] {
            assert_eq!(page.get(path, cx), Some(Value::Bool(true)), "{path}");
        }
        // The row around it is as ever, and other kinds keep the crate's control.
        page.click("reset:a", cx);
        assert_eq!(page.get("a", cx), Some(Value::Bool(false)));
        page.type_into("Count", "5", cx);
        assert_eq!(page.get("count", cx), Some(Value::Int(5)));
    }

    #[test]
    fn a_star_is_one_key_or_index() {
        let pattern = Pattern::new("profiles.*.name");
        let path = |middle: Vec<Seg>| {
            let mut path = key_path("profiles");
            path.0.extend(middle);
            path.0.push(Seg::Key("name".into()));
            path
        };
        assert!(pattern.fits(&path(vec![Seg::Index(3)])));
        assert!(pattern.fits(&path(vec![Seg::Key("a.b".into())])));
        assert!(!pattern.fits(&path(vec![])));
        assert!(!pattern.fits(&path(vec![Seg::Index(0), Seg::Index(1)])));
        assert!(Pattern::new("profiles.3.name").fits(&path(vec![Seg::Index(3)])));
        assert!(!pattern.fits(&KeyPath::default()));
    }

    /// It works with `f32`s, which leave out whole numbers from 2^24 on.
    #[test]
    fn a_slider_can_have_every_number_of_its_range() {
        let slider = |shape| Kind::named("slider", &shape) == Some(Kind::Slider);
        assert!(slider(Shape::Int(-16_777_216..=0)));
        assert!(slider(Shape::Float(0.0..=1.0)));
        assert!(!slider(Shape::Int(100_000_000..=100_000_010)));
        assert!(!slider(Shape::Int(-100_000_010..=-100_000_000)));
        assert!(!slider(Shape::Float(1e8..=1e8 + 10.0)));
    }

    /// A name that nothing has, or that can't draw the setting, leaves it the control of its shape.
    #[gpui_kit::test]
    fn a_name_without_a_control_leaves_the_room_of_the_shapes(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Host {
            #[file(custom = "slider")]
            words: Vec<String>,
            #[file(custom = "nobodys")]
            points: Vec<Point>,
            #[file(custom = "nobodys")]
            count: i64,
            #[file(custom = "mine")]
            own: Vec<String>,
        }
        for controls in both() {
            let controls = controls.named("mine", |_, _, _| div());
            let page = Page::open(&Host::default(), SaveMode::Draft, controls.clone(), cx);
            let tree = controls.tree(&Host::shape());
            let wide = tree
                .items()
                .map(|(_, item)| SettingField::new(&page.form, item, &controls).is_wide());
            assert_eq!(wide.collect::<Vec<_>>(), [true, true, false, false]);
        }
    }

    #[test]
    fn a_table_with_a_control_is_one_item() {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Host {
            a: Point,
            b: Point,
        }
        let paths = |controls: Controls| -> Vec<String> {
            let tree = controls.tree(&Host::shape());
            tree.items()
                .map(|(_, item)| item.path.to_string())
                .collect()
        };
        assert_eq!(paths(Controls::new()), ["a.x", "a.y", "b.x", "b.y"]);
        let one = Controls::new().at("a", |_, _, _| div());
        assert_eq!(paths(one), ["a", "b.x", "b.y"]);
        let typed = Controls::new().for_type("Point", |_, _, _| div());
        assert_eq!(paths(typed), ["a", "b"]);
        let hidden = Controls::new().hint("*.x", |hints| hints.hidden = true);
        assert_eq!(paths(hidden), ["a.y", "b.y"]);
    }

    /// Path beats name beats type beats kind beats shape, and each can draw the next one inside it.
    #[gpui_kit::test]
    fn a_control_can_add_to_the_next_one_down(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Host {
            #[file(custom = "mine")]
            mode: Mode,
        }
        let drawn = Rc::new(RefCell::new(Vec::new()));
        let draw = |level: &'static str| {
            let drawn = drawn.clone();
            move |field: &super::SettingField, window: &mut _, cx: &mut _| {
                drawn.borrow_mut().push(level);
                div()
                    .child(field.default_control(window, cx))
                    .into_any_element()
            }
        };
        let controls = Controls::new()
            .for_kind(ShapeKind::Choice, draw("kind"))
            .for_type("Mode", draw("type"))
            .named("mine", draw("first of two"))
            .named("mine", draw("name"))
            .at("mode", draw("path"));
        let page = Page::open(&Host::default(), SaveMode::Draft, controls, cx);
        drawn.borrow_mut().clear();
        page.draw(cx);
        assert_eq!(drawn.borrow()[..4], ["path", "name", "type", "kind"]);
        assert!(page.has("control:mode", cx), "the shape's own is inside");
    }
}
