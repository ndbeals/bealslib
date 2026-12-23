# beals-gui slice 13: README, gallery, follow-ups

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-13-finish-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs all other slices.

- **`examples/gallery.rs`**: a window with one sample settings struct that has every shape, hint and named control, an extended and a replaced control, a pane beside a section, a list with kinds and a map. At its top: every layout, every preset,
  the side of the list, the search style, light and dark. It is where the owner looks at what no test can. The file it edits is in a temp folder that is shown in the window, so that kept comments can be seen.
  **Agents don't run it: it opens a window.** `cargo run -p beals-gui --example gallery --all-features`.
- **A headless test draws the same gallery** in every layout with every preset and search style, so it can't rot, and saves once.
- **README** of `beals-gui`: what it is for, the shortest settings window first, then hints, extend and replace, layouts and presets, a `Store` for a daemon, secrets, the other parts, limits. Its examples are doc tests.
- **Follow-ups file**, brought up to date: what wasn't looked at or built (looks, Windows, macOS, real monitors), and what was left out on purpose: undo, settings that depend on others, renaming an id that others refer to, translations, virtualized lists, the tray's message loop.
- **[Migration notes](../plans/2026-12-22-beals-gui-migration.md)** for alt-tab, tavo and PCPanel-rs: which pages it would replace, in which order, and what stays. No app changes.
