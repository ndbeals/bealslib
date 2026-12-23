# beals-gui: a design pass over the settings pages

The first look at the pages that `beals-gui` draws. Until now all tests were headless and nobody had seen one. The pictures come
from `cargo run -p beals-gui --example gallery --all-features -- --shots <folder>`, which draws the gallery offscreen in light and dark.

Rules: the unslop skill (polish mode) and the gpui-kit Design Guides. Where they differ, the Design Guides win.

## Verdict: light slop

No gradients, glows, emoji, hype or loud colours. What is wrong is craft: alignment, density, repeated titles, and one layout that
breaks. So the palette, the kit's components, the features and the order of things stay.

## Direction

- **Product.** Settings windows for small desktop tools, made from a config struct, for people who also edit the file by hand.
- **Character.** Exact, dense, plain-spoken.
- **World.** A well-kept config file: one key per line, values in one column, a mark where something differs from the default.
- **Moments.** None is added. The content is the app's own controls (a colour, a slider, its `beside` pane).
- **Signature.** The mark of what was changed: the reset arrow by a title and "n changed" on a closed section, always quiet, always the
  same.

The crate has no palette or font of its own: an app's theme decides. Everything below uses theme tokens and rem helpers.

## Findings and fixes

### Rows (`row.rs`, `view.rs`)

1. **At 480 px a title is one letter wide and the control runs out of the window.** The title gets at least 12rem and the row wraps: the
   control goes on a line of its own when both don't fit. A control is never wider than its row.
2. Titles are 16 px beside 14 px controls and navigation. Title: `text_sm`, medium weight. Description: `text_sm`, muted.
3. The reset arrow is as strong as the title. It is muted.
4. A wide control (checkboxes, tags, a text area, a list) is 4 px under its description, closer than the title's own lines look. 12 px.
5. The last row of a section has a hairline with nothing under it, and a list's detail pane ends in two, 8 px apart. Hairlines go only
   **between** rows, on the page and inside an item.
6. A section that is one setting of the same name says it twice ("Profiles", "Profiles"). The row then leaves its title out and keeps
   the description, the reset and the id. Not when the section has a description, more settings or rows of the app.
7. Problems start in lower case ("must be 0 to 5000"). The row shows them with a capital first letter, but not when a path comes first.
   `Problem::message` and its texts in the API stay as they are.

### Headings (`view.rs`)

8. 20 px and 18 px headings are hard to tell apart. Top sections: `text_lg`. Sections inside: `text_base`. Both semibold.
9. The heading repeats the icon that the list, tab or row beside it has. A page's headings have no icon; the list, the tabs, the folds and
   the drill-down rows keep theirs.
10. Where some siblings have an icon and others don't, the labels jump. If one of them has one, the others keep an empty slot of the same
    width: in the list, the folds and the drill-down rows. The top level and each group of subsections count apart.

### Controls (`controls/*`)

11. Buttons that are a setting's control are 24 px beside 32 px inputs ("Open file", "1 item", the kind of a tagged table, the input for a
    new key). All are the default size. Actions on a list's item stay small.
12. The kind of a tagged table opens a menu but looks like a plain button. It has the kit's caret. So has an "Add" that opens a menu.
13. The slider gets shorter when its number gets longer. The number has a fixed width and is aligned right.
14. Tags are 4 px from each other and from the input. 8 px.
15. Remove is drawn as a backspace key. It is a bin.

### Lists (`controls/lists.rs`)

16. The items' names are centred. They start at the left, with room at the end for the mark of a problem, so that it doesn't move them.
17. The chosen item is darker than the current entry of the sidebar, and an untitled one is muted on it, which is hard to read. Same surface as
    the sidebar's entry (`sidebar_accent`, `sidebar_accent_foreground`), and a chosen one is never muted.
18. A section that is one list is wider than the others, so its heading isn't in line with them, and closed folds jump sideways. Every
    section has the same width. 720 px is still enough for the list and its item side by side.
19. "Removed Fourth." is a short state: no full stop. Undo is a ghost button, not a link.

### Layouts (`layouts/*`, `header.rs`, `save_bar.rs`)

20. Links are for the web. The way in drill-down, the place above a search result and "1 setting needs fixing" are ghost buttons.
21. Drill-down says the page's name in the way and again as the heading. The way has only what is above the page. Back has a label.
    The `›` letters are the kit's chevron.
22. A fold's arrow is indented against its own settings. It starts on the same line as they do. Closed folds are 56 px apart: 12 px between
    two closed ones, 24 px after an open one.
23. Drill-down rows are a card each, 16 px apart: 8 px.
24. A tab's icon touches its edge. It has the tab's own padding.
25. The list of sections and the handle beside it both draw a line. Only the handle does.
26. The pane beside a section isn't in line with the page and nothing separates them. It has the page's padding (24 px) and one hairline: at
    its left, or under it when it is above the page.
27. At 480 px the search field is 70 px wide. The switches wrap under it, and it is at least 12rem wide. In a wide window it is at most 28rem,
    with the switches at the right.
28. The save bar's text is 16 px and its buttons are small. `text_sm`, and buttons of the default size. "1 unsaved change" is muted.
    "1 setting needs fixing" has the warning icon.
29. "Clear the search" is "Clear search".

### The gallery

30. Its pane pads what the page already pads, and a sentence there and in "Access token" is 16 px. Fixed in the sample, as apps copy from it.

## Left as it is

- The kit's own geometry: the sidebar's gaps, switches, number inputs, segmented buttons.
- A heading under a tab or beside a list that has the same name: it holds the app's badge and the description, and names the page for a
  screen reader.
- `Options::content_width` in pixels, and the widths at which panes stack: public API and measured sizes.
- The contrast, theme, overlay and icon helpers, and `beals-window-state`: they draw nothing.
- No new options. No motion, images or story video.
- A description in a tooltip can't be reached by keyboard. That was so before; it goes to the follow-ups.

## Constraints

- The ids of elements (`setting:`, `reset:`, `problem:`, `section:`, `nav:`, `fold:`, `open:`, `way:`, `place:`, `entry:`, `mark:`,
  `settings:*`), roles, accessible names and keys stay: apps and tests find things by them.
- No public item changes its signature.
- No raw colours. `px` only where the kit takes nothing else.

## How it is checked

- The crate's tests, with a new one for each fix that has logic: the row that wraps (1), the hairlines between rows (5, by what is drawn
  only), the title left out (6), the capital letter (7), the icon slots (10), the way without the page itself (21).
- `--shots` before and after, in light and dark, against this list.
