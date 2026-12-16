# beals-config

Comment-preserving TOML settings. A type says what its file looks like (its *shape*); the crate
then reads the file with line-numbered problems, patches it without touching anything you didn't
change, merges hand edits with the program's own, and can describe the shape as a JSON Schema.

Features, all off by default: `json-schema` (`schema_for`), `files` (`load` and `save`),
`regex` and `regress` (the two pattern dialects). The examples here need `json-schema` and
`files`, so they are only compiled as doc tests with those on.

## Declaring a settings type

Derive `FileType` and implement `ConfigFile`. Field docs become descriptions, the type's
`Default` gives each field's default, and `#[file(..)]` sets ranges and the rest.

```rust
use beals_config::{ConfigFile, FileType};

#[derive(Clone, Debug, PartialEq, FileType)]
pub struct Settings {
    /// How long to wait before showing the window.
    #[file(range = 0..=5000)]
    pub delay_ms: u32,
    /// Whether the window shows at all.
    pub enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { delay_ms: 150, enabled: true }
    }
}

impl ConfigFile for Settings {
    /// Files start with `version = 1`; newer ones are refused.
    const VERSION: Option<i64> = Some(1);
}
```

## Reading, strictly and leniently

`ConfigFile::read` is strict: any error fails the read, and every problem comes back with its line
and column. Messages never repeat what the file holds.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
use beals_config::Mode;

let good = Settings::read("version = 1\ndelay_ms = 300\n").unwrap();
assert_eq!(good.value, Settings { delay_ms: 300, enabled: true });

let bad = "version = 1\ndelay_ms = 99999\n";
let problems = Settings::read(bad).unwrap_err();
assert_eq!(problems[0].line, 2);

// Lenient: a bad field with a default takes it, and the problem is a warning.
let lenient = Settings::read_with(bad, &Mode::Lenient { on_problem: None }).unwrap();
assert_eq!(lenient.value.delay_ms, 150);
assert_eq!(lenient.problems.len(), 1);
```

## Patching

`patch` changes a file's text to hold a new value and leaves everything else (comments, order,
line endings) as it was.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
let text = "version = 1\n# keep me\ndelay_ms = 300\nenabled = true\n";
let mut settings = Settings::read(text).unwrap().value;
settings.delay_ms = 400;

let patched = settings.patch(text).unwrap();
assert_eq!(patched, "version = 1\n# keep me\ndelay_ms = 400\nenabled = true\n");
```

## A JSON Schema

`schema_for_file` (or `schema_for` for a type without a `version`) builds the schema from the
same shape the reader uses, so the two can't disagree.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
let schema = beals_config::schema_for_file::<Settings>();
let json = serde_json::to_value(&schema).unwrap();
assert_eq!(json["properties"]["delay_ms"]["maximum"], 5000);
```

## Loading and saving files

`load` and `save` (feature `files`) work against a `beals_files::Fs`. `save` writes only what
the program changed, merges into a file that was edited by hand since it was loaded, and tries
again if it changes while saving.

```rust
# use beals_config::{ConfigFile, FileType};
# #[derive(Clone, Debug, PartialEq, FileType)]
# pub struct Settings {
#     #[file(range = 0..=5000)]
#     pub delay_ms: u32,
#     pub enabled: bool,
# }
# impl Default for Settings {
#     fn default() -> Self { Settings { delay_ms: 150, enabled: true } }
# }
# impl ConfigFile for Settings { const VERSION: Option<i64> = Some(1); }
use beals_config::{Mode, load, save};
use beals_files::RealFs;

let folder = tempfile::tempdir().unwrap();
let path = folder.path().join("settings.toml");
let fs = RealFs::new("example");
let mode = Mode::Strict;

// A missing file reads as an empty one, so the defaults apply.
let loaded = load::<Settings>(&fs, &path, &mode).unwrap();
let base = loaded.read.unwrap().value;

let mut draft = base.clone();
draft.delay_ms = 400;
save(&fs, &path, &base, &draft, loaded.bytes.as_deref(), &mode, false).unwrap();

let text = std::fs::read_to_string(&path).unwrap();
assert_eq!(Settings::read(&text).unwrap().value.delay_ms, 400);
```
