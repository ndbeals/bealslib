# beals-gui slice 9: tabs and collapsible sections, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-09-tabs-collapsible.md`. Spec:
[slice 9](../specs/2026-12-22-beals-gui-09-tabs-collapsible-design.md). Limits as in slice 1's plan. Not compiled. Relies on slice 7's `Layout`, `Page`,
`SettingsView::{go_to, show, current}`.

## Task 1 **[self]**

`Layout::Tabs`, `Layout::Collapsible { open: Open }`, `pub enum Open { First, All, None, One }`; `open: Vec<String>` (section ids) in the view; `go_to` and `show` for both; `Preset::Compact`. A helper on `Page` for both files:
`fn mark(&self, section: &Section, cx: &App) -> Mark { changed: usize, problem: bool }`.

## Task 2: `src/settings/layouts/tabs.rs` **[gemini]**

`pub(super) fn tabs(page: &Page, view: &SettingsView, window, cx) -> AnyElement` with the kit's `TabBar` (`menu(true)`, `selected_index`, `on_click`) over `Page::section(section, true, ..)`. If the current section is filtered away, the first one is current.

## Task 3: `src/settings/layouts/collapsible.rs` **[gemini]**

The same signature, with the kit's `Collapsible` or `Accordion`, whichever takes our own open state. The heading is a button for the keyboard and says to a screen reader whether it is open.

## Tests, headless

Slice 7's test over every layout gains both. Tabs: a click shows only that section's rows; a problem marks its tab. Collapsible: each `Open`; the count on a folded heading; a search opens, clearing folds again; `show` opens.

Commit: `feat(beals-gui): settings in tabs or collapsible sections`.
