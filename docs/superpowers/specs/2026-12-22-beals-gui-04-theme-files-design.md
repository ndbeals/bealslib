# beals-gui slice 4: theme files and colour keys

2026-12-22. Final path: `docs/superpowers/specs/2026-12-22-beals-gui-04-theme-files-design.md`. Part of
[beals-gui](2026-12-22-beals-gui-design.md). Needs slice 2.

## Intent

tavo and PCPanel-rs read gpui-kit theme files with keys of their own (`tavo.panel`), in near copies of `files.rs` and `resolve.rs`
(`../tavo/crates/tavo-gui/src/theme/`, `../PCPanel-rs/crates/pcpanel-gui/src/theme/`). One copy goes here. Each app keeps its palette, its
built-in themes, and its controller (choosing a theme, writing it into the kit's slots).

## What it has: module `theme`, always there

| Item | Does |
|---|---|
| `ThemeFile { name, mode, colors, path }`, `ThemeError { path, line, message }` | as `FileTheme` and `FileError` today |
| `scan(dir, taken: &[&str]) -> (Vec<ThemeFile>, Vec<ThemeError>)` | every `*.json` directly in `dir`, sorted; a missing folder gives nothing. A name in `taken` (the app's built-in ones), the kit's `Default Dark` and `Default Light`, and a name used before are errors |
| `parse(text, path)` | one file's themes, for built-in ones |
| `keep_broken(old, themes, errors) -> Vec<ThemeFile>` | adds the `old` themes of files that can't be read right now, such as one an editor is halfway through saving |
| `Keys<P> { prefix, fields, slots, follows }` | an app's palette `P` as a `const` table |
| `Keys::resolve(&self, base: &P, colors) -> (P, Vec<KeyProblem>)` | for each field: its own key, then its kit key, then the field it follows, then `base` |
| `Follow { field, source, alpha }`, `Alpha::{Source, Base, Fixed(u8)}` | the alpha is the source's, the base palette's own, or a number |
| `KeyProblem::{Unknown, BadColor}` | as today |

## Where the two apps differ, and what is taken

- Colours are parsed as tavo does: a gradient counts as its first colour, and `blue-ish` is a bad colour, not `blue`. **PCPanel-rs would
  report such a value where it now shows a wrong colour.**
- A field follows its source only if the theme set that source, as in both.
- `Alpha::Base` is PCPanel-rs's `FOLLOW_ACCENT`, `Fixed(0xff)` its `FOLLOW_ACCENT_SOLID`; `Fixed` and `Source` are tavo's `DERIVED`.

## Left out

The palette macro (a dozen lines tied to each app's own `Palette`), watching the folder (the kit's `ThemeRegistry::watch_dir` does it), and
alt-tab, whose themes have another form.
