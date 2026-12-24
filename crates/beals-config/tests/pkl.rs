//! `pkl`: a config written in Pkl reads as the same one in TOML does.

#![cfg(feature = "pkl")]

use std::path::PathBuf;

use beals_config::{ConfigFile, Diagnostic, FileType, Mode, Parsed, read_pkl};

#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct Tool {
    file: String,
    #[file(range = 0..=10)]
    retries: u32,
}

#[derive(Clone, Debug, PartialEq, Default, FileType)]
struct Config {
    name: String,
    speed: f32,
    tools: Vec<Tool>,
}

impl ConfigFile for Config {
    const VERSION: Option<i64> = Some(1);
}

/// A folder with `config.pkl`, and the `Base.pkl` it can import.
fn folder(text: &str) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let base = "class Tool { file: String = \"mise.toml\"; retries: Int = 3 }\n";
    std::fs::write(tmp.path().join("Base.pkl"), base).unwrap();
    let path = tmp.path().join("config.pkl");
    std::fs::write(&path, text).unwrap();
    (tmp, path)
}

fn read(text: &str, mode: &Mode) -> Result<Parsed<Config>, Vec<Diagnostic>> {
    let (_tmp, path) = folder(text);
    read_pkl(&path, mode)
}

fn error(text: &str) -> Diagnostic {
    let mut all = read(text, &Mode::Strict).unwrap_err();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

const INHERITS: &str = r#"
import "Base.pkl"
version = 1
name = "a"
speed = 2.0
unset = null
tools = new Listing<Base.Tool> {
  new {}
  new { file = "ci.yml" }
}
"#;

#[test]
fn reads_what_the_same_toml_gives() {
    let toml = r#"
        version = 1
        name = "a"
        speed = 2.0
        tools = [{ file = "mise.toml", retries = 3 }, { file = "ci.yml", retries = 3 }]
    "#;
    let pkl = read(INHERITS, &Mode::Strict).unwrap();
    assert_eq!(pkl, Config::read(toml).unwrap());
}

#[test]
fn the_types_own_checks_apply() {
    assert!(error("name = \"a\"").message.contains("version"));
    let bad = "version = 1\ntools = new Listing { new { retries = 99 } }";
    assert_eq!(error(bad).path.to_string(), "tools[0].retries");
    let mode = Mode::Lenient { on_problem: None };
    let parsed = read(bad, &mode).unwrap();
    assert_eq!(parsed.problems.len(), 1);
}

#[test]
fn a_failed_evaluation_shows_where_but_no_value() {
    let syntax = error("version = 1\nname = ");
    assert_eq!(syntax.line, 2, "{syntax:?}");
    let secret = error("version = 1\nname: Int = \"hunter2\"");
    assert!(!secret.message.contains("hunter2"), "{secret:?}");
    assert!(secret.message.contains("Int"), "{secret:?}");
}

#[cfg(feature = "files")]
#[test]
fn it_opens_and_a_save_refuses_it() {
    use beals_config::{OpenFile, ReadOnly, SaveError};
    let (_tmp, path) = folder(INHERITS);
    let fs = beals_files::TestFs::new();
    let mut file = OpenFile::<Config, _>::open(fs, &path, Mode::Strict).unwrap();
    assert_eq!(file.read_only(), Some(ReadOnly::Pkl));
    let base = file.value().clone();
    assert_eq!(base.tools[1].file, "ci.yml");
    let mut draft = base.clone();
    draft.name = "b".to_owned();
    let saved = file.save(&base, &draft);
    assert!(
        matches!(saved, Err(SaveError::ReadOnly(ReadOnly::Pkl))),
        "{saved:?}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), INHERITS);
}
