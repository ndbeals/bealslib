# beals-gui follow-ups

## What an app notices

- `beals_config::Labels` no longer has `Eq`, because a hint's step is an `f64`. `PartialEq` stays.
- A `Labels { .. }` that names every field needs `..Labels::default()`, for the new `hints`. None of alt-tab, tavo and
  PCPanel-rs has one.

## Not checked

- Windows: `beals-gui` was only type-checked for it, from Linux. Linking its tests with the resource file that zig's
  compiler makes (`.github/cross/zigrc.sh`), and running them, happens in CI first.
- The `apt-get` step of CI's Linux job, and how long CI takes with GPUI in it (its jobs stop after 60 minutes).
- Redraws on gpui-kit 1.1. With 1.0, tavo's window stopped redrawing until it was moved. tavo's own notes say
  gpui-fast 0.1.24 has the fix and no longer ask for a look, but no look is recorded.
- `beals-window-state` on real screens, by eye: a monitor taken away or put back, a changed resolution or scale, a
  minimum larger than the screen. On Windows: a window closed while minimized from maximized (it should reopen
  maximized), and signing out with the window open. On Wayland, where the compositor places windows: size and
  maximized, over several restarts, with the kit's own window border and with a fractional scale. The window must
  neither grow nor shrink. Closing it while fullscreen or maximized may still make it larger by its shadow.
- On Windows with the taskbar at the top or left: a window is now noted from `Window::bounds`, by reading GPUI's code. To
  see: move it, close and open it twice, and it must not move. Then close it from the taskbar while it is minimized, try
  a snapped window, and monitors with different scales.
- The new crates weren't built for Windows from slice 3 on, nor for macOS (where they are empty). CI does both.
- The overlay's `remove_frame` and `click_through` were neither compiled nor run on Windows: the code comes from
  PCPanel-rs, adapted by reading from `windows` 0.62 to 0.101. To see by eye: no border or shadow around the overlay,
  clicks reach what is under it, and the window or game under it keeps the focus.
- **The looks in a real window.** The [design pass](2026-12-23-beals-gui-unslop.md) only looked at pictures from the gallery's
  `--shots`: each layout, a problem, unsaved changes, search results, a pane and 480 px wide windows, in the kit's light
  and dark themes, with a Linux font. Nobody has looked at a real window yet
  (`cargo run -p beals-gui --example gallery --all-features`): hover, focus, open menus and tooltips, animations, scrolling and the
  marks in the list meanwhile, dragging the list's width. Nor at Windows' fonts, an app's own theme or long titles.
- With a screen reader, and by keyboard only.
- How a page with several hundred settings scrolls and types.

## Known limits

- With `SaveMode::Each` the colour picker saves at each step of its sliders: the kit tells of no release.
- In a list without an `id_key`, an item is known by its place. If the file changes while something is typed there and not
  entered yet (only with `SaveMode::Each`), the text can go to the item that is in that place now.
- With `Controls::with_widgets`, a dropdown or colour picker that is open in a list's item closes when a reload moves the item:
  its state is kept by its place. Text that is typed stays. Known from reading, not from a test.
- Adding, moving or removing an item drops the refused texts of all items in that list, such as "abc" in a number: they
  belong to a place, and the places have changed. The settings keep their last good value.
- On Windows, a window closed while maximized or fullscreen still notes its restored place as Windows gives it, which is off
  by a taskbar at the top or left. `Window::bounds` doesn't have that place.
- A store that answers later than it saves shows an old value without a note if a reload brings another one meanwhile: `n = 1` is
  being saved, by hand it becomes 2, then the answer comes. The form shows 1; what is stored stays 2.
- With `SaveMode::Each`, one change that can't be merged with a hand edit (a low limit that is now above the high one) fails every
  later save too, until one of the two is changed. The message says why.
- What can't be told apart stays one value: if the form and a hand edit both changed it, the form's counts, with a note. That is a
  list without ids if its length changed or both changed the same place, an entry that one side deleted, and a table that one
  side made another kind. `MergeRules::by_field` in beals-config has all of them.
- A store that answers later than it saves, as one for a daemon does: if a setting was changed elsewhere before the save, in the
  form while it runs, and elsewhere again with a reload before the answer, the form can't tell the order and can drop the user's
  change without a note. A `FileStore` answers at once, so it has no such time.
- An optional table that a change made goes again when a reset or `Form::clear` leaves nothing set in it. It stays if the setting is put back
  by hand (a switch on and off), if it is in a list's item, and once the form was opened anew. No page has a button to take one out; an
  app can with `Form::clear`, from a `Controls::row`. tavo, the app that would save each change, has no optional table in its settings.
- An app's `Controls::row` can't use the whole width (`Controls::wide` is for settings), and there are none inside a list's item. PCPanel-rs'
  tokens for each Home Assistant server need a control at a path of the item, or a page of the app's own.
- "Advanced (3 changed)" doesn't count the settings inside a list's items.
- With "Advanced" off, a top section with only advanced settings has no heading or tab, so nothing marks a problem in it. The
  save bar says it.
- A theme without a `mode` rejects its whole file, as in the apps today. The kit takes it as light.
- `SettingsView::show` opens an item inside a list, but focuses the list and not the setting in it.
- Without the "Advanced" switch (`Preset::Compact`), only a search finds advanced settings.
- A `Controls::row` is at the end of its section, has no description and is found only by its title and its section's.
- `Form::save` gives nothing to wait for: ask `is_dirty`, then listen for `FormEvent::Saved` or `SaveFailed`.
- A secret is no part of `Form::is_dirty` or the save bar, so its row saves it itself.
- A setting that is a number or a table has no control ("Edited in the file").
- `SettingField::read` and `write` are only for types without a context.
- With `FileStore::lenient`, a problem in a list's item is said on the list, with its line in the file, as an item that can't
  be read isn't in the form and the others have other places there.
- The colour control takes `#rrggbb` only with the kit's picker, and also 3, 4 and 8 digits and no `#` with
  `Controls::with_widgets`. A pick writes `#rrggbb`, without an alpha.
- With `Controls::with_widgets`, the sidebar, the tabs, the headings of folding sections and the rows that open a page are still
  the kit's, in the theme that the app gave it. `beals-widgets` has nothing for the first two, and its `Button` can't hold more
  than an icon and a label. An app can draw its own with `Layout::Custom`.
- With `Controls::with_widgets`, parts of the [design pass](2026-12-23-beals-gui-unslop.md) are missing where `beals-widgets`
  draws: in a narrow window a row doesn't put its control under the title, titles and the space around rows are the style's,
  every button but the reset arrow is the style's default size, and in a list a problem's mark is before the name and the chosen one
  looks as the style says. A row without a title is drawn with the kit's layout, as a `SettingRow` needs one.
- With `Descriptions::Tooltip` (`Preset::Compact`), the keyboard can't reach a setting's description: the icon that shows it only
  reacts to the mouse.
- `SettingsView::show` keeps the path it was asked for in the form, so of two views of one form, either can open the item that
  was meant for the other. And a double click on Remove takes two items, of which Undo brings back the last.

## Left out on purpose

- **Undo.** alt-tab's settings window has none over its settings; only its rule editors have one, and they stay in the app (see
  the [migration notes](2026-12-22-beals-gui-migration.md)). `beals-files` has a history for files, which `Form` doesn't use.
- **Settings that depend on others**, such as one that is off while another is.
- **Renaming an id that other settings refer to.** The shape doesn't say which do. An app that has such a setting checks it in
  its type, so that it shows as a problem.
- **Translations** of the crate's own texts. An app's titles and descriptions come from its struct.
- **Virtualized lists.** Every row of a page is drawn.
- **The tray's message loop**, about 60 lines in tavo and PCPanel-rs. It has nothing to do with GPUI and belongs in
  `beals-platform`.
