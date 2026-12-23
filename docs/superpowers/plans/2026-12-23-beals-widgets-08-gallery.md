# beals-widgets W08: gallery, README, migration notes

(spec and plan in one). Part of [beals-widgets](../specs/2026-12-23-beals-widgets-design.md). Needs all others. Limits as in W01; Linux only. Not compiled.

1. **[sonnet]** `examples/gallery.rs`: every widget, kind and state in a row, **tavo's look and PCPanel-rs's side by side**, a third column with the plain one, and a settings page in each look if `beals-gui` is at hand as a dev-dependency (check that this makes no cycle; else that page goes in `beals-gui`'s gallery). A style is a global, so a column sets its own:
   `with_style(style, element)` in `style.rs` if the builder finds it simple, else a switch at the top. It opens a window: agents don't run it. A headless test draws all of it.
2. **[self]** README: the style in ten lines, then each widget in one line, kinds, a change on the spot, the plain style, what isn't on macOS. Doc tests.
3. **[self]** Follow-ups: nobody has compared the looks by eye; PCPanel-rs's widgets gain keyboard focus; what stayed in the apps.
4. **[self]** Migration notes, added to `2026-12-22-beals-gui-migration.md`:

| App | Then |
|---|---|
| tavo | `examples/looks/tavo.rs` becomes its `theme/style.rs`, made from `Palette` and set by the theme controller. Drop `button`, `spinner`, `dimmed`, `switch`, `segmented`, `tooltip`, `popover`, `select`, `menu`, `context_menu`, `dialog`, `slider`, `card`, `setting_row`, `tag`, `input`, `number`, `checkbox`, `notice`, `banner`, `colour_picker`. "Save to mouse" is a function in the app: `Button::new(id).label(..).icon(..).icon_color(yellow)` |
| PCPanel-rs | gpui-kit 1.1 first. The same with `examples/looks/pcpanel.rs`; drop `button`, `spinner`, `toggle`, `segmented`, `tooltip`, `popover`, `select`, `menu`, `dialog`, `slider`, `card`, `row`, `chip`, `field`, `toast`, `hint`, `color_picker`. Compare with the original by eye, widget by widget |
| alt-tab | gpui-kit 1.1 first. Nothing to set: the plain style follows its theme. Worth it for the settings pages and the dialog; its other kit widgets can stay |

One widget at a time works: old and new can stand in the same window.

5. **[self]** `mise run fmt`, `lint`, `test`, `build`, `check-paths`, once each. `CLAUDE.md`'s crate line, `docs/candidates.md` row 9.

Commits: `feat(beals-widgets): a gallery of both looks`, `docs(beals-widgets): README and migration notes`.

## As built

- `examples/widget-gallery`: a switch between tavo's look, PCPanel-rs's and the plain one, as a style is a global. It isn't called `gallery`: `beals-gui` has one, and Cargo puts both in one folder.
- Each look has its app's page colours, font size and line height. The fonts and PCPanel-rs's own icon are read from the checkouts beside this repo; without one, the page says so.
- The settings page is `beals-gui`'s own sample, over `Controls::with_widgets`. So `beals-gui` is a dev-dependency of the crate that it depends on, which Cargo allows.
- `tests/gallery.rs` draws all of it in every look and opens everything that opens.
- It showed that a look has no size for a part that its app never draws: the x of a tag in tavo's, the icon in a text field in PCPanel-rs's. Both looks now have one.
- The migration notes are files of their own: [tavo](2026-12-23-beals-widgets-migration-tavo.md), [PCPanel-rs](2026-12-23-beals-widgets-migration-pcpanel-rs.md), and what moving to gpui-kit 1.1 means for
  [PCPanel-rs](2026-12-23-gpui-kit-1.1-upgrade-pcpanel-rs.md) and [alt-tab](2026-12-23-gpui-kit-1.1-upgrade-alt-tab.md). They were checked by reading; nothing in them was compiled.
- What the reviews found in `beals-gui` with widgets is fixed there or in its [follow-ups](2026-12-22-beals-gui-followups.md).
