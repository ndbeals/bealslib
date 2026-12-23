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

1. **At 480 px a title is one letter wide and the control runs out of the window.** The row wraps: the title has a basis of 12rem (it may
   shrink, so no hard minimum), and the control goes on a line of its own when both don't fit, 8 px under the title. Wrapping alone isn't
   enough, as the controls are 16rem wide: what is around them can shrink, and each is at most as wide as its row (text, dropdown, slider,
   tags, and the colour's input beside its picker).
2. Titles are 16 px beside 14 px controls and navigation. Title: `text_sm`, medium weight. Description: `text_sm`, muted.
3. The reset arrow is as strong as the title. It is muted.
4. A wide control (checkboxes, tags, a text area, a list) is 4 px under its description, closer than the title's own lines look. 12 px.
5. The last row of a section has a hairline with nothing under it, and a list's detail pane ends in two, 8 px apart. A hairline is drawn only
   where the thing above in the same column is also a row. The app's rows are rows. A group title, a heading, a description, an item's bar,
   name or kind is not. This holds for a page, for an item's settings and for a tagged table. In search results: between two results.
6. A section that is one setting of the same name says it twice ("Profiles", "Profiles"). On a page (not in search results, where
   no heading is above) the row then leaves its title out. The description, with the reset, the info icon and the "Advanced" tag after it, takes
   its line; with none of these there is no line. It counts what the section has without a filter, so that a search or a switch doesn't make
   titles come and go: one setting, no rows of the app, no sections inside, no description of its own.
7. Problems start in lower case ("must be 0 to 5000"). The row shows them with a capital first letter, but not when a path comes first.
   So do the save bar, for a problem that no row can show, and
   the reason why a map's key was refused. `Problem::message` and its texts in the API stay as they are; the tests of what is shown change.

### Headings (`view.rs`)

8. 20 px and 18 px headings are hard to tell apart. Top sections, folds, and a subsection that is the whole page or the first on it: `text_xl`.
   Other sections: `text_base`. All semibold. Titles of groups ("Font") would now be weaker than the rows under them: `text_sm`, semibold, in the
   foreground colour, also inside an item.
9. The heading repeats the icon that the list, tab or row beside it has. A page's headings have no icon; the list, the tabs, the folds and
   the drill-down rows keep theirs.
10. Where some siblings have an icon and others don't, the labels jump. If one of them has one, the others keep an empty slot of the same
    width: in the list, the folds and the drill-down rows. The top level and each group of subsections count apart.

### Controls (`controls/*`)

11. Buttons that are a setting's control are 24 px beside 32 px inputs ("Open file", "1 item", the kind of a tagged table, the input for a
    new key). All are the default size. What belongs to a list's column or its item's bar stays small: names, Add, move, copy, remove.
12. The kind of a tagged table opens a menu but looks like a plain button. It has the kit's caret. So has an "Add" that opens a menu;
    the caret pushes a stretched button's parts to its ends, so every "Add" is as wide as its text and at the left.
13. The slider gets shorter when its number gets longer. The number has a minimum width that
    fits "100 ms", is aligned right and never wraps. A longer one still shortens the slider.
14. Tags are 4 px from each other and from the input. 8 px.
15. Remove is drawn as a backspace key. It is a bin. The kit's default icons have none, so the crate
    brings lucide's.

### Lists (`controls/lists.rs`)

16. The items' names are centred. They start at the left, and long ones are cut off. The mark of a problem is at
    the end, where it doesn't move them. The kit's button centres its label whatever is asked, so the name is a child over the whole width and the
    button gets its accessible name by itself, as the folds do.
17. The chosen item is darker than the current entry of the sidebar, and an untitled one is muted on it, which is hard to read. Same surface as
    the sidebar's entry (`sidebar_accent`, `sidebar_accent_foreground`), and a chosen one is never muted.
18. A section that is one list is wider than the others, so its heading isn't in line with them, and closed folds jump sideways. Every
    section has the same width. 720 px is still enough for the list and its item side by side.
    Accepted: with a `content_width` under 640 px they are shown one at a time.
19. "Removed Fourth." is a short state: no full stop. Undo is a ghost button, not a link.

### Layouts (`layouts/*`, `header.rs`, `save_bar.rs`)

20. Links are for the web. The way in drill-down, the place above a search result and "1 setting needs fixing" are ghost buttons. Their
    role becomes "button", which is what they are. The padding that a ghost button brings is taken back at the left, so that its text stays in line.
21. Drill-down says the page's name in the way and again as the heading. The way has only what is above the page:
    Back, now with a label and so without a tooltip, then each section above as before, with the kit's chevron between two of them. On the page of
    a top section that is only Back.
22. A fold's arrow is indented against its own settings. The arrow starts on the same line as they do, and what lights up on hover reaches out
    over it. A fold's badge is pushed out of the column: the button leaves room for it. Between two closed folds there is 24 px of nothing: 8 px, and
    24 px after an open one.
23. Drill-down rows are a card each, 16 px apart: 8 px.
24. A tab's icon touches its edge. It has the same padding there as a title.
25. The list of sections and the handle beside it both draw a line. In the crate's
    layouts only the handle does. `Page::nav` is public and keeps its line, for a `Layout::Custom` without a handle.
26. The pane beside a section isn't in line with the page and nothing separates them. It has the page's padding (24 px) and one hairline: at
    its left over the whole height, or under it when it is above the page. There it is as wide as the content and centred like it.
27. At 480 px the search field is 70 px wide. The switches wrap under it, both together, and it has a basis of 12rem. In a wide
    window the input is at most 28rem, with the switches at the right. Without a search there is no empty line.
28. The save bar's text is 16 px and its buttons are small. `text_sm`, and buttons of the default size. "1 unsaved change" is muted.
    "1 setting needs fixing" has the warning icon.
29. "Clear the search" is "Clear search", and the text above it is `text_sm`. So is the label "Name" of a map's item.
30. The first search result is 8 px under the header, where pages start at 24 px. It starts there too.

### The gallery

31. Its pane pads what the page already pads, and a sentence there and in "Access token" is 16 px. Fixed in the sample, as apps copy from it.

## The second look

After the review, from the new pictures:

32. A title was still as far from its description as from the row's edge. Nothing between the two beyond their line height, and 12 px above and
    under a row.
33. The slider's number has room for "0.95" without a unit, and for "100 ms" with one.
34. A tab's icon is 8 px from its title: the kit pads the title at both sides.
35. Where a list and its item are shown one at a time, no name is marked as open.
36. The list of sections marks one with a problem, as the tabs, folds and drill-down rows do.
37. The sample's group "Actions" is "Automation", as it has a setting "Actions", and its badge is muted.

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
  `settings:*`), accessible names and keys stay, and roles but for the links (20): apps and tests find things by them.
- No public item changes its signature.
- No raw colours. `px` only where the kit takes nothing else.

## How it is checked

- The crate's tests, with a new one for each fix that has logic: the row that wraps (1), the hairlines between rows (5, by what is drawn
  only), the title left out (6), the capital letter (7), the icon slots (10), the way without the page itself (21).
- `--shots` before and after, in light and dark, against this list.
