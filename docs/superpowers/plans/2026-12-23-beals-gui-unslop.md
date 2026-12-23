# beals-gui design pass: plan

Spec: [2026-12-23-beals-gui-unslop-design.md](../specs/2026-12-23-beals-gui-unslop-design.md). Numbers in brackets are its items.
One subagent for each task, one after the other: they share a build and the tests. Each ends with a commit.

**For every task**

- Paths are relative to `crates/beals-gui/src/settings/`. Read a file before changing it, and check each kit call in the kit's source.
- Write the test first where the task names one. Tests use `testing.rs` (`Page`, `open_view`), `bench.shows`, `bench.has` and
  `window.find(id).bounds()`.
- An existing test may change only where the spec changes what it asserts (a text, a role, a place). Say which and why in the report.
- Run `mise exec -- cargo nextest run -p beals-gui --all-features`, then `mise exec -- cargo fmt -p beals-gui` and
  `mise exec -- cargo clippy -p beals-gui --all-targets --all-features`. No warnings.
- Look at the result: `mise exec -- cargo run -p beals-gui --example gallery --all-features -- --shots <scratch folder>`, then read the
  pictures that the task names, in light and dark. Fix what isn't as the spec says before you commit.
- Smallest diff. No new options, no public signature changes, theme tokens and rem helpers only.

## Task 1: rows, headings and simple controls

Files: `row.rs`, `view.rs`, `controls/{choice,tags,text}.rs`. Items 1 to 9, 11 to 15 as far as they are in these files, 29.

- [ ] Row (1, 2, 3, 4): `frame` in `row.rs`. The line wraps (`flex_wrap`, `gap_x_4`, `gap_y_2`), the words have grow 1, shrink 1, basis
  `rems(12.)` and `min_w_0`, and what is around the control has `min_w_0().max_w_full()` in place of `flex_none`. `max_w_full` on the
  controls that are `w_64` or `w_40`. A wide control is `gap_3` under the words.
- [ ] Problems (7): one `sentence(&str) -> String` helper in `row.rs` for the capital letter, used by the row (not with a path before it) and by
  the save bar's `problem` (both callers) and the refused key in `controls/lists.rs`.
- [ ] Hairlines (5): a row draws none itself, as now. Where rows are listed (`Page::body`), a `border_t_1` goes on a row whose
  predecessor in `parts` was a row too. Put that in one helper that Task 2 can use in `controls/lists.rs` and Task 3 in the results.
- [ ] Title left out (6): a flag in `Around`, set by `Page::body` only, from the unfiltered section (`self.all`, `self.controls.rows`).
- [ ] Headings (8, 9): `Page::section`. No icon. Big if it is a top section or the first section on the page.
- [ ] Group titles (8), the slider's number (13), tags (14), "Open file" (11), the bin as `row::bin()` or another place that
  `controls/lists.rs` reaches (15; the SVG is `trash.svg` of gpui-kit-assets, with a comment naming lucide), the empty state (29).
- [ ] Tests: in a window 480 wide with the sidebar, the control of a text setting ends inside its row and the next row starts below it (1); a
  section of one list of the same name shows that name once and still has its reset, and a search doesn't change which titles are left out (6); a problem
  starts with a capital, one with a path before it doesn't (7).
- [ ] Pictures: `desktop`, `everything`, `problem`, `narrow`, `page-list`, `nothing`.

## Task 2: lists and maps

File: `controls/lists.rs`. Items 5, 7, 8, 11, 12, 15 to 17, 19, 29 for what is in it.

- [ ] Names (16, 17): a child over the whole width with the cut-off title and the mark at the end; `accessibility_label` is the title (say
  "needs attention" with a problem, as `collapsible::spoken` does). The chosen one has `sidebar_accent` and its foreground.
- [ ] Every "Add" button hugs its text at the left; one with a menu has the caret (12). Kind buttons: default size where they are a
  setting's control (`tagged`), small in an item's bar; both with the caret.
- [ ] Hairlines between an item's rows with Task 1's helper (5). Group titles as on a page (8).
- [ ] "Removed Fourth", Undo as a ghost button (19). The bin (15), in the item's bar and beside a map's values. "Name" is `text_sm` (29).
- [ ] Tests: the names of two items start at the same x, also when one has a problem (16).
- [ ] Pictures: `everything`, `page-list`, `narrow-list`.

## Task 3: layouts, header and save bar

Files: `layouts.rs`, `layouts/*.rs`, `header.rs`, `save_bar.rs`, and `view.rs` for `nav` and `is_list`. Items 10, 18, 20 to 28, 30.

- [ ] One width for every section; delete `Page::is_list` (18).
- [ ] Icon slots (10): one helper that gives a section's icon, an empty one of the same size, or none if no sibling has one. Used in the list,
  the folds and the drill-down rows. The tabs need none.
- [ ] Folds (22), their badge, drill-down rows (23), the way (21), tabs' icons (24).
- [ ] The list without its own line beside a handle (25): private, `Page::nav` stays as it is. The pane (26).
- [ ] Header (27). Save bar (28). Ghost buttons in place of links (20), in line with what is under them. The first result (30), hairlines between
  results (5).
- [ ] Tests: labels in the list start at the same x with and without an icon (10); the way to `look.colours` has `way:look` and not the page's own
  title a second time (21); a fold's badge ends inside its row (22); in a window 480 wide the search field is at least 12rem wide (27).
- [ ] Pictures: all.

## Task 4: the gallery and the docs

Files: `examples/gallery/{main,sample}.rs`, `README.md`, `docs/superpowers/plans/2026-12-22-beals-gui-followups.md`.

- [ ] The sample (31): no padding of its own in the pane, `text_sm` there and in "Access token", muted in the latter.
- [ ] README: `--shots` beside the gallery's command, and "opens beside" texts that the pass made wrong, if any.
- [ ] Follow-ups: "Nobody has looked at a page yet" is no longer so. Say what was looked at and what wasn't (a real window, Windows' fonts, a
  screen reader), and add the tooltip that the keyboard can't reach.

## After the tasks

A review of the whole branch by another subagent, its fixes, a second look at all pictures against the unslop checklist, those fixes, then
`mise run lint` and `mise run test` once, and the merge into `main` (local only).
