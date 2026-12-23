# beals-gui slice 8: search, Basic / Advanced, only changed

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-08-search-filters-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slice 7.

## Intent

Find a setting in any layout. All three are filters on the tree, before a layout sees it, so each new layout has them for nothing.

## Search

- A setting matches if **every word of the query starts a word** of its title, description, key, keywords, group, choices or its sections' titles. Case and
  accents don't count (`to_lowercase`; accents are folded only for Latin letters). `_`, `-`, `.` and a capital inside a word split words: `theme_mode` is found by "mode".
- An app's added rows (`Controls::row`) match by title.
- **`SearchStyle::Filter`** (default): the layout stays and shows only what matches; the list at the side too; a page layout goes to the first section with a
  match if the current one has none.
- **`SearchStyle::Results`**: while there is a query, one flat list replaces the layout: each row with its section above it as a link that ends the search and
  shows the setting in its place. Best matches first: in the title, then keywords and key, then the rest; tree order within each.
- **`SearchStyle::First`**: the search-first page. The flat list always, with all settings when the query is empty, and no list at the side.
- Search looks at advanced settings too, whatever the switch says, and marks them "Advanced". Nothing found: "No setting matches", with a button that clears.
- Ctrl+F focuses the field, Escape clears it, Enter goes to the first match, all as actions.

## Basic / Advanced

A switch in the header, off at first, there only if the tree has an advanced setting. `Options::advanced` sets how it starts; `SettingsView::advanced()` lets the app remember it. A section
whose settings are all advanced goes with them. **An advanced setting that isn't at its default stays hidden, but the switch says how many there are** ("Advanced (2 changed)"), so nobody
hunts for it.

## Only changed

A switch that keeps only settings that aren't at their default (`Form::is_default`), saved or not. A setting that is reset **stays until the switch is
flipped or the page changes**, so rows don't jump away under the mouse. Nothing changed: "Everything is at its default".

A list or map counts as one setting here. A map entry or shipped item that equals its default can still count as changed, since `beals-config`'s own comparison doesn't know
`missing_is_default` and `shipped`: slice 11 treats both.

The filters add up. The switches are options (slice 7): off means not on the page.
