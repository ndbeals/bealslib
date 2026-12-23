# beals-gui slice 4: theme files and colour keys, plan

Final path: `docs/superpowers/plans/2026-12-22-beals-gui-04-theme-files.md`. Spec:
[slice 4](../specs/2026-12-22-beals-gui-04-theme-files-design.md). Limits as in slice 1's plan. Not compiled.

## Task 1: `src/theme/files.rs` **[gemini]**

Port `../tavo/crates/tavo-gui/src/theme/files.rs`, with `taken` instead of `BUILTIN`.

```rust
pub struct ThemeFile { pub name: String, pub mode: ThemeMode, pub colors: Map<String, Value>, pub path: PathBuf }
pub struct ThemeError { pub path: PathBuf, pub line: Option<usize>, pub message: String }
pub fn parse(text: &str, path: &Path) -> Result<Vec<ThemeFile>, ThemeError>;
pub fn scan(dir: &Path, taken: &[&str]) -> (Vec<ThemeFile>, Vec<ThemeError>);
pub fn keep_broken(old: &[ThemeFile], themes: Vec<ThemeFile>, errors: &[ThemeError]) -> Vec<ThemeFile>;
```

`keep_broken`: an old theme comes back if its path is in `errors` and its name isn't in `themes`. See `rescan` in tavo's
`theme/controller.rs`.

Tests, in a `tempfile` folder: every theme of every `.json` is read, in order, and other files aren't; taken, built-in and repeated
names are errors that name the first file; broken JSON gives its line; a missing folder gives nothing; a file that breaks keeps its
themes, and a deleted one doesn't.

## Task 2: `src/theme/keys.rs` **[gemini]**

Port `../tavo/crates/tavo-gui/src/theme/resolve.rs`, generic over the palette.

```rust
pub struct Keys<P: 'static> {
    /// With its dot, such as `"tavo."`.
    pub prefix: &'static str,
    pub fields: &'static [(&'static str, fn(&mut P) -> &mut Hsla)],
    /// Field, gpui-kit key.
    pub slots: &'static [(&'static str, &'static str)],
    pub follows: &'static [Follow],
}
pub struct Follow { pub field: &'static str, pub source: &'static str, pub alpha: Alpha }
pub enum Alpha { Source, Base, Fixed(u8) }
pub enum KeyProblem { Unknown(String), BadColor { key: String, value: String } }
impl<P: Clone> Keys<P> { pub fn resolve(&self, base: &P, colors: &Map<String, Value>) -> (P, Vec<KeyProblem>); }
```

Tests, with a palette of four colours: nothing set gives the base; own key beats the kit's; each `Alpha`; a field that is set doesn't
follow; a source left alone leaves its followers alone; unknown and bad keys (`"blue?"`, `"blue-ish"`, a number) are reported and skipped; a
gradient gives its first colour.

## Task 3: wiring **[self]**

- [ ] `src/theme/mod.rs` with the re-exports, `pub mod theme;` in `lib.rs`; `serde` and `serde_json` as dependencies, `tempfile` for tests.
- [ ] README: a short section with a `const KEYS` example. `CLAUDE.md`'s line for the crate: add "theme files".
- [ ] Commit: `feat(beals-gui): theme files with an app's own keys`.
