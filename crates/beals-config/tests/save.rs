//! `files`: load and save against a real folder, with changes made by hand in between.

#![cfg(feature = "files")]

mod common;

use std::path::{Path, PathBuf};

use beals_config::{ConfigFile, KeyPath, Mode, NoteKind, SaveError, SavedFile, Seg, load, save};
use beals_files::{Op, TestFs};
use common::{Settings, SettingsFile};

const STRICT: Mode = Mode::Strict;

fn folder() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("settings.toml");
    (tmp, path)
}

fn text(path: &Path) -> String {
    String::from_utf8(std::fs::read(path).unwrap()).unwrap()
}

/// Loads, sets the delay in the draft, and saves.
fn set_delay(
    fs: &TestFs,
    path: &Path,
    before_save: impl FnOnce(&Path),
    delay: u32,
) -> Result<SavedFile<SettingsFile>, SaveError> {
    let loaded = load::<SettingsFile>(fs, path, &STRICT).unwrap();
    let base = loaded.read.unwrap().value;
    let mut draft = base.clone();
    draft.0.daemon.switch_delay_ms = delay;
    before_save(path);
    save(
        fs,
        path,
        &base,
        &draft,
        loaded.bytes.as_deref(),
        &STRICT,
        false,
    )
}

#[test]
fn a_missing_file_loads_as_the_default_and_save_creates_it() {
    let (_tmp, path) = folder();
    let fs = TestFs::new();
    let loaded = load::<SettingsFile>(&fs, &path, &STRICT).unwrap();
    assert_eq!(loaded.bytes, None);
    assert_eq!(loaded.read.unwrap().value.0, Settings::default());

    let saved = set_delay(&fs, &path, |_| {}, 300).unwrap();
    assert_eq!(saved.notes, [] as [beals_config::MergeNote; 0]);
    assert_eq!(saved.bytes, std::fs::read(&path).unwrap());
    let read = SettingsFile::read(&text(&path)).unwrap().value;
    assert_eq!(read.0.daemon.switch_delay_ms, 300);
    assert_eq!(read, saved.value);
}

#[test]
fn a_plain_save_keeps_the_rest_of_the_file() {
    let (_tmp, path) = folder();
    let original = "# mine\nversion = 1\nauto_switch = true # on\n";
    std::fs::write(&path, original).unwrap();
    let saved = set_delay(&TestFs::new(), &path, |_| {}, 300).unwrap();
    assert_eq!(text(&path), format!("{original}switch_delay_ms = 300\n"));
    assert_eq!(saved.bytes, std::fs::read(&path).unwrap());
}

#[test]
fn a_hand_edit_between_load_and_save_is_merged() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\nauto_switch = true\n").unwrap();
    let edit = |path: &Path| {
        std::fs::write(path, "version = 1\n# by hand\nauto_switch = false\n").unwrap();
    };
    let saved = set_delay(&TestFs::new(), &path, edit, 300).unwrap();
    let after = text(&path);
    assert!(after.contains("# by hand"), "{after}");
    assert!(after.contains("auto_switch = false"), "{after}");
    assert!(after.contains("switch_delay_ms = 300"), "{after}");
    assert_eq!(saved.notes, [] as [beals_config::MergeNote; 0]);
    assert!(!saved.value.0.app.auto_switch);
}

#[test]
fn both_editing_one_key_is_noted_and_the_draft_wins() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\nswitch_delay_ms = 100\n").unwrap();
    let edit = |path: &Path| std::fs::write(path, "version = 1\nswitch_delay_ms = 200\n").unwrap();
    let saved = set_delay(&TestFs::new(), &path, edit, 300).unwrap();
    assert_eq!(text(&path), "version = 1\nswitch_delay_ms = 300\n");
    let [note] = &saved.notes[..] else {
        panic!("{:?}", saved.notes)
    };
    assert_eq!(note.kind, NoteKind::Conflict);
    assert_eq!(
        note.path,
        KeyPath(vec![Seg::Key("switch_delay_ms".to_owned())])
    );
}

#[test]
fn a_file_deleted_since_loading_is_recreated_with_the_draft() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\nauto_switch = false\n").unwrap();
    let saved = set_delay(
        &TestFs::new(),
        &path,
        |path| std::fs::remove_file(path).unwrap(),
        300,
    )
    .unwrap();
    assert_eq!(saved.notes, [] as [beals_config::MergeNote; 0]);
    let read = SettingsFile::read(&text(&path)).unwrap().value;
    assert_eq!(read, saved.value);
    assert_eq!(read.0.daemon.switch_delay_ms, 300);
    // The draft's other values come back too, not the defaults.
    assert!(!read.0.app.auto_switch);
}

#[test]
fn a_file_that_keeps_changing_is_busy() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\n").unwrap();
    let fs = TestFs::new();
    for n in 1..=3 {
        let path = path.clone();
        fs.before(Op::Replace, &path.clone(), move || {
            std::fs::write(&path, format!("version = 1\nbattery_warn_percent = {n}0\n")).unwrap();
        });
    }
    let result = set_delay(&fs, &path, |_| {}, 300);
    assert!(matches!(result, Err(SaveError::Busy)), "{result:?}");
    // Never overwritten.
    assert!(!text(&path).contains("switch_delay_ms"));
}

#[test]
fn a_change_that_comes_once_is_merged_on_the_second_try() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\n").unwrap();
    let fs = TestFs::new();
    let hand = path.clone();
    fs.before(Op::Replace, &path, move || {
        std::fs::write(&hand, "version = 1\nbattery_warn_percent = 20\n").unwrap();
    });
    set_delay(&fs, &path, |_| {}, 300).unwrap();
    let after = text(&path);
    assert!(after.contains("battery_warn_percent = 20"), "{after}");
    assert!(after.contains("switch_delay_ms = 300"), "{after}");
}

#[test]
fn a_file_changed_to_what_the_draft_has_is_left_byte_for_byte() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\n").unwrap();
    let same = "# same\r\nversion = 1\r\nswitch_delay_ms = 300\r\n";
    let saved = set_delay(
        &TestFs::new(),
        &path,
        |path| std::fs::write(path, same).unwrap(),
        300,
    )
    .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), same.as_bytes());
    assert_eq!(saved.bytes, same.as_bytes());
}

#[test]
fn a_save_that_changes_nothing_writes_nothing() {
    let (_tmp, path) = folder();
    let original = "# mine\r\nversion = 1\r\nswitch_delay_ms = 300\r\n";
    std::fs::write(&path, original).unwrap();
    let fs = TestFs::new();
    // A replace would fail the save.
    fs.fail(Op::Replace, &path, 1);
    let saved = set_delay(&fs, &path, |_| {}, 300).unwrap();
    assert_eq!(saved.bytes, original.as_bytes());
    assert_eq!(std::fs::read(&path).unwrap(), original.as_bytes());
}

#[test]
fn a_save_that_changes_nothing_still_merges_a_hand_edit_made_meanwhile() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\nswitch_delay_ms = 300\n").unwrap();
    let edit = |path: &Path| {
        std::fs::write(
            path,
            "version = 1\nswitch_delay_ms = 300\nbattery_warn_percent = 20\n",
        )
        .unwrap();
    };
    let saved = set_delay(&TestFs::new(), &path, edit, 300).unwrap();
    assert!(text(&path).contains("battery_warn_percent = 20"));
    assert_eq!(saved.bytes, std::fs::read(&path).unwrap());
}

#[test]
fn a_file_that_isnt_readable_is_never_overwritten() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\n").unwrap();
    let broken = "version = 1\nswitch_delay_ms = 99999\n";
    let result = set_delay(
        &TestFs::new(),
        &path,
        |path| std::fs::write(path, broken).unwrap(),
        300,
    );
    assert!(matches!(result, Err(SaveError::Patch(_))), "{result:?}");
    assert_eq!(text(&path), broken);
}

#[test]
fn lenient_save_reports_what_it_left_alone() {
    let (_tmp, path) = folder();
    let original = "version = 1\nswitch_delay_ms = 99999\n";
    std::fs::write(&path, original).unwrap();
    let fs = TestFs::new();
    let mode = Mode::Lenient { on_problem: None };
    let loaded = load::<SettingsFile>(&fs, &path, &mode).unwrap();
    let base = loaded.read.unwrap().value;
    let mut draft = base.clone();
    draft.0.app.auto_switch = false;
    let saved = save(
        &fs,
        &path,
        &base,
        &draft,
        loaded.bytes.as_deref(),
        &mode,
        false,
    )
    .unwrap();
    assert!(text(&path).contains("switch_delay_ms = 99999"));
    assert!(text(&path).contains("auto_switch = false"));
    assert_eq!(
        saved.untouched,
        vec![KeyPath(vec![Seg::Key("switch_delay_ms".to_owned())])]
    );
}

#[test]
fn lenient_save_merges_a_hand_edit_around_a_raw_entry() {
    use common::shortcuts;
    let (_tmp, path) = folder();
    let original = include_str!("fixtures/shortcuts.toml");
    let raw = "# For a later version.\r\n[[shortcut]]\r\nkeys = \"Alt+Q\"\r\naction = \"launch\"\r\napp = \"notes\"\r\n";
    assert!(original.contains(raw));
    std::fs::write(&path, original).unwrap();
    let fs = TestFs::new();
    let mode = Mode::Lenient { on_problem: None };
    let loaded = load::<shortcuts::Settings>(&fs, &path, &mode).unwrap();
    let base = loaded.read.unwrap().value;
    let mut draft = base.clone();
    draft.switch.show_delay_ms = 200;
    std::fs::write(&path, original.replace("columns = 6", "columns = 7")).unwrap();
    let saved = save(
        &fs,
        &path,
        &base,
        &draft,
        loaded.bytes.as_deref(),
        &mode,
        false,
    )
    .unwrap_or_else(|error| panic!("{error:?}"));
    let expected = original
        .replace("columns = 6", "columns = 7")
        .replace("show-delay-ms = 100 #", "show-delay-ms = 200 #");
    assert_eq!(text(&path), expected);
    assert!(text(&path).contains(raw));
    let read = shortcuts::Settings::read_with(&expected, &mode)
        .unwrap()
        .value;
    assert_eq!(saved.value, read);
}

#[test]
fn a_load_of_a_bad_file_gives_its_diagnostics_and_bytes() {
    let (_tmp, path) = folder();
    std::fs::write(&path, "version = 1\nswitch_delay_ms = 99999\n").unwrap();
    let loaded = load::<SettingsFile>(&TestFs::new(), &path, &STRICT).unwrap();
    assert!(loaded.read.is_err());
    assert_eq!(loaded.bytes.unwrap(), std::fs::read(&path).unwrap());
}
