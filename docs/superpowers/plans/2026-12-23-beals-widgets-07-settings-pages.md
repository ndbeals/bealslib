# beals-widgets W07: generated settings pages with these widgets

(spec and plan in one). Part of [beals-widgets](../specs/2026-12-23-beals-widgets-design.md). Needs W05, W06, and `feat/beals-gui` with slice 11. Limits as in W01; Linux only. Not compiled.

A generated settings page looks like its app, by one call: `Controls::new().with_widgets()`, with `beals-gui`'s new feature `widgets`.

1. **[self]** `src/settings/widgets.rs`: `with_widgets` uses `Controls::for_kind` and `named`, so what an app sets by path, name or type still wins: `Bool` switch, `Int`, `Float` number field, `Str` input, `Choice` select, `Choices` checkboxes, `Values` tags; `slider`, `segmented`, `password`, `multiline`, `colour` by name.
   **When each writes, refused text, focus and Reset must be as in slice 6**: reuse that code and change only what is drawn; run slice 6's tests over both sets.
2. **[self]** What the view draws itself: row, Reset, save bar, header switches, tabs, back button, the list of slice 11 and its Add menu. One internal `parts` module with a function for each (`button`, `row`, `switch`, `banner`), which draws ours if the controls say so, else the kit's. `SettingRow` for the row, with the problem and
   Reset in it.
3. The colour picker's `on_pick` ends slice 6's known limit: in `Each` mode it wrote at every step.

Tests: a page with `with_widgets` in every layout; an app's own `for_kind` after it wins; slice 6's behaviour tests on both. README: one line and its feature. Commit: `feat(beals-gui): settings pages drawn with beals-widgets`.

## As built

- `with_widgets` sets a flag that the crate's own controls and `src/settings/parts.rs` look at. It isn't `for_kind` and `named` entries: what an app sets wins in either order, and
  `SettingField::default_control` still works. What an app draws itself never changes.
- One set of states: when a value is written, what is refused, the focus and Reset are the code of slice 6. Only what is drawn differs, so its tests run over both sets (`testing::both`).
- **Numbers have no step buttons**, as neither app has any. The arrow keys step as before.
- The password field and the text of several lines are drawn too, though neither app has them: `Input::password` and `TextArea`, in the look of the app's text field. The search
  field is `Input::clears` with an icon.
- `SettingRow` got `icon` and `beside` (Reset, the "Advanced" tag, the icon with the description). What is wrong with a setting is under its row. Rows of a look without padding above
  and below are 14 apart, as in PCPanel-rs.
- **The colour picker's hex field and a select's search field keep their own drawing.** Both already are a `Look` with the apps' numbers. `Input` has no text before the field
  (PCPanel-rs's `#`) and no colour for the placeholder (tavo's). The hex field now also types after a press on its edge, and a test holds it to tavo's 28 high, its fill and its ring.
- Still the kit's: the tabs, the sidebar, the headings of folding sections and the rows that open a page (see the follow-ups of `beals-gui`).
- Tested on Linux, headless. Nobody has looked at such a page on a screen.
