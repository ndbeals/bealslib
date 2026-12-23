# beals-gui slice 9: tabs and collapsible sections

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-09-tabs-collapsible-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slice 7; search in it needs slice 8.

- **`Layout::Tabs`**: a tab for each top section, with its icon, across the top; its subsections under each other below. Tabs that don't fit go into the kit's menu at the end of the bar. Arrow keys move
  between tabs. No list at the side. Best for up to about seven sections in a small window; `Preset::Compact` now uses it.
- **`Layout::Collapsible { open: Open }`**: every top section is a heading that folds, all in one scroll; subsections are always open inside it. `Open::First` (default), `All`, `None` say how it starts,
  `Open::One` closes the others when one opens. No list at the side.
  - A folded heading shows how many of its settings aren't at their default, and a mark if one has a problem: nothing wrong is hidden in it.
  - While a search or "only changed" is on, all that is left is open; afterwards it is as it was.
- With tabs, a tab with a problem has the mark too. In both, `show(path)` opens the tab or section.
- Which tab or section was open isn't remembered over restarts: `current()` and `go_to()` let an app do it.
