//! A whole settings page.

use std::rc::Rc;

use beals_config::KeyPath;
use gpui_kit::base::{ElementExt, TestSupportExt, TestTextExt};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, Context, ElementId, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyBinding, MouseButton, NavigationDirection, ParentElement,
    Pixels, Point, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, WeakEntity, Window, div, point, px,
};
#[cfg(feature = "widgets")]
use gpui_kit::{Div, component::Side};

use super::controls::Row;
use super::filter::{self, Filter, Found};
use super::header::header;
use super::items::Entry;
#[cfg(feature = "widgets")]
use super::layouts::spoken;
use super::layouts::{flat, problem_icon};
use super::row::{Around, extra_row, icon_slot, next_row, row_with};
use super::save_bar::save_bar;
use super::search::Query;
use super::{
    Controls, Form, FormEvent, Item, Layout, Open, Options, SearchStyle, Section, SettingField,
};

gpui_kit::actions!(settings, [Save, Find, ClearSearch, FirstMatch, Back]);

const CONTEXT: &str = "SettingsView";

/// Binds the keys of the settings pages: Ctrl+S saves, Ctrl+F searches, Escape ends the search. In
/// [`Layout::DrillDown`], Alt+Left and Escape go back. Without it only the keys are missing, but
/// `Controls::with_widgets` needs it, or a style of the app's own.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-s", Save, Some(CONTEXT)),
        KeyBinding::new("ctrl-f", Find, Some(CONTEXT)),
        KeyBinding::new("escape", ClearSearch, Some(CONTEXT)),
        KeyBinding::new("alt-left", Back, Some(CONTEXT)),
    ]);
    #[cfg(feature = "widgets")]
    beals_widgets::init(cx);
}

/// A settings page for a [`Form`], in the layout that its [`Options`] say.
///
/// Leaving it with unsaved changes is the app's question to ask: [`Form::is_dirty`].
pub struct SettingsView {
    pub(super) form: Entity<Form>,
    controls: Controls,
    options: Options,
    /// All there are.
    sections: Rc<Vec<Section>>,
    /// What the search and the switches leave of them.
    shown: Rc<Vec<Section>>,
    /// The same in one list, the best first.
    pub(super) results: Rc<Vec<Found>>,
    pub(super) search: Entity<InputState>,
    query: Query,
    advanced: bool,
    only_changed: bool,
    /// What counts as changed: what was when the switch went on, and has been since. A row that is reset then stays
    /// where it is.
    kept: Vec<KeyPath>,
    /// The [`Section::id`] of the current one.
    pub(super) at: String,
    /// Where the user was, while a search or "Only changed" keeps them from there.
    home: Option<String>,
    /// Whether any setting is advanced, also inside a list's items.
    has_advanced: bool,
    /// Advanced is on only to show what was asked for, and there is no switch to end that.
    peeked: bool,
    /// Set by a jump, until it is drawn: what is at the top until then doesn't count.
    pub(super) jumped: bool,
    pub(super) scroll: ScrollHandle,
    /// The top sections that are unfolded, the last opened last.
    pub(super) open: Vec<String>,
    /// Of the bar of tabs.
    pub(super) tabs: ScrollHandle,
    /// Where the pages of [`Layout::DrillDown`] were scrolled to when they were left, by section.
    places: Vec<(String, Point<Pixels>)>,
    pub(super) returned: Option<Returned>,
    focus: FocusHandle,
    /// Whether the focus is in the view, in the frame that is being drawn.
    has_focus: bool,
    reveal: Option<Reveal>,
    _subscriptions: [Subscription; 4],
}

/// The row of the section that was just left, to focus.
#[derive(Clone)]
pub(super) struct Returned {
    pub section: String,
    /// Around the row.
    pub focus: FocusHandle,
}

/// A setting to bring into view and to focus.
#[derive(Clone)]
struct Reveal {
    path: KeyPath,
    /// Around its control.
    focus: FocusHandle,
}

impl SettingsView {
    /// Sets the form's [`SaveMode`](super::SaveMode) from the options.
    pub fn new(
        form: &Entity<Form>,
        controls: Controls,
        options: impl Into<Options>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let options = options.into();
        form.update(cx, |form, _| form.set_save_mode(options.save));
        let sections = controls.tree(form.read(cx).shape()).sections;
        for row in controls.lost_rows(&sections) {
            tracing::warn!(
                row = row.id,
                section = row.section,
                "no such section for the app's row"
            );
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let subscriptions = [
            cx.observe(form, |view, _, cx| {
                // During a search the row would go while a name that it found is typed over.
                if view.only_changed && view.query.is_empty() {
                    view.refilter(cx);
                }
                cx.notify();
            }),
            cx.subscribe(form, |view, _, event, cx| {
                // A search finds a list by its items too.
                if matches!(event, FormEvent::Reloaded(_)) && !view.query.is_empty() {
                    view.refilter(cx);
                }
            }),
            cx.subscribe_in(&search, window, |view, _, event, window, cx| match event {
                InputEvent::Change => view.searched(cx),
                InputEvent::PressEnter { .. } => view.first_match(window, cx),
                _ => {}
            }),
            // What had the focus can go with its row, its item or its page, and then no key would do anything.
            cx.on_focus_lost(window, |view, window, cx| {
                if view.has_focus {
                    window.focus(&view.focus, cx);
                }
            }),
        ];
        let mut view = SettingsView {
            open: Vec::new(),
            tabs: ScrollHandle::new(),
            places: Vec::new(),
            returned: None,
            form: form.clone(),
            controls,
            sections: Rc::new(sections),
            has_advanced: false,
            shown: Rc::default(),
            results: Rc::default(),
            search,
            query: Query::default(),
            advanced: options.advanced,
            only_changed: false,
            kept: Vec::new(),
            at: String::new(),
            home: None,
            peeked: false,
            options,
            jumped: false,
            scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            has_focus: false,
            reveal: None,
            _subscriptions: subscriptions,
        };
        let has_advanced = view
            .items()
            .any(|item| item.hints.advanced || view.controls.has_advanced_inside(item));
        view.has_advanced = has_advanced;
        view.refilter(cx);
        view.open = opened(&view.options.layout, &view.sections, &view.at);
        view
    }

    pub fn set_options(&mut self, options: impl Into<Options>, cx: &mut Context<Self>) {
        let folding = |layout: &Layout| match layout {
            Layout::Collapsible { open } => Some(*open),
            _ => None,
        };
        let before = folding(&self.options.layout);
        self.options = options.into();
        // Without its switch, a filter would stay on for good.
        if !self.options.changed_switch {
            self.only_changed = false;
            self.kept.clear();
        }
        if !self.options.advanced_switch {
            self.advanced = self.options.advanced;
            self.peeked = false;
        }
        let mode = self.options.save;
        self.form.update(cx, |form, _| form.set_save_mode(mode));
        self.refilter(cx);
        // After it: it may have moved the current one, which says what is open.
        if folding(&self.options.layout) != before {
            self.open = opened(&self.options.layout, &self.sections, &self.at);
        }
        self.jump(cx);
    }

    #[must_use]
    pub fn options(&self) -> &Options {
        &self.options
    }

    pub(super) fn controls(&self) -> &Controls {
        &self.controls
    }

    /// The [`Section::id`] of the one that is open, or at the top. Empty on the first page of [`Layout::DrillDown`].
    #[must_use]
    pub fn current(&self) -> &str {
        &self.at
    }

    /// Opens a section, by [`Section::id`]. One that isn't there changes nothing. If a search or a switch hides it, that
    /// ends. An empty one is the first page of [`Layout::DrillDown`].
    pub fn go_to(&mut self, section: &str, window: &mut Window, cx: &mut Context<Self>) {
        if section.is_empty() && self.drills() {
            self.end_peek(cx);
            self.enter("", cx);
            self.jump(cx);
            return;
        }
        if find(&self.sections, section).is_none() {
            return;
        }
        self.end_peek(cx);
        self.uncover(|shown| find(shown, section).is_some(), window, cx);
        self.enter(section, cx);
        self.jump(cx);
        // A list has no pages: to where the section starts in it.
        let is_within = |id: &str, _: Option<&str>| {
            let mut way = Vec::new();
            path_to(&self.sections, id, &mut way);
            way.iter().any(|step| step == section)
        };
        self.scroll_in_list(is_within);
    }

    /// In [`Layout::DrillDown`], goes to the page that the current one was opened from, as it was left. `false` on the
    /// first page, during a search, and in other layouts.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.drills() || self.is_list() || self.at.is_empty() {
            return false;
        }
        let mut way = Vec::new();
        path_to(&self.sections, &self.at, &mut way);
        let section = way.pop().unwrap_or_default();
        self.enter(&way.pop().unwrap_or_default(), cx);
        self.end_peek(cx);
        let place = self.places.iter().find(|(id, _)| *id == self.at);
        let place = place.map(|(_, place)| *place).unwrap_or_default();
        self.scroll.set_offset(place);
        // What has the focus goes with its page. If the row that led there is hidden, the view keeps it for its keys.
        window.focus(&self.focus, cx);
        self.returned = find(&self.shown, &section).map(|_| Returned {
            section,
            focus: cx.focus_handle(),
        });
        cx.notify();
        true
    }

    fn drills(&self) -> bool {
        matches!(self.options.layout, Layout::DrillDown)
    }

    /// Opens the page that a setting is on, scrolls to it and focuses its control. A path inside a setting, such as
    /// that of a list's item, shows the setting. If a search or a switch hides it, that ends.
    pub fn show(&mut self, path: &KeyPath, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.sections.clone();
        let Some((section, item)) = find_item(&sections, path) else {
            return;
        };
        self.end_peek(cx);
        self.uncover(|shown| find_item(shown, path).is_some(), window, cx);
        // A setting inside a list's item is not on the page's own list of what is hidden.
        let is_inside = path.0.len() > item.path.0.len() + 1;
        if is_inside && !self.advanced && self.controls.has_advanced_inside(item) {
            self.advanced = true;
            self.peeked = !self.options.advanced_switch;
            self.refilter(cx);
        }
        self.enter(&section.id, cx);
        self.reveal = Some(Reveal {
            path: item.path.clone(),
            focus: cx.focus_handle(),
        });
        if path.0.len() > item.path.0.len() {
            let asked = Some(path.clone());
            self.form.update(cx, |form, _| form.asked = asked);
        }
        self.jumped = true;
        cx.notify();
    }

    /// Searches, as if it was typed. An empty text ends the search.
    pub fn set_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.search
            .update(cx, |search, cx| search.set_value(text, window, cx));
        self.searched(cx);
    }

    /// Whether the advanced settings are shown: for an app that remembers it, for [`Options::advanced`].
    #[must_use]
    pub fn advanced(&self) -> bool {
        self.advanced
    }

    pub fn set_advanced(&mut self, on: bool, cx: &mut Context<Self>) {
        self.advanced = on;
        self.peeked = false;
        self.refilter(cx);
        self.jump(cx);
    }

    /// Whether only the settings are shown that aren't at their default.
    #[must_use]
    pub fn only_changed(&self) -> bool {
        self.only_changed
    }

    pub fn set_only_changed(&mut self, on: bool, cx: &mut Context<Self>) {
        self.only_changed = on;
        self.kept.clear();
        self.refilter(cx);
        self.jump(cx);
    }

    fn searched(&mut self, cx: &mut Context<Self>) {
        self.end_peek(cx);
        self.refilter(cx);
        self.jump(cx);
    }

    /// Goes to the best one that the search found.
    fn first_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.is_empty() {
            return;
        }
        let path = if self.is_list() {
            let first = self.results.first();
            first.map(|found| self.target(&found.item, cx))
        } else {
            let first = flat(&self.shown)
                .into_iter()
                .find_map(|section| section.groups.first()?.items.first());
            first.map(|item| self.target(item, cx))
        };
        if let Some(path) = path {
            self.show(&path, window, cx);
        }
    }

    /// Whether there is one flat list instead of the layout.
    pub(super) fn is_list(&self) -> bool {
        match self.options.search {
            Some(SearchStyle::First) => true,
            Some(SearchStyle::Results) => !self.query.is_empty(),
            // A filtered first page would hide where the matches are.
            Some(SearchStyle::Filter) => self.drills() && !self.query.is_empty(),
            None => false,
        }
    }

    pub(super) fn has_advanced(&self) -> bool {
        self.has_advanced
    }

    /// How many advanced settings aren't at their default.
    pub(super) fn advanced_changed(&self, cx: &App) -> usize {
        let form = self.form.read(cx);
        let items = self.items().filter(|item| item.hints.advanced);
        items.filter(|item| !form.is_default(&item.path)).count()
    }

    fn items(&self) -> impl Iterator<Item = &Rc<Item>> {
        let groups = flat(&self.sections)
            .into_iter()
            .flat_map(|section| &section.groups);
        groups.flat_map(|group| &group.items)
    }

    /// The items of a list or map, if `item` is one that the crate draws.
    fn entries(&self, item: &Item, cx: &App) -> Vec<Entry> {
        if !self.controls.is_list(item) {
            return Vec::new();
        }
        let list = self.form.read(cx).get(&item.path);
        list.map(|list| self.controls.entries(item, &list))
            .unwrap_or_default()
    }

    /// Where a search leads to for `item`: to the first item of a list that is called so, or else to the setting.
    pub(super) fn target(&self, item: &Item, cx: &App) -> KeyPath {
        let mut path = item.path.clone();
        if !self.query.is_empty() {
            let mut entries = self.entries(item, cx).into_iter();
            let found = entries.find(|entry| self.query.matches([&*entry.title]));
            path.0.extend(found.map(|entry| entry.at));
        }
        path
    }

    fn with_filter<R>(&self, cx: &App, run: impl FnOnce(&Filter) -> R) -> R {
        let entries = |item: &Item| {
            let entries = self.entries(item, cx).into_iter();
            entries.map(|entry| entry.title).collect()
        };
        let changed = |path: &KeyPath| self.kept.contains(path);
        run(&Filter {
            query: &self.query,
            advanced: self.advanced,
            changed: self.only_changed.then_some(&changed),
            entries: &entries,
        })
    }

    /// Finds out what is shown, after a change to the search, a switch, the page or the form.
    fn refilter(&mut self, cx: &App) {
        self.query = match self.options.search {
            Some(_) => Query::new(&self.search.read(cx).value()),
            None => Query::default(),
        };
        if self.only_changed {
            let form = self.form.read(cx);
            let changed = self.items().map(|item| &item.path);
            let changed =
                changed.filter(|path| !form.is_default(path) && !self.kept.contains(path));
            let changed: Vec<_> = changed.cloned().collect();
            self.kept.extend(changed);
        }
        let (shown, results) = self.with_filter(cx, |filter| {
            let shown = filter::visible(&self.sections, filter, &|section| self.has_rows(section));
            (shown, filter::results(&self.sections, filter))
        });
        self.shown = Rc::new(shown);
        self.results = Rc::new(results);
        // Back to where the user was, if that can be seen again. The current one may be gone too: then one around it,
        // or else the first.
        let home = self.home.take().unwrap_or_else(|| self.at.clone());
        let around = |id: &str| {
            let mut way = Vec::new();
            path_to(&self.sections, id, &mut way);
            let mut way = way.into_iter().rev();
            way.find(|id| find(&self.shown, id).is_some())
        };
        let first = self.shown.first().filter(|_| !self.drills());
        let at = around(&home).or_else(|| around(&self.at));
        let at = at.or_else(|| Some(first?.id.clone())).unwrap_or_default();
        if self.is_narrowed() && at != home && !home.is_empty() {
            self.home = Some(home);
        }
        self.at = at;
    }

    /// Before a search or a switch moves the user.
    pub(super) fn remember(&mut self) {
        self.home.get_or_insert_with(|| self.at.clone());
    }

    /// The user scrolled to another section, so that is where a search or a switch leaves them.
    pub(super) fn scrolled_away(&mut self) {
        self.home = None;
    }

    /// Makes a section the current one. On another page, what was reset on the last one is no longer kept.
    fn enter(&mut self, section: &str, cx: &App) {
        let page = |view: &Self| view.on_page(&view.shown).first().map(|top| top.id.clone());
        let before = page(self);
        if self.drills() {
            self.places.retain(|(id, _)| *id != self.at);
            self.places.push((self.at.clone(), self.scroll.offset()));
            self.returned = None;
        }
        // The user chose where to be.
        self.home = None;
        section.clone_into(&mut self.at);
        if self.only_changed && page(self) != before {
            self.kept.clear();
            self.refilter(cx);
        }
        self.unfold();
    }

    /// Scrolls to the current section.
    fn jump(&mut self, cx: &mut Context<Self>) {
        let index = match self.is_list() {
            true => None,
            false => {
                let shown = self.on_page(&self.shown);
                shown.iter().position(|shown| shown.id == self.at)
            }
        };
        self.scroll.scroll_to_top_of_item(index.unwrap_or_default());
        self.jumped = true;
        cx.notify();
    }

    /// In a list, scrolls to the first child that `fits`, by the id of its section and, for a row of the app, that of
    /// the row.
    pub(super) fn scroll_in_list(&self, fits: impl Fn(&str, Option<&str>) -> bool) {
        if !self.is_list() {
            return;
        }
        let fits = &fits;
        // In the order that `list` draws them: what was found, then the app's rows.
        let settings = self.results.iter().map(|found| {
            let section = find_item(&self.sections, &found.item.path);
            section.is_some_and(|(section, _)| fits(&section.id, None))
        });
        let sections = flat(&self.shown).into_iter();
        let sections = sections.filter(|_| !self.only_changed);
        let rows = sections.flat_map(|section| {
            let id = &section.id;
            let rows = found_rows(&self.controls, &self.query, section);
            rows.map(move |row| fits(id, Some(row.id)))
        });
        if let Some(index) = settings.chain(rows).position(|is_it| is_it) {
            self.scroll.scroll_to_top_of_item(index);
        }
    }

    /// Ends what `uncover` turned on without a switch: on another page, and on a search.
    fn end_peek(&mut self, cx: &App) {
        if std::mem::take(&mut self.peeked) {
            self.advanced = false;
            self.refilter(cx);
        }
    }

    /// Ends what hides something: the search and "Only changed", and then "Basic".
    fn uncover(
        &mut self,
        is_there: impl Fn(&[Section]) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_there(&self.shown) {
            return;
        }
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.only_changed = false;
        self.refilter(cx);
        if !is_there(&self.shown) && !self.advanced {
            self.advanced = true;
            self.peeked = !self.options.advanced_switch;
            self.refilter(cx);
        }
    }

    /// Saves, with what is typed but not entered yet.
    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.focused(cx);
        // An input writes when it loses the focus, which GPUI only tells it with the next frame.
        window.focus(&self.focus, cx);
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |view, window, cx| {
                view.form.update(cx, Form::save);
                if let Some(focused) = focused.filter(|_| view.focus.is_focused(window)) {
                    window.focus(&focused, cx);
                }
            });
        });
    }

    /// Whether the app added rows to a section that are shown, as [`Page::rows`] has them.
    pub(super) fn has_rows(&self, section: &Section) -> bool {
        let mut rows = found_rows(&self.controls, &self.query, section);
        !self.only_changed && rows.next().is_some()
    }

    /// Whether there is a row to show for a problem at `path`. There is none for a table, the root or a hidden
    /// setting.
    pub(super) fn can_show(&self, path: &KeyPath) -> bool {
        find_item(&self.sections, path).is_some()
    }

    /// Whether the search and the switches leave the setting at `path`.
    pub(super) fn is_shown(&self, path: &KeyPath) -> bool {
        find_item(&self.shown, path).is_some()
    }

    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.search.is_some() {
            self.search
                .update(cx, |search, cx| search.focus(window, cx));
        }
    }

    /// Why the page is empty.
    fn nothing(&self, cx: &mut Context<Self>) -> AnyElement {
        let searched = !self.query.is_empty();
        let text = match (searched, self.only_changed) {
            (true, _) => "No setting matches",
            (false, true) => "Everything is at its default",
            (false, false) => "There are no settings",
        };
        let clear = searched.then(|| {
            Button::new("settings:clear-search")
                .outline()
                .small()
                .label("Clear search")
                .on_click(cx.listener(|view, _, window, cx| view.set_query("", window, cx)))
        });
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_sm().child(text).test_text(text))
            .children(clear)
            .into_any_element()
    }

    /// Whether a top section that folds is open. While a search or "Only changed" leaves only some settings, all are.
    pub(super) fn is_open(&self, id: &str) -> bool {
        self.is_narrowed() || self.open.iter().any(|open| open == id)
    }

    pub(super) fn is_narrowed(&self) -> bool {
        self.only_changed || !self.query.is_empty()
    }

    /// Opens the top section that the current one is in, and brings its tab into view.
    pub(super) fn unfold(&mut self) {
        let Some(index) = top_index(&self.sections, &self.at) else {
            return;
        };
        if let Some(tab) = top_index(&self.shown, &self.at) {
            self.tabs.scroll_to_item(tab);
        }
        let id = &self.sections[index].id;
        if !self.open.contains(id) {
            if matches!(self.options.layout, Layout::Collapsible { open: Open::One }) {
                self.open.clear();
            }
            self.open.push(id.clone());
        }
    }

    /// Scrolls to a row that was asked for, and focuses its control.
    fn reveal(&mut self, row: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reveal) = self.reveal.take() else {
            return;
        };
        let page = self.scroll.bounds();
        if row.top() < page.top() || row.bottom() > page.bottom() {
            let offset = self.scroll.offset();
            let y = offset.y + page.top() - row.top() + px(24.);
            self.scroll.set_offset(point(offset.x, y.min(px(0.))));
        }
        window.focus(&reveal.focus, cx);
        // On to the control inside, if it takes the focus.
        window.focus_next(cx);
        if !reveal.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.has_focus = self.focus.contains_focused(window, cx);
        if self.has_focus {
            // Only for this frame: a view that isn't drawn any more must not take the focus from what is.
            cx.defer_in(window, |view, _, _| view.has_focus = false);
        }
        let sections = self.shown.clone();
        let body = if sections.is_empty() {
            self.nothing(cx)
        } else if self.is_list() {
            self.list(sections, window, cx)
        } else if let Layout::Custom(draw) = &self.options.layout {
            let draw = draw.clone();
            draw(&self.page(sections, cx), window, cx)
        } else {
            self.column(sections, window, cx)
        };
        let read_only = self.form.read(cx).read_only();
        let read_only = read_only.map(|why| SharedString::from(why.to_owned()));
        let header = header(self, cx);
        let bar = save_bar(self, cx);
        v_flex()
            .id("settings")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &Save, window, cx| view.save(window, cx)))
            .on_action(cx.listener(|view, _: &Find, window, cx| view.find(window, cx)))
            .on_action(cx.listener(|view, _: &FirstMatch, window, cx| view.first_match(window, cx)))
            .on_action(cx.listener(|view, _: &ClearSearch, window, cx| {
                if view.search.read(cx).value().is_empty() {
                    let contexts = window.context_stack();
                    let in_input = contexts.iter().any(|context| context.contains("Input"));
                    if in_input || !view.back(window, cx) {
                        // The app may close the window on Escape.
                        cx.propagate();
                    }
                } else {
                    view.set_query("", window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &Back, window, cx| {
                if !view.back(window, cx) {
                    cx.propagate();
                }
            }))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|view, _, window, cx| {
                    view.back(window, cx);
                }),
            )
            .size_full()
            .children(read_only.map(|why| {
                let line = div().px_4().py_2().text_sm().bg(cx.theme().muted);
                line.child(why.clone()).test_text(why)
            }))
            .children(header)
            .child(div().flex_1().min_h_0().w_full().child(body))
            .children(bar)
    }
}

/// What there is to draw in this frame, and the parts to draw it with. An app's own [`Layout::Custom`] gets one.
pub struct Page {
    /// Those with something to show.
    pub sections: Rc<Vec<Section>>,
    /// The id of the first one that is drawn.
    first: Option<String>,
    pub(super) at: String,
    pub(super) options: Options,
    /// Also what the search and the switches leave out.
    all: Rc<Vec<Section>>,
    form: Entity<Form>,
    pub(super) controls: Controls,
    query: Query,
    only_changed: bool,
    /// Also inside a list's items.
    shows_advanced: bool,
    scroll: ScrollHandle,
    reveal: Option<Reveal>,
    view: WeakEntity<SettingsView>,
}

impl SettingsView {
    pub(super) fn page(&self, sections: Rc<Vec<Section>>, cx: &Context<Self>) -> Page {
        let first = self.on_page(&sections).first().map(|top| top.id.clone());
        Page {
            sections,
            first,
            at: self.at.clone(),
            options: self.options.clone(),
            all: self.sections.clone(),
            form: self.form.clone(),
            controls: self.controls.clone(),
            query: self.query.clone(),
            only_changed: self.only_changed,
            shows_advanced: self.advanced || !self.query.is_empty(),
            scroll: self.scroll.clone(),
            reveal: self.reveal.clone(),
            view: cx.weak_entity(),
        }
    }
}

/// What a heading or tab says about the settings behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// How many of them aren't at their default.
    pub changed: usize,
    /// Whether something is wrong with one.
    pub problem: bool,
}

impl Page {
    /// About the settings in a section and in those inside it. Changes are counted in what is shown; a problem also in
    /// what is hidden, so that nothing wrong goes unsaid.
    #[must_use]
    pub fn mark(&self, section: &Section, cx: &App) -> Mark {
        let form = self.form.read(cx);
        let whole = find(&self.all, &section.id).unwrap_or(section);
        let changed = items_in(section).filter(|item| !form.is_default(&item.path));
        Mark {
            changed: changed.count(),
            problem: items_in(whole).any(|item| form.problem(&item.path).is_some()),
        }
    }

    /// The current section.
    #[must_use]
    pub fn current(&self) -> Option<&Section> {
        find(&self.sections, &self.at)
    }

    /// The sections from the top down to this one, with it.
    #[must_use]
    pub fn path_to(&self, section: &str) -> Vec<&Section> {
        let mut way = Vec::new();
        path_to(&self.sections, section, &mut way);
        way.iter()
            .filter_map(|id| find(&self.sections, id))
            .collect()
    }

    /// For the element that scrolls the sections, so that [`SettingsView::show`] can scroll it.
    #[must_use]
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// A section's heading and description, its settings and the rows that the app added. `nested`: also the sections
    /// inside it.
    pub fn section(
        &self,
        section: &Section,
        nested: bool,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> AnyElement {
        let is_top = self.sections.iter().any(|top| top.id == section.id);
        let is_first = self.first.as_ref() == Some(&section.id);
        let title = SharedString::from(section.title.clone());
        let badge = self.badge(section, window, cx);
        let heading = h_flex()
            .id(ElementId::Name(format!("section:{}", section.id).into()))
            .role(Role::Heading)
            .aria_label(title.clone())
            .test_support()
            .w_full()
            .gap_2()
            .font_semibold()
            .map(|heading| {
                if is_top || is_first {
                    heading.text_xl()
                } else {
                    heading.text_base()
                }
            })
            .child(div().min_w_0().child(title.clone()).test_text(title))
            .children(badge.map(|badge| div().flex_none().child(badge)));
        let body = self.body(section, nested, window, cx);
        v_flex()
            .w_full()
            .child(heading)
            .child(body)
            .into_any_element()
    }

    /// [`Page::section`] without its heading.
    pub(super) fn body(
        &self,
        section: &Section,
        nested: bool,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let doc = (!section.doc.is_empty()).then(|| {
            let doc = SharedString::from(super::row::paragraphs(&section.doc));
            let line = div().text_sm().text_color(muted).child(doc.clone());
            line.test_text(doc)
        });
        let untitled = self.names_its_setting(section);
        let mut parts = Vec::new();
        let mut is_after_row = false;
        for group in &section.groups {
            if let Some(title) = group.title {
                let heading = div().pt_4().text_sm().font_semibold().child(title);
                parts.push(heading.test_text(title).into_any_element());
                is_after_row = false;
            }
            for item in &group.items {
                let row = self.setting(item, untitled, window, cx);
                parts.push(next_row(row, &mut is_after_row, cx));
            }
        }
        for row in &self.rows(section) {
            let row = extra_row(row, &self.controls, window, cx);
            parts.push(next_row(row, &mut is_after_row, cx));
        }
        if nested {
            for section in &section.sections {
                let section = self.section(section, true, window, cx);
                parts.push(div().pt_6().child(section).into_any_element());
            }
        }
        v_flex()
            .w_full()
            .children(doc)
            .children(parts)
            .into_any_element()
    }

    /// Whether a section is only one setting of the same name. Counted without the search and the switches, which would
    /// else make its title come and go.
    fn names_its_setting(&self, section: &Section) -> bool {
        let section = find(&self.all, &section.id).unwrap_or(section);
        let mut items = section.groups.iter().flat_map(|group| &group.items);
        items.next().is_some_and(|item| item.title == section.title)
            && items.next().is_none()
            && section.doc.is_empty()
            && section.sections.is_empty()
            && self.controls.rows(&section.id).next().is_none()
    }

    /// The rows that the app added to a section, as far as they are shown. They have no default.
    pub(super) fn rows(&self, section: &Section) -> Vec<Row> {
        match self.only_changed {
            true => Vec::new(),
            false => {
                let rows = found_rows(&self.controls, &self.query, section);
                rows.cloned().collect()
            }
        }
    }

    /// The list of sections. The current one is marked, and a click opens one.
    pub fn nav(
        &self,
        #[cfg_attr(not(feature = "widgets"), expect(unused))] window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> AnyElement {
        #[cfg(feature = "widgets")]
        if self.controls.draws_widgets() {
            let list = self.widget_nav(window, cx);
            let line = cx.theme().border;
            return div()
                .size_full()
                .border_color(line)
                .map(|list| match self.options.sidebar {
                    Side::Left => list.border_r_1(),
                    Side::Right => list.border_l_1(),
                })
                .child(list)
                .into_any_element();
        }
        self.sidebar(cx).into_any_element()
    }

    /// [`Page::nav`] without the line at its side.
    pub(super) fn bare_nav(
        &self,
        #[cfg_attr(not(feature = "widgets"), expect(unused))] window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        #[cfg(feature = "widgets")]
        if self.controls.draws_widgets() {
            return self.widget_nav(window, cx).into_any_element();
        }
        self.sidebar(cx).border_0().into_any_element()
    }

    #[cfg(feature = "widgets")]
    fn widget_nav(&self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let scroll = window.use_keyed_state("settings:nav-scroll", cx, |_, _| ScrollHandle::new());
        let scroll = scroll.read(cx).clone();
        let list = v_flex()
            .id("settings:nav")
            .role(Role::Navigation)
            .aria_label("Sections")
            .size_full()
            .p_2p5()
            .child(self.widget_entries(&self.sections, window, cx));
        beals_widgets::with_middle_scroll(list, &scroll, window, cx)
    }

    #[cfg(feature = "widgets")]
    fn widget_entries(&self, sections: &[Section], window: &mut Window, cx: &mut App) -> Div {
        let mut list = v_flex().w_full().flex_none().gap_1();
        for section in sections {
            let problem = self.mark(section, cx).problem;
            let title = SharedString::from(section.title.clone());
            let content = h_flex()
                .w_full()
                .gap_2()
                .children(icon_slot(section, sections))
                .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                .children(self.badge(section, window, cx))
                .children(problem.then(|| problem_icon(&section.id, cx)));
            let (id, view) = (section.id.clone(), self.view.clone());
            let entry = super::parts::nav_entry(
                ElementId::Name(format!("nav:{id}").into()),
                spoken(&title, 0, problem),
                self.at == id,
                content,
            );
            list = list.child(entry.w_full().on_click(move |_, window, cx| {
                let _ = view.update(cx, |view, cx| view.go_to(&id, window, cx));
            }));
            if !section.sections.is_empty() {
                let inside = self.widget_entries(&section.sections, window, cx);
                let line = cx.theme().border;
                list = list.child(
                    div()
                        .pl_4()
                        .child(inside.pl_2().border_l_1().border_color(line)),
                );
            }
        }
        list
    }

    fn sidebar(&self, cx: &App) -> Sidebar<SidebarMenu> {
        Sidebar::new("settings:nav")
            .side(self.options.sidebar)
            .collapsible(SidebarCollapsible::None)
            .w_full()
            .child(SidebarMenu::new().children(self.entries(&self.sections, cx)))
    }

    /// What the app docks beside a section ([`Controls::beside`]), or beside the one that it is in.
    pub fn beside(
        &self,
        section: &Section,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) -> Option<AnyElement> {
        let mut around = Vec::new();
        path_to(&self.sections, &section.id, &mut around);
        let draw = around.iter().rev().find_map(|id| self.controls.pane(id))?;
        Some(draw(&self.form, window, cx))
    }

    pub(super) fn badge(
        &self,
        section: &Section,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let draw = self.controls.badge_of(&section.id)?;
        Some(draw(&self.form, window, cx))
    }

    pub(super) fn row(&self, item: &Rc<Item>, window: &mut Window, cx: &mut App) -> AnyElement {
        self.setting(item, false, window, cx)
    }

    /// The row of a setting. `untitled`: without its title.
    fn setting(
        &self,
        item: &Rc<Item>,
        untitled: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mut field = SettingField::new(&self.form, item, &self.controls);
        field.look.advanced = self.shows_advanced;
        let descriptions = self.options.descriptions;
        // A search finds advanced ones whatever the switch says.
        let advanced = item.hints.advanced && !self.query.is_empty();
        let reveal = self.reveal.as_ref();
        let reveal = reveal.filter(|reveal| reveal.path == item.path);
        let focus = reveal.map(|reveal| &reveal.focus);
        let around = Around {
            descriptions,
            focus,
            advanced,
            untitled,
            control: None,
        };
        let row = row_with(&field, around, window, cx);
        if reveal.is_none() {
            return row;
        }
        let view = self.view.clone();
        div()
            .relative()
            .child(row)
            .on_prepaint(move |bounds, window, cx| {
                // The focus can only go to what has been drawn.
                window.defer(cx, move |window, cx| {
                    let _ = view.update(cx, |view, cx| view.reveal(bounds, window, cx));
                });
            })
            .into_any_element()
    }

    fn entries(&self, sections: &[Section], cx: &App) -> Vec<SidebarMenuItem> {
        let entries = sections.iter();
        let entries = entries.map(|section| self.entry(section, icon_slot(section, sections), cx));
        entries.collect()
    }

    fn entry(&self, section: &Section, icon: Option<Icon>, cx: &App) -> SidebarMenuItem {
        let id = section.id.clone();
        let view = self.view.clone();
        let badge = self.controls.badge_of(&section.id).cloned();
        let problem = self.mark(section, cx).problem.then(|| section.id.clone());
        SidebarMenuItem::new(section.title.clone())
            .id(ElementId::Name(format!("nav:{id}").into()))
            .active(self.at == id)
            .default_open(true)
            .when_some(icon, SidebarMenuItem::icon)
            .when(badge.is_some() || problem.is_some(), |entry| {
                let form = self.form.clone();
                entry.suffix(move |window, cx| {
                    let badge = badge.as_ref().map(|draw| draw(&form, window, cx));
                    let problem = problem.as_ref().map(|id| problem_icon(id, cx));
                    h_flex().gap_2().children(badge).children(problem)
                })
            })
            .children(self.entries(&section.sections, cx))
            .on_click(move |_, window, cx| {
                let _ = view.update(cx, |view, cx| view.go_to(&id, window, cx));
            })
    }
}

/// The settings in a section and in those inside it.
fn items_in(section: &Section) -> impl Iterator<Item = &Rc<Item>> {
    let sections = flat(std::slice::from_ref(section)).into_iter();
    let groups = sections.flat_map(|section| &section.groups);
    groups.flat_map(|group| &group.items)
}

/// The app's rows in a section that the search finds, by their titles.
fn found_rows<'a>(
    controls: &'a Controls,
    query: &'a Query,
    section: &'a Section,
) -> impl Iterator<Item = &'a Row> {
    let rows = controls.rows(&section.id);
    rows.filter(|row| query.matches([&*row.title, &*section.title]))
}

/// The section with this id, at any depth.
pub(super) fn find<'a>(sections: &'a [Section], id: &str) -> Option<&'a Section> {
    sections.iter().find_map(|section| match section.id == id {
        true => Some(section),
        false => find(&section.sections, id),
    })
}

/// Which of the top sections `id` is, or is in.
pub(super) fn top_index(sections: &[Section], id: &str) -> Option<usize> {
    sections
        .iter()
        .position(|top| find(std::slice::from_ref(top), id).is_some())
}

/// The top sections that are unfolded at the start.
fn opened(layout: &Layout, sections: &[Section], at: &str) -> Vec<String> {
    let Layout::Collapsible { open } = layout else {
        return Vec::new();
    };
    let open = match open {
        Open::First | Open::One => match top_index(sections, at) {
            Some(index) => &sections[index..=index],
            None => &[],
        },
        Open::All => sections,
        Open::None => &[],
    };
    open.iter().map(|section| section.id.clone()).collect()
}

/// The ids from the top down to `id`.
fn path_to(sections: &[Section], id: &str, path: &mut Vec<String>) -> bool {
    sections.iter().any(|section| {
        path.push(section.id.clone());
        let found = section.id == id || path_to(&section.sections, id, path);
        if !found {
            path.pop();
        }
        found
    })
}

/// The setting at `path`, or the one that it is inside of.
fn find_item<'a>(sections: &'a [Section], path: &KeyPath) -> Option<(&'a Section, &'a Rc<Item>)> {
    sections.iter().find_map(|section| {
        let mut items = section.groups.iter().flat_map(|group| &group.items);
        match items.find(|item| path.0.starts_with(&item.path.0)) {
            Some(item) => Some((section, item)),
            None => find_item(&section.sections, path),
        }
    })
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use beals_config::{FileType, Seg, Value};
    use gpui_kit::base::TestTextExt;
    use gpui_kit::component::Side;
    use gpui_kit::component::button::Button;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        ElementId, Entity, IntoElement, ParentElement, ScrollDelta, Styled, TestAppContext, div,
        point, px,
    };

    use super::SettingsView;
    use crate::settings::testing::{Page as Bench, both, open_view};
    use crate::settings::{
        Controls, Depth, Layout, Open, Options, Preset, SaveMode, SearchStyle, Status, key_path,
        values,
    };

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Colours {
        front: String,
        back: String,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Look {
        size: i64,
        width: i64,
        height: i64,
        colours: Colours,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Shell {
        inner: Colours,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Settings {
        start: bool,
        #[file(range = 0..=50)]
        delay: i64,
        names: Vec<String>,
        /// How it looks.
        look: Look,
        shell: Shell,
    }

    const SECTIONS: [&str; 5] = ["group:", "look", "look.colours", "shell", "shell.inner"];

    pub type View = Entity<SettingsView>;

    pub fn open(
        controls: Controls,
        options: impl Into<Options> + 'static,
        cx: &mut TestAppContext,
    ) -> (Bench, View) {
        open_wide(1000., controls, options, cx)
    }

    fn open_wide(
        width: f32,
        controls: Controls,
        options: impl Into<Options> + 'static,
        cx: &mut TestAppContext,
    ) -> (Bench, View) {
        // Low, so that there is something to scroll.
        open_view(&Settings::default(), (width, 350.), controls, options, cx)
    }

    fn pages(depth: Depth) -> Options {
        Options {
            layout: Layout::Pages { depth },
            ..Options::default()
        }
    }

    /// The sections whose headings are on the page.
    pub fn shown(bench: &Bench, cx: &mut TestAppContext) -> Vec<&'static str> {
        let mut sections = SECTIONS.to_vec();
        sections.retain(|id| bench.has(&format!("section:{id}"), cx));
        sections
    }

    pub fn current(view: &View, cx: &mut TestAppContext) -> String {
        view.read_with(cx, |view, _| view.current().to_owned())
    }

    pub fn go_to(bench: &Bench, view: &View, section: &str, cx: &mut TestAppContext) {
        bench.update(cx, |window, cx| {
            view.update(cx, |view, cx| view.go_to(section, window, cx));
        });
        bench.settle(cx);
    }

    pub fn show(bench: &Bench, view: &View, path: &beals_config::KeyPath, cx: &mut TestAppContext) {
        bench.update(cx, |window, cx| {
            view.update(cx, |view, cx| view.show(path, window, cx));
        });
        bench.settle(cx);
    }

    /// The id that the kit's menu makes for an entry of the list.
    fn entry(id: &str, parent: &str) -> ElementId {
        let name = ElementId::Name(format!("nav:{id}").into());
        ElementId::NamedChild(name.into(), parent.to_owned().into())
    }

    /// Whether an element is inside the part that scrolls, as it is scrolled now.
    pub fn in_sight(bench: &Bench, view: &View, id: &str, cx: &mut TestAppContext) -> bool {
        let page = view.read_with(cx, |view, _| view.scroll.bounds());
        let name = ElementId::Name(id.to_owned().into());
        let bounds = bench.update(cx, |window, _| window.find(name).bounds());
        bounds.top() >= page.top() && bounds.bottom() <= page.bottom()
    }

    #[gpui_kit::test]
    fn one_scroll_has_every_section_and_marks_the_one_at_the_top(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), Preset::Desktop, cx);
        assert_eq!(shown(&bench, cx), SECTIONS);
        assert!(bench.shows("How it looks.", cx));
        assert_eq!(current(&view, cx), "group:");
        for section in SECTIONS.iter().rev() {
            go_to(&bench, &view, section, cx);
            assert_eq!(current(&view, cx), *section);
            assert!(in_sight(&bench, &view, &format!("section:{section}"), cx));
        }
        bench.update(cx, |window, cx| {
            let down = ScrollDelta::Pixels(point(px(0.), px(-5000.)));
            window.scroll("section:group:", down, cx);
        });
        bench.settle(cx);
        assert_eq!(current(&view, cx), "shell.inner");
    }

    #[gpui_kit::test]
    fn a_click_in_the_list_goes_there(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), Preset::Desktop, cx);
        let colours = entry("look.colours", "nav:look-0");
        bench.update(cx, |window, cx| window.click(colours, cx));
        bench.settle(cx);
        assert_eq!(current(&view, cx), "look.colours");
    }

    #[gpui_kit::test]
    fn a_problem_marks_its_section_in_the_list(cx: &mut TestAppContext) {
        let (bench, _) = open(Controls::new(), Preset::Desktop, cx);
        assert!(!bench.has("mark:group:", cx));
        bench.form.update(cx, |form, cx| {
            form.set(&key_path("delay"), Value::Int(99), cx)
        });
        bench.settle(cx);
        assert!(bench.has("mark:group:", cx) && !bench.has("mark:look", cx));
    }

    #[gpui_kit::test]
    fn a_page_is_a_section_with_or_without_what_is_inside(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), pages(Depth::Section), cx);
        assert_eq!(shown(&bench, cx), ["group:"]);
        go_to(&bench, &view, "look.colours", cx);
        assert_eq!(shown(&bench, cx), ["look", "look.colours"]);
        assert_eq!(current(&view, cx), "look.colours");

        bench.update(cx, |_, cx| {
            view.update(cx, |view, cx| {
                view.set_options(pages(Depth::Subsection), cx)
            });
        });
        assert_eq!(shown(&bench, cx), ["look.colours"]);
        go_to(&bench, &view, "look", cx);
        assert_eq!(shown(&bench, cx), ["look"]);
        // It has only what is inside it.
        go_to(&bench, &view, "shell", cx);
        assert_eq!(shown(&bench, cx), ["shell.inner"]);
        go_to(&bench, &view, "nothing", cx);
        assert_eq!(shown(&bench, cx), ["shell.inner"]);
    }

    #[gpui_kit::test]
    fn a_new_page_starts_at_its_top(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), pages(Depth::Section), cx);
        go_to(&bench, &view, "look.colours", cx);
        assert!(!in_sight(&bench, &view, "section:look", cx));
        go_to(&bench, &view, "shell", cx);
        assert!(in_sight(&bench, &view, "section:shell", cx));
    }

    #[gpui_kit::test]
    fn a_setting_is_shown_and_focused_from_anywhere(cx: &mut TestAppContext) {
        for layout in [
            Layout::Scroll,
            Layout::Pages {
                depth: Depth::Section,
            },
            Layout::Pages {
                depth: Depth::Subsection,
            },
            Layout::Tabs,
            Layout::Collapsible { open: Open::None },
            Layout::DrillDown,
        ] {
            let options = Options {
                layout,
                ..Options::default()
            };
            let (bench, view) = open(Controls::new(), options, cx);
            show(&bench, &view, &key_path("look.colours.back"), cx);
            assert!(in_sight(&bench, &view, "setting:look.colours.back", cx));
            bench.update(cx, |window, cx| window.input("red", cx));
            let back = bench.get("look.colours.back", cx);
            assert_eq!(back, Some(Value::Str("red".into())));
        }
    }

    #[gpui_kit::test]
    fn a_path_inside_a_setting_shows_the_setting(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), Preset::Desktop, cx);
        let mut path = key_path("names");
        path.0.push(Seg::Index(2));
        show(&bench, &view, &path, cx);
        assert!(in_sight(&bench, &view, "setting:names", cx));
    }

    #[gpui_kit::test]
    fn an_apps_layout_draws_the_same_parts(cx: &mut TestAppContext) {
        let layout = Layout::Custom(Rc::new(|page, window, cx| {
            let look = page.sections[1].clone();
            div()
                .size_full()
                .child(page.section(&look, false, window, cx))
                .into_any_element()
        }));
        let options = Options {
            layout,
            ..Options::default()
        };
        let (bench, _) = open(Controls::new(), options, cx);
        assert_eq!(shown(&bench, cx), ["look"]);
        assert!(bench.has("setting:look.size", cx) && !bench.has("setting:start", cx));
    }

    #[cfg(feature = "widgets")]
    #[gpui_kit::test]
    fn the_widgets_list_and_tabs_open_sections(cx: &mut TestAppContext) {
        for (layout, entry) in [
            (Preset::Pages.into(), "nav"),
            (Preset::Compact.into(), "tab"),
        ] {
            let layout: Options = layout;
            let (bench, view) = open(Controls::new().with_widgets(), layout, cx);
            bench.click(&format!("{entry}:look"), cx);
            bench.settle(cx);
            assert_eq!(current(&view, cx), "look", "{entry}");
            let delay = key_path("delay");
            bench
                .form
                .update(cx, |form, cx| form.set(&delay, Value::Int(51), cx));
            assert!(bench.has("mark:group:", cx) && !bench.has("mark:look", cx));
            // It also says so.
            bench.click_label("General, needs attention", cx);
            bench.settle(cx);
            assert_eq!(current(&view, cx), "group:", "{entry}");
        }
    }

    #[gpui_kit::test]
    fn the_list_can_be_at_the_right(cx: &mut TestAppContext) {
        let list_is_left = |side, cx: &mut TestAppContext| {
            let options = Options {
                sidebar: side,
                ..Preset::Desktop.into()
            };
            let (bench, view) = open(Controls::new(), options, cx);
            let page = view.read_with(cx, |view, _| view.scroll.bounds());
            let entry = bench.update(cx, |window, _| window.find(entry("look", "0")).bounds());
            entry.left() < page.left()
        };
        assert!(list_is_left(Side::Left, cx));
        assert!(!list_is_left(Side::Right, cx));
    }

    #[gpui_kit::test]
    fn an_app_adds_rows_panes_and_badges(cx: &mut TestAppContext) {
        let text = |text: &'static str| {
            use gpui_kit::base::TestTextExt;
            move || div().child(text).test_text(text)
        };
        let (preview, badge, secret) = (text("the preview"), text("the badge"), text("a secret"));
        let controls = Controls::new()
            .beside("look", move |_, _, _| preview())
            .badge("shell", move |_, _, _| badge())
            .row("look", "secret", "Token", move |_, _| secret());
        let (bench, view) = open(controls, pages(Depth::Section), cx);
        assert!(!bench.shows("the preview", cx) && !bench.shows("Token", cx));
        assert!(bench.shows("the badge", cx), "in the list");
        go_to(&bench, &view, "look.colours", cx);
        assert!(bench.shows("the preview", cx), "for what is inside too");
        assert!(bench.shows("Token", cx) && bench.shows("a secret", cx));
    }

    /// Neither a secret nor a table is a setting, so the shape alone gives neither section.
    #[gpui_kit::test]
    fn an_apps_row_has_a_place_without_a_setting_there(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Login {
            #[file(secret = "`token` in secrets.toml")]
            token: String,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            login: Login,
            look: Colours,
        }
        let row = |_: &mut _, _: &mut _| Button::new("control");
        for controls in both() {
            let controls = controls
                .row("login", "token", "Token", row)
                .row("group:", "folder", "Folder", row)
                .row("nowhere", "lost", "Lost", row);
            let shape = App::shape();
            let sections = controls.tree(&shape).sections;
            let lost: Vec<_> = controls.lost_rows(&sections).map(|row| row.id).collect();
            assert_eq!(lost, ["lost"]);
            let size = (1000., 600.);
            let (bench, _) = open_view(&App::default(), size, controls, Preset::Desktop, cx);
            assert!(bench.has("row:login:token", cx) && bench.has("row:group::folder", cx));
        }
        let plain = Controls::new().tree(&App::shape()).sections;
        assert_eq!(plain.iter().map(|s| &*s.id).collect::<Vec<_>>(), ["look"]);
    }

    /// Two servers can each have a "token".
    #[gpui_kit::test]
    fn rows_with_the_same_id_in_two_sections_are_apart(cx: &mut TestAppContext) {
        for controls in both() {
            let clicks = Rc::new(RefCell::new(Vec::new()));
            let row = |section: &'static str| {
                let clicks = clicks.clone();
                move |_: &mut _, _: &mut _| {
                    let clicks = clicks.clone();
                    let click =
                        move |_: &_, _: &mut _, _: &mut _| clicks.borrow_mut().push(section);
                    Button::new("control").label(section).on_click(click)
                }
            };
            let controls = controls.row("look", "token", "Token", row("look")).row(
                "shell",
                "token",
                "Token",
                row("shell"),
            );
            let size = (1000., 1500.);
            let settings = Settings::default();
            let (bench, _) = open_view(&settings, size, controls, Preset::Desktop, cx);
            for section in ["shell", "look"] {
                bench.click_label(section, cx);
            }
            assert_eq!(*clicks.borrow(), ["shell", "look"]);
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Server {
        name: String,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    struct Servers {
        servers: Vec<Server>,
    }

    #[gpui_kit::test]
    fn a_search_finds_what_a_reload_brings(cx: &mut TestAppContext) {
        let named = |names: &[&str]| {
            let servers = names.iter().map(|name| Server {
                name: (*name).to_owned(),
            });
            Servers {
                servers: servers.collect(),
            }
        };
        for controls in both() {
            let size = (1000., 600.);
            let (bench, _) = open_view(&named(&["Home"]), size, controls, Preset::Desktop, cx);
            bench.type_into("Search settings", "office", cx);
            bench.settle(cx);
            assert!(bench.shows("No setting matches", cx));
            for (names, is_found) in [(&["Home", "Office"][..], true), (&["Home"], false)] {
                let new = named(names).to_value();
                bench.form.update(cx, |form, cx| form.reload(new, cx));
                bench.settle(cx);
                assert_eq!(bench.has("setting:servers", cx), is_found);
            }
        }
    }

    /// The user changes what the search found, so that it doesn't match any more.
    #[gpui_kit::test]
    fn what_a_search_found_stays_while_it_is_renamed(cx: &mut TestAppContext) {
        for controls in both() {
            for style in [
                SearchStyle::Filter,
                SearchStyle::Results,
                SearchStyle::First,
            ] {
                let settings = Servers {
                    servers: vec![Server {
                        name: "Home".to_owned(),
                    }],
                };
                let options = Options {
                    search: Some(style),
                    ..Options::default()
                };
                let (bench, _) = open_view(&settings, (1400., 600.), controls.clone(), options, cx);
                bench.type_into("Search settings", "home", cx);
                bench.settle(cx);
                bench.type_into("Name", "O", cx);
                bench.settle(cx);
                bench.update(cx, |window, cx| window.input("ffice", cx));
                bench.settle(cx);
                let new = Servers {
                    servers: vec![Server {
                        name: "Office".to_owned(),
                    }],
                };
                assert_eq!(
                    bench.get("servers", cx),
                    values::at(&new.to_value(), &key_path("servers").0).cloned(),
                    "{style:?}"
                );
                assert!(bench.has("setting:servers", cx), "{style:?}");
            }
        }
    }

    #[gpui_kit::test]
    fn a_pane_is_beside_the_settings_or_above_them_in_a_narrow_window(cx: &mut TestAppContext) {
        let place = |width, cx: &mut TestAppContext| {
            let controls = Controls::new().beside("group:", |_, _, _| Button::new("pane"));
            let (bench, view) = open_wide(width, controls, Preset::Desktop, cx);
            let page = view.read_with(cx, |view, _| view.scroll.bounds());
            let pane = bench.update(cx, |window, _| window.find("pane").bounds());
            (pane.left() >= page.right(), pane.bottom() <= page.top())
        };
        assert_eq!(place(1400., cx), (true, false));
        assert_eq!(place(1000., cx), (false, true));
    }

    #[gpui_kit::test]
    fn in_a_narrow_window_a_control_goes_under_its_title(cx: &mut TestAppContext) {
        for controls in both() {
            // One that is wider than the row, but can shrink.
            let controls = controls.at("look.colours.front", |field, window, cx| {
                let control = field.default_control(window, cx);
                let more = Button::new("more").label("More");
                div().flex().gap_2().child(control).child(more)
            });
            let size = (480., 2000.);
            let options = Preset::Desktop;
            let (bench, _) = open_view(&Settings::default(), size, controls, options, cx);
            let bounds = |id: &str, cx: &mut TestAppContext| {
                let id = ElementId::Name(id.to_owned().into());
                bench.update(cx, |window, _| window.find(id).bounds())
            };
            let row = bounds("setting:look.colours.front", cx);
            let control = bounds("control:look.colours.front", cx);
            let more = bounds("more", cx);
            assert!(control.left() >= row.left() && more.right() <= row.right());
            assert!(control.right() <= more.left() && control.bottom() <= row.bottom());
            let titles = bench.texts("Front", cx);
            let mut titles = titles.iter().filter(|title| row.contains(&title.origin));
            assert!(control.top() >= titles.next().expect("its title").bottom());
            assert!(bounds("setting:look.colours.back", cx).top() >= row.bottom());
        }
    }

    #[gpui_kit::test]
    fn a_long_heading_stays_in_a_narrow_column(cx: &mut TestAppContext) {
        const TITLE: &str = "Everything about how the windows of this app look and move";
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            #[file(title = "Everything about how the windows of this app look and move")]
            look: Colours,
        }
        let controls = Controls::new().badge("look", |_, _, _| div().child("3").test_text("3"));
        let options = Preset::Desktop;
        let (bench, view) = open_view(&App::default(), (480., 600.), controls, options, cx);
        let page = view.read_with(cx, |view, _| view.scroll.bounds());
        let is_in_page = |text: &gpui_kit::Bounds<_>| text.left() >= page.left();
        let title = bench.texts(TITLE, cx).into_iter().find(is_in_page);
        let badge = bench.texts("3", cx).into_iter().find(is_in_page);
        let (title, badge) = (title.expect("the heading"), badge.expect("its badge"));
        assert!(title.right() <= badge.left() && badge.right() <= page.right() - px(24.));
    }

    #[gpui_kit::test]
    fn a_line_is_only_between_two_rows(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            one: bool,
            two: bool,
            #[file(group = "Sounds")]
            three: bool,
        }
        let options = Preset::Desktop;
        let (bench, _) = open_view(&App::default(), (1000., 600.), Controls::new(), options, cx);
        let row = |id: &'static str, cx: &mut TestAppContext| {
            bench.update(cx, |window, _| {
                window.find(ElementId::Name(id.into())).bounds()
            })
        };
        let group = *bench.texts("Sounds", cx).last().expect("the group's title");
        let (one, two) = (row("setting:one", cx), row("setting:two", cx));
        assert_eq!(two.top() - one.bottom(), px(1.));
        assert_eq!(row("setting:three", cx).top(), group.bottom());
    }

    #[gpui_kit::test]
    fn an_untitled_row_is_in_line_with_its_heading(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Sound {
            /// Of the setting.
            sound: Vec<Colours>,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Names {
            names: Vec<Colours>,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            sound: Sound,
            /// Of the section.
            look: Colours,
            names: Names,
        }
        let mut app = App::default();
        app.names.names.push(Colours::default());
        let options = Preset::Desktop;
        let (bench, _) = open_view(&app, (1000., 2000.), Controls::new(), options, cx);
        let bounds = |id: &'static str, cx: &mut TestAppContext| {
            bench.update(cx, |window, _| {
                window.find(ElementId::Name(id.into())).bounds()
            })
        };
        let under = |text, heading, cx: &mut TestAppContext| {
            bench.texts(text, cx)[0].top() - bounds(heading, cx).bottom()
        };
        assert_eq!(
            under("Of the setting.", "section:sound", cx),
            under("Of the section.", "section:look", cx)
        );
        // Its icon is 4 px inside the button.
        let reset = bounds("reset:names.names", cx);
        assert_eq!(reset.left() + px(4.), bounds("section:names", cx).left());
    }

    #[gpui_kit::test]
    fn a_heading_is_the_title_of_its_only_setting(cx: &mut TestAppContext) {
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Profiles {
            profiles: Vec<Colours>,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct Sound {
            sound: String,
            volume: i64,
        }
        #[derive(Clone, Debug, Default, PartialEq, FileType)]
        struct App {
            profiles: Profiles,
            sound: Sound,
        }
        let app = App {
            profiles: Profiles {
                profiles: vec![Colours::default()],
            },
            ..App::default()
        };
        let options = Preset::Desktop;
        let (bench, _) = open_view(&app, (1000., 2000.), Controls::new(), options, cx);
        let count = |title: &str, cx: &mut TestAppContext| {
            bench.update(cx, |window, _| {
                let texts = gpui_kit::base::test_support::texts(window);
                texts.iter().filter(|text| text.text() == title).count()
            })
        };
        assert_eq!((count("Profiles", cx), count("Sound", cx)), (1, 2));
        assert!(bench.has("reset:profiles.profiles", cx));
        bench.type_into("Search settings", "profiles", cx);
        bench.settle(cx);
        assert_eq!(count("Profiles", cx), 1);
        bench.press("escape", cx);
        // This leaves only one setting of the other as well.
        let sound = Value::Str("on".into());
        bench.form.update(cx, |form, cx| {
            form.set(&key_path("sound.sound"), sound, cx);
        });
        bench.click("settings:only-changed", cx);
        bench.settle(cx);
        assert!(bench.has("setting:sound.sound", cx) && !bench.has("setting:sound.volume", cx));
        assert_eq!((count("Profiles", cx), count("Sound", cx)), (1, 2));
    }

    #[gpui_kit::test]
    fn the_bar_saves_and_discards(cx: &mut TestAppContext) {
        let (bench, _) = open(Controls::new(), Preset::Desktop, cx);
        assert!(!bench.has("settings:save", cx));
        bench.click("control:start", cx);
        assert!(bench.shows("1 unsaved change", cx));
        bench.click("settings:discard", cx);
        assert_eq!(bench.get("start", cx), Some(Value::Bool(false)));
        assert!(!bench.has("settings:save", cx));

        bench.click("control:start", cx);
        bench.click("settings:save", cx);
        bench.settle(cx);
        assert_eq!(bench.saves(), 1);
        assert!(!bench.has("settings:save", cx));
    }

    #[gpui_kit::test]
    fn a_problem_stops_saving_and_its_link_goes_there(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), pages(Depth::Section), cx);
        let set = |path: &str, value, cx: &mut TestAppContext| {
            let path = key_path(path);
            bench.form.update(cx, |form, cx| form.set(&path, value, cx));
        };
        set("delay", Value::Int(51), cx);
        go_to(&bench, &view, "shell", cx);
        assert!(!bench.has("setting:delay", cx));
        bench.click("settings:save", cx);
        bench.settle(cx);
        assert_eq!(bench.saves(), 0);
        bench.click("settings:first-problem", cx);
        bench.settle(cx);
        assert!(in_sight(&bench, &view, "setting:delay", cx));
        set("delay", Value::Int(50), cx);
        bench.click("settings:save", cx);
        bench.settle(cx);
        assert_eq!(bench.saves(), 1);
    }

    #[gpui_kit::test]
    fn ctrl_s_saves_what_is_typed_but_not_entered(cx: &mut TestAppContext) {
        let (bench, _) = open(Controls::new(), Preset::Desktop, cx);
        bench.click("control:names", cx);
        bench.update(cx, |window, cx| window.input("a", cx));
        bench.press("ctrl-s", cx);
        bench.settle(cx);
        assert_eq!(bench.saves(), 1);
        let names = Value::List(vec![Value::Str("a".into())]);
        assert_eq!(bench.get("names", cx), Some(names));
        // The input has the focus again.
        bench.update(cx, |window, cx| window.input("b", cx));
        bench.press("enter", cx);
        let names = ["a", "b"].map(|name| Value::Str(name.into()));
        assert_eq!(bench.get("names", cx), Some(Value::List(names.into())));
    }

    #[gpui_kit::test]
    fn a_save_that_is_waited_for_has_what_is_typed(cx: &mut TestAppContext) {
        let (bench, _) = open(Controls::new(), Preset::Desktop, cx);
        bench.click("control:names", cx);
        bench.update(cx, |window, cx| window.input("a", cx));
        cx.update(|cx| super::Form::save_and_wait(&bench.form, cx).detach());
        bench.settle(cx);
        assert_eq!(bench.saves(), 1);
        let names = Value::List(vec![Value::Str("a".into())]);
        assert_eq!(bench.get("names", cx), Some(names));
    }

    #[gpui_kit::test]
    fn saving_each_change_needs_no_bar(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), Preset::Live, cx);
        let mode = view.read_with(cx, |view, cx| view.form.read(cx).mode());
        assert_eq!(mode, SaveMode::Each);
        bench.click("control:start", cx);
        assert_eq!(bench.saves(), 1);
        assert!(!bench.has("settings:save", cx));
        let status = bench.form.read_with(cx, |form, _| form.status().clone());
        assert_eq!(status, Status::Idle);
    }

    #[gpui_kit::test]
    fn a_search_or_a_switch_gives_the_page_back(cx: &mut TestAppContext) {
        for layout in [
            Layout::Scroll,
            Layout::Pages {
                depth: Depth::Section,
            },
            Layout::Pages {
                depth: Depth::Subsection,
            },
            Layout::Tabs,
            Layout::DrillDown,
        ] {
            let options = Options {
                layout,
                ..Options::default()
            };
            let (bench, view) = open(Controls::new(), options, cx);
            go_to(&bench, &view, "look", cx);
            // Nothing, something elsewhere, and something inside this one.
            for text in ["zz", "delay", "front"] {
                bench.type_into("Search settings", text, cx);
                bench.settle(cx);
                bench.press("escape", cx);
                bench.settle(cx);
                assert_eq!(current(&view, cx), "look", "{text}");
            }
            // Everything is at its default.
            for _ in 0..2 {
                bench.click("settings:only-changed", cx);
                bench.settle(cx);
            }
            assert_eq!(current(&view, cx), "look");
        }
    }

    #[gpui_kit::test]
    fn who_goes_elsewhere_during_a_search_stays_there(cx: &mut TestAppContext) {
        for layout in [
            Layout::Scroll,
            Layout::Pages {
                depth: Depth::Section,
            },
            Layout::Tabs,
            Layout::DrillDown,
        ] {
            let options = Options {
                layout,
                ..Options::default()
            };
            let (bench, view) = open(Controls::new(), options, cx);
            // The first that was found, by Enter.
            go_to(&bench, &view, "look", cx);
            bench.type_into("Search settings", "delay", cx);
            bench.settle(cx);
            bench.press("enter", cx);
            bench.settle(cx);
            let found = current(&view, cx);
            assert_ne!(found, "look");
            bench.update(cx, |window, cx| {
                view.update(cx, |view, cx| view.set_query("", window, cx));
            });
            bench.settle(cx);
            assert_eq!(current(&view, cx), found);

            // Another page, while the search is on.
            let other = view.read_with(cx, |view, _| {
                let mut tops = view.sections.iter().map(|top| top.id.clone());
                tops.find(|id| *id != found && id != "look").unwrap()
            });
            bench.type_into("Search settings", "zz", cx);
            bench.settle(cx);
            go_to(&bench, &view, &other, cx);
            bench.update(cx, |window, cx| {
                view.update(cx, |view, cx| view.set_query("", window, cx));
            });
            bench.settle(cx);
            assert_eq!(current(&view, cx), other);
        }
    }

    #[gpui_kit::test]
    fn who_scrolls_during_a_search_stays_there(cx: &mut TestAppContext) {
        let (bench, view) = open(Controls::new(), Options::default(), cx);
        let last = view.read_with(cx, |view, _| view.sections.last().unwrap().id.clone());
        go_to(&bench, &view, &last, cx);
        // As a search leaves it that finds nothing in the last one, and then the user scrolls.
        view.update(cx, |view, _| view.home = Some(last.clone()));
        view.update(cx, |view, cx| {
            view.at = view.sections[0].id.clone();
            view.scroll.scroll_to_top_of_item(1);
            cx.notify();
        });
        bench.settle(cx);
        assert_ne!(current(&view, cx), last);
        assert_eq!(view.read_with(cx, |view, _| view.home.clone()), None);
    }

    #[gpui_kit::test]
    fn an_apps_row_alone_keeps_no_page_open_while_it_is_hidden(cx: &mut TestAppContext) {
        let controls = Controls::new().row("look", "token", "Token", |_, _| Button::new("token"));
        let (bench, view) = open(controls, pages(Depth::Subsection), cx);
        let back = key_path("look.colours.back");
        bench.form.update(cx, |form, cx| {
            form.set(&back, Value::Str("red".into()), cx);
        });
        bench.click("settings:only-changed", cx);
        bench.settle(cx);
        go_to(&bench, &view, "look", cx);
        assert_eq!(current(&view, cx), "look.colours");
    }

    #[gpui_kit::test]
    fn a_list_scrolls_to_a_section_or_an_apps_row(cx: &mut TestAppContext) {
        let controls = Controls::new().row("look", "token", "Token", |_, _| Button::new("token"));
        let options = Options {
            search: Some(SearchStyle::First),
            ..Options::default()
        };
        let (bench, view) = open(controls, options, cx);
        go_to(&bench, &view, "shell.inner", cx);
        assert!(in_sight(&bench, &view, "setting:shell.inner.front", cx));
        bench.type_into("Search settings", "token", cx);
        bench.settle(cx);
        bench.click("place:row:look:token", cx);
        bench.settle(cx);
        assert!(in_sight(&bench, &view, "row:look:token", cx));
    }

    #[gpui_kit::test]
    fn folding_layouts_open_the_first_from_drill_downs_first_page(cx: &mut TestAppContext) {
        let layout = |layout| Options {
            layout,
            ..Options::default()
        };
        let (bench, view) = open(Controls::new(), layout(Layout::DrillDown), cx);
        bench.update(cx, |_, cx| {
            let folding = layout(Layout::Collapsible { open: Open::First });
            view.update(cx, |view, cx| view.set_options(folding, cx));
        });
        bench.settle(cx);
        assert!(bench.has("setting:start", cx));
    }

    #[gpui_kit::test]
    fn every_preset_draws(cx: &mut TestAppContext) {
        for preset in [
            Preset::Desktop,
            Preset::Pages,
            Preset::Compact,
            Preset::Live,
        ] {
            for controls in both() {
                let (bench, _) = open(controls, preset, cx);
                bench.click("control:start", cx);
                if preset != Preset::Live {
                    bench.click("settings:save", cx);
                }
                bench.settle(cx);
                assert_eq!(bench.saves(), 1, "{preset:?}");
            }
        }
    }

    #[gpui_kit::test]
    fn the_other_layouts_draw_with_both_sets_of_controls(cx: &mut TestAppContext) {
        for controls in both() {
            let open_with = |layout, cx: &mut TestAppContext| {
                let options = Options {
                    layout,
                    ..Preset::Desktop.into()
                };
                open(controls.clone(), options, cx).0
            };
            let folded = open_with(Layout::Collapsible { open: Open::All }, cx);
            assert!(folded.has("control:start", cx));
            let steps = open_with(Layout::DrillDown, cx);
            steps.click("open:look", cx);
            steps.settle(cx);
            assert!(steps.has("setting:look.size", cx));
            steps.click("settings:back", cx);
            steps.settle(cx);
            assert!(steps.has("open:look", cx));
        }
    }
}
