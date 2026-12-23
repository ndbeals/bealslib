# beals-gui slice 7: the settings view, its first layouts and presets, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-07-layouts.md`. Spec:
[slice 7](../specs/2026-12-22-beals-gui-07-layouts-design.md). Limits as in slice 1's plan. Not compiled. Relies on slice 5's `Tree`, `Section`,
`Form` and slice 6's `Controls`, `SettingField`, `row`, `Descriptions`.

## Task 1: view, options, parts **[self]**, first: `src/settings/view.rs`, `options.rs`

```rust
pub enum Layout { Scroll, Pages { depth: Depth }, Custom(Rc<dyn Fn(&Page, &mut Window, &mut Context<SettingsView>) -> AnyElement>) }
pub enum Depth { Section, Subsection }
pub enum Preset { Desktop, Pages, Compact, Live }
#[derive(Clone)]
pub struct Options { /* the spec's table */ }
impl From<Preset> for Options;  impl Default for Options; // Desktop

pub struct SettingsView {
    form: Entity<Form>, controls: Controls, options: Options,
    tree: Rc<Tree>,           // all of it
    at: String,               // the current Section::id
    scroll: ScrollHandle, focus: FocusHandle,
}
impl SettingsView {
    pub fn new(form: &Entity<Form>, controls: Controls, options: impl Into<Options>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn set_options(&mut self, options: impl Into<Options>, cx: &mut Context<Self>);
    pub fn options(&self) -> &Options;
    pub fn current(&self) -> &str;
    pub fn go_to(&mut self, section: &str, window: &mut Window, cx: &mut Context<Self>);
    pub fn show(&mut self, path: &KeyPath, window: &mut Window, cx: &mut Context<Self>);
}
/// What there is to draw in this frame.
pub struct Page { pub sections: Rc<Vec<Section>>, /* what the parts need */ }
impl Page {
    /// Heading, description, groups with their rows, the rows the app added; `nested`: its subsections too.
    pub fn section(&self, section: &Section, nested: bool, window: &mut Window, cx: &mut Context<SettingsView>) -> AnyElement;
    pub fn nav(&self, window: &mut Window, cx: &mut Context<SettingsView>) -> AnyElement;
}
```

- `Page::sections` comes from `fn visible(&self, cx) -> Rc<Vec<Section>>`: here the whole tree, in slice 8 filtered. Every layout must take its sections from
  `Page`, so that the filters work on all of them.
- `new` sets the form's save mode from the options, observes the form, and resolves the current section to the first one.
- Focusing for `show`: the control's focus handle by `field.id("input")` where it has one, else the row scrolls into view (check when building what the kit
  offers for switches).

- `Controls` gains `beside(self, section: &str, draw)` and `badge(self, section: &str, draw)`, `draw: impl Fn(&Entity<Form>, &mut Window, &mut App) -> E + 'static`; `Page` gains `fn beside(&self, section: &Section, ..) -> Option<AnyElement>`, which each layout docks
  (tests: the pane is there for its section and not for another; the badge is in the list).

## Task 2: `src/settings/layouts/scroll.rs` **[sonnet]**

One scrolled column with each section and subsection as a direct child in tree order, so that `ScrollHandle`'s item calls (`top_item`,
`scroll_to_top_of_item`, `bounds_for_item`) work by index. `fn marked(tops: &[f32], view_top: f32, at_end: bool) -> usize` is a plain function: the last one whose top
is at or above the view's top, or the last of all at the end. After a click, the clicked one stays marked until the user scrolls. Add space under the last section so
that it can reach the top.

## Task 3: `src/settings/layouts/pages.rs` **[sonnet]**

Both depths. Changing the page puts the scroll back to the top. The nav is `Page::nav` with the current page marked.

## Task 4: `src/settings/save_bar.rs` **[gemini]**

`pub(super) fn save_bar(view: &SettingsView, window, cx) -> Option<AnyElement>`, as the spec says, and the read-only line. Ids `settings:save`,
`settings:discard`, `settings:first-problem`.

## Tests (headless, one derived struct with two levels)

- `marked`: top, middle, end, one section.
- each layout: which sections and rows are on the page and in the nav, by their ids; **the same controls and form with each `Layout` in turn**
- `Scroll`: `go_to` scrolls, scrolling marks; `Pages`: `go_to` changes the page, both depths; a section without items of its own
- `show` on a setting on another page brings its row; an app's `Custom` layout gets the parts and draws a row
- the sidebar on the right is after the content
- the bar: appears with the first change, Save writes, Discard restores, a blocking problem turns Save off and its link shows the row; not there in `Live`
- every preset builds and draws

Commits: `feat(beals-gui): settings pages in one scroll or a page each`, `feat(beals-gui): presets and the save bar`. README: the short example, the options, the presets.
