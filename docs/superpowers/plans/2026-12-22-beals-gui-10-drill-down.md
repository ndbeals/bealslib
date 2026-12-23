# beals-gui slice 10: drill-down, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-10-drill-down.md`. Spec:
[slice 10](../specs/2026-12-22-beals-gui-10-drill-down-design.md). Limits as in slice 1's plan. Not compiled. Relies on slice 7's `Page`, `SettingsView`, slice 8's results list,
slice 9's `Page::mark`.

## Task 1: the stack **[self]**

```rust
/// In `SettingsView`; `at` becomes the last one's section.
struct Step { section: String, scroll: Point<Pixels> }   // where the page before it was scrolled to
impl SettingsView { pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool; } // false on the first page
impl Page { pub fn path_to(&self, section: &str) -> Vec<&Section>; }
```

`go_to(section)` in this layout builds the stack from `path_to`. Action `settings::Back`, bound with slice 8's keys; `MouseButton::Navigate(NavigationDirection::Back)`. A section that is filtered away: the nearest one above it that is left.

## Task 2: `src/settings/layouts/drill_down.rs` **[sonnet]**

`pub(super) fn drill_down(page: &Page, view: &SettingsView, window, cx) -> AnyElement`. Rows are buttons with ids `open:<section id>`; the back button is `settings:back`.

Tests, headless: the first page lists the top sections only; opening two levels, the way there and each link; back by button, key and at the first page; the scroll and focus come back; `show` on a deep setting builds the way; a search result does too;
Escape order: search, then back, then the app; slice 7's test over every layout gains it.

Commit: `feat(beals-gui): drill-down settings pages`.
