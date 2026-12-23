# beals-gui slice 10: drill-down

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-10-drill-down-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slices 7 and 8.

**`Layout::DrillDown`**, as on a phone or in Windows' own settings: for a narrow window or a deep tree.

- The first page lists the top sections: icon, title, the first line of the description, an arrow. A click opens that section's page: its own settings, then its subsections as rows of the same kind.
- Above each page but the first: a back button and the way there (`Overlay › Colours`), where each step is a link.
- Back is the button, Alt+Left, the mouse's back button, and Escape when no search is on and no input has the focus. On the first page Escape goes on to the app.
- Going back lands where the list was scrolled to, with the focus on the row that was opened.
- A row shows the marks of slice 9: how many settings in it aren't at their default, and a problem.
- A section without anything but one subsection still gets its page: skipping it would make "back" surprising.
- Search is `SearchStyle::Results` here whatever the option says, but for `First`: a filtered first page would hide where the matches are. Clicking a result opens its page with
  the whole way there, so back works. With "only changed" on, pages show only what is left.
- No list at the side. `current()` is the open section, or `""` on the first page; `go_to("")` goes there.
- `Page` hands the way to an app's own layout as `path_to(section)`.

The same page stack serves lists inside items (slice 11).
