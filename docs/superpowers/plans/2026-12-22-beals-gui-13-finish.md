# beals-gui slice 13: README, gallery, follow-ups, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-13-finish.md`. Spec:
[slice 13](../specs/2026-12-22-beals-gui-13-finish-design.md). Limits as in slice 1's plan.

1. **[sonnet]** `examples/gallery/sample.rs`: the struct with all shapes, hints and controls, its `Controls` and a starting file with comments; `examples/gallery/main.rs`: the window with its switches. `required-features = ["settings"]`; `fn main() {}` on macOS.
   Clippy with `--all-targets` builds it.
2. **[gemini]** `tests/gallery.rs`, which takes `sample.rs` in with `#[path]`: draws every `Layout` with every `Preset` and `SearchStyle` headless, checks that each has rows, and saves one change with the file's comments kept.
3. **[self]** The README. Every name in it as it is in the code now, not as the specs said.
4. **[self]** The follow-ups file, and `2026-12-22-beals-gui-migration.md` from `13-migration.md`, with names corrected. `CLAUDE.md`'s two crate lines, `docs/candidates.md` row 9 (**built**), and `templates/migrate-to-bealslib` if it lists crates.
5. **[self]** The overview spec: where a slice settled a name or rule differently, say so there in a line; status "built".
6. **[self]** Once, at the end, one after the other: `mise run fmt`, `lint`, `test`, `build`, `check-paths`. Look on crates.io (`cargo update --dry-run`) whether gpui-kit, gpui-fast or gpui-component has something newer; the owner asked for the latest.

Commits: `feat(beals-gui): a gallery of the settings pages`, `docs(beals-gui): README, follow-ups and migration notes`.
