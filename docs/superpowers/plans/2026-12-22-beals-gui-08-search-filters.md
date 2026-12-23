# beals-gui slice 8: search, Basic / Advanced, only changed, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-08-search-filters.md`. Spec:
[slice 8](../specs/2026-12-22-beals-gui-08-search-filters-design.md). Limits as in slice 1's plan. Not compiled. Relies on slice 5's `Tree` and
`Form::is_default`, slice 7's `SettingsView::visible`, `Page` and `Options`.

## Task 1: `src/settings/search.rs` **[gemini]**, no GPUI

```rust
pub(super) struct Query(Vec<String>);
impl Query {
    pub fn new(text: &str) -> Query;
    pub fn is_empty(&self) -> bool;
    /// `None`: no match. Lower is better: 0 title, 1 keyword or key, 2 anything else.
    pub fn rank(&self, sections: &[&str], group: Option<&str>, item: &Item) -> Option<u8>;
    pub fn matches_text(&self, text: &str) -> bool;
}
fn words(text: &str) -> impl Iterator<Item = String>;
```

The rank is the worst of its words' best places. Tests: each place a word can match; all words needed, in any order and place; starts of words only
("ark" doesn't find "dark"); `theme_mode`, `themeMode` by "mode"; case and "é"; empty matches all; ranks.

## Task 2: `src/settings/filter.rs` **[self]**

```rust
pub(super) struct Filter<'a> { pub query: &'a Query, pub advanced: bool, pub changed: Option<&'a dyn Fn(&KeyPath) -> bool> }
/// Sections with what is left; empty ones go, unless something inside them is left.
pub(super) fn visible(tree: &Tree, filter: &Filter, rows: &dyn Fn(&str) -> bool) -> Vec<Section>;
/// For the flat list, best first.
pub(super) fn results(tree: &Tree, filter: &Filter) -> Vec<(Vec<String>, Rc<Item>)>; // section titles, item
```

`SettingsView` gets `query`, `advanced`, `only_changed`, and `kept: Vec<KeyPath>`: settings that were changed when the switch went on or have been since, which stay until it is flipped or
the page changes. Recompute only when the query, a switch, the page or the form changes, not on each frame.

Tests on a small tree: each filter, two together, empty sections, a parent whose only match is in a subsection, results' order.

## Task 3: header and flat list **[sonnet]**: `src/settings/header.rs`, `src/settings/layouts/results.rs`

```rust
pub enum SearchStyle { Filter, Results, First }     // Options::search: Option<SearchStyle>, replacing the bool
impl SettingsView {
    pub fn set_query(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>);
    pub fn advanced(&self) -> bool;
    pub fn set_advanced(&mut self, on: bool, cx: &mut Context<Self>);
    pub fn set_only_changed(&mut self, on: bool, cx: &mut Context<Self>);
}
```

Actions `settings::Find`, `ClearSearch`, `FirstMatch`, bound in a key context of the view (`SettingsView`) by `settings::init(cx)`, which the README names; without it only the keys are missing.
Escape with an empty query goes on to the app.

Tests, headless, on each layout there is so far: typing shows only matches; the current page moves to one that has a match; clearing brings all back; `Results` shows the section and its link ends the search at the
row; `First` has everything and no side list; the switch isn't there without advanced settings, and counts changed ones; only changed: the row stays after its reset, and goes after a flip.

Commits: `feat(beals-gui): search settings in every layout`, `feat(beals-gui): advanced and changed-only switches`.
