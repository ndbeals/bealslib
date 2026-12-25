//! Following the files, edits and undo, on a real disk.

mod common;

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use beals_config::Severity;
use beals_files::{Fs, MemoryFs, Op, RealFs};
use beals_store::{Edit, Files, Problem, Restored, StepKind, Store, StoreError};
use common::*;

const OFF: &str = "version = 1\nauto = false\n";
const BROKEN: &str = "this isn't [ toml\n";
const RETRY_WAIT: Duration = Duration::from_millis(50);

fn locked() -> io::Error {
    io::Error::from_raw_os_error(32)
}

fn undo_label<F: Fs>(store: &Store<F>) -> Option<&str> {
    store.history().next_undo().map(|step| step.label.as_str())
}

// ---- Following the files ----

#[test]
fn a_start_loads_the_files_and_makes_nothing_but_the_folder() {
    let env = Env::new();
    // What a crash left goes. Other files stay.
    let leftover = env
        .config()
        .join("profiles")
        .join(".main.toml.1-1.test-tmp");
    env.write(&leftover, "half");
    env.write(&env.config().join("notes.txt"), "mine");
    env.write(&env.profile("main"), &profile_text("Main"));
    let store = env.open();
    assert!(!leftover.exists() && env.config().join("notes.txt").exists());
    assert!(!env.path(SETTINGS).exists());
    assert_eq!(settings(&store), Settings::default());
    let files = store.files();
    assert_eq!(
        files.names().collect::<Vec<_>>(),
        ["profiles/main.toml", SECRETS, SETTINGS]
    );
    let profiles: Vec<(&str, Profile)> = files.in_folder("profiles").collect();
    assert_eq!((profiles.len(), profiles[0].0), (1, "main"));
    assert_eq!(profiles[0].1.name, "Main");
    assert_eq!(store.history().status(), (false, false));
    let status = store.status();
    assert!(status.problems.is_empty());
    assert!(
        status
            .files
            .iter()
            .all(|f| f.is_loaded && f.refused.is_none())
    );
    let names: Vec<&str> = status.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, [SECRETS, SETTINGS, "profiles/main.toml"]);

    for (makes_folder, is_there) in [(false, false), (true, true)] {
        let mut rules = env.rules();
        rules.folder = env.tmp.path().join("other");
        rules.makes_folder = makes_folder;
        let store = Store::open(env.fs.clone(), rules);
        assert_eq!(env.tmp.path().join("other").exists(), is_there);
        let status = store.status();
        assert_eq!(status.problems.is_empty(), is_there);
        assert_eq!(status.files[0].refused.is_none(), is_there);
    }
}

#[test]
fn hand_edits_to_two_files_are_one_step_and_other_changes_are_none() {
    let env = Env::new();
    env.write(&env.path(SETTINGS), OFF);
    env.write(&env.profile("main"), &profile_text("First"));
    let mut store = env.open();
    let before = store.files();
    env.write(&env.path(SETTINGS), "version = 1\n");
    env.write(&env.profile("main"), &profile_text("Second"));
    store.rescan();
    assert_eq!(steps(&store), 1);
    let step = store.history().next_undo().unwrap();
    assert_eq!(step.label, "Edited 2 config files");
    assert!(Arc::ptr_eq(&step.before, &before) && Arc::ptr_eq(&step.after, &store.files()));
    assert_eq!(name_of(&store, "main"), "Second");

    // The same again, other line endings, a comment: no value changed.
    let now = store.files();
    let commented = format!("# note\n{}", profile_text("Second"));
    let crlf = commented.replace('\n', "\r\n");
    for text in [&profile_text("Second"), &commented, &crlf, crlf.trim_end()] {
        env.write(&env.profile("main"), text);
        store.rescan();
        assert!(Arc::ptr_eq(&now, &store.files()));
        assert_eq!(steps(&store), 1);
    }
    let text = store.text("profiles/main.toml").unwrap();
    assert!(
        text.starts_with("# note\n") && !text.contains('\r'),
        "{text:?}"
    );

    env.write(&env.profile("new"), &profile_text("New"));
    store.rescan();
    assert_eq!(undo_label(&store), Some("Added profiles/new.toml"));
}

#[test]
fn deleting_a_file_by_hand_is_a_step_but_a_locked_file_is_no_deletion() {
    let env = Env::new();
    env.write(&env.profile("main"), &profile_text("Main"));
    env.write(&env.profile("other"), &profile_text("Other"));
    let mut store = env.open();
    let before = store.files();

    env.fs.fail_with(Op::Read, &env.profile("main"), 4, locked);
    store.rescan();
    assert!(Arc::ptr_eq(&before, &store.files()));
    assert_eq!(env.fs.pauses(), [RETRY_WAIT; 3]);
    let status = file_status(&store, "profiles/main.toml");
    assert!(status.refused.is_some());
    assert!(status.diagnostics[0].message.contains("couldn't be read"));
    store.rescan();
    assert!(file_status(&store, "profiles/main.toml").refused.is_none());
    assert_eq!(steps(&store), 0);

    std::fs::remove_file(env.profile("other")).unwrap();
    store.rescan();
    // Looked for again before it counted.
    assert_eq!(env.fs.pauses().len(), 6);
    assert_eq!(undo_label(&store), Some("Deleted profiles/other.toml"));
    assert!(profile(&store, "other").is_none() && profile(&store, "main").is_some());
    store.undo(at(1)).unwrap();
    assert_eq!(name_of(&store, "other"), "Other");
}

#[test]
fn a_file_with_an_error_keeps_its_last_value_and_is_never_written() {
    let env = Env::new();
    env.write(&env.profile("a"), &profile_text("A"));
    env.write(&env.profile("b"), &profile_text("B"));
    let mut store = env.open();
    let markers =
        "version = 1\n<<<<<<< HEAD\nname = \"A\"\n=======\nname = \"A2\"\n>>>>>>> other\n";
    env.write(&env.profile("a"), markers);
    env.write(&env.profile("b"), &profile_text("B2"));
    store.rescan();
    assert_eq!(
        (name_of(&store, "a"), name_of(&store, "b")),
        ("A".into(), "B2".into())
    );
    assert_eq!(undo_label(&store), Some("Edited profiles/b.toml"));
    let status = file_status(&store, "profiles/a.toml");
    let first = &status.diagnostics[0];
    assert_eq!((first.severity, first.line), (Severity::Error, 2));

    let error = rename(&mut store, "a", "Nope", at(1)).unwrap_err();
    assert!(matches!(&error, StoreError::Refused { file, .. } if file == "profiles/a.toml"));
    assert_eq!(env.read(&env.profile("a")), markers);
    // Others can still be changed.
    assert!(rename(&mut store, "b", "B3", at(2)).unwrap());

    std::fs::write(env.profile("a"), b"version = 1\nname = \"\xFF\"\n").unwrap();
    store.rescan();
    let status = file_status(&store, "profiles/a.toml");
    assert_eq!(
        (status.diagnostics[0].line, status.diagnostics[0].column),
        (2, 9)
    );

    // Mended, which is a hand edit.
    env.write(&env.profile("a"), &profile_text("Fixed"));
    store.rescan();
    assert_eq!(undo_label(&store), Some("Edited profiles/a.toml"));
    assert_eq!(name_of(&store, "a"), "Fixed");
}

#[test]
fn a_file_over_the_size_limit_isnt_read() {
    let env = Env::new();
    env.write(&env.profile("main"), &profile_text("First"));
    let mut store = env.open();
    let text = profile_text("Second");
    let fill = |len: usize| format!("{text}#{}", "x".repeat(len - text.len() - 1));
    env.write(&env.profile("main"), &fill(1024 * 1024 + 1));
    store.rescan();
    assert_eq!(name_of(&store, "main"), "First");
    let status = file_status(&store, "profiles/main.toml");
    assert!(status.refused.is_some() && status.diagnostics[0].message.contains("1 MiB"));
    env.write(&env.profile("main"), &fill(1024 * 1024));
    store.rescan();
    assert_eq!(name_of(&store, "main"), "Second");
}

#[test]
fn an_edit_never_makes_a_file_that_is_too_large_to_read() {
    let env = Env::new();
    let mut store = env.open();
    let large = Profile {
        name: "x".repeat(1024 * 1024),
        ..Profile::default()
    };
    let small = Profile::default();
    let change = |files: &mut Files| {
        files.set("profiles/a.toml", &small)?;
        files.set("profiles/b.toml", &large)
    };
    let error = store.edit(&Edit::new("Grow"), change, at(0)).unwrap_err();
    assert!(matches!(&error, StoreError::Refused { file, .. } if file == "profiles/b.toml"));
    assert!(error.to_string().contains("1 MiB"), "{error}");
    assert!(!env.profile("a").exists() && !env.profile("b").exists());
    assert_eq!(store.files().names().count(), 2);
}

#[test]
fn a_config_folder_that_goes_deletes_nothing() {
    let env = Env::new();
    env.write(&env.path(SETTINGS), OFF);
    env.write(&env.profile("main"), &profile_text("Main"));
    let mut store = env.open();
    let before = store.files();

    let away = env.tmp.path().join("away");
    std::fs::rename(env.config(), &away).unwrap();
    store.rescan();
    assert!(Arc::ptr_eq(&before, &store.files()));
    let status = store.status();
    assert_eq!(status.problems, [Problem::NoFolder(env.config())]);
    assert!(status.files.iter().all(|file| file.refused.is_some()));
    assert!(matches!(
        rename(&mut store, "main", "Nope", at(1)),
        Err(StoreError::Refused { .. })
    ));
    assert!(!env.config().exists());
    std::fs::rename(&away, env.config()).unwrap();
    store.rescan();
    assert!(store.status().problems.is_empty());
    assert!(Arc::ptr_eq(&before, &store.files()));

    // Not knowing what is in a folder isn't the same as nothing.
    let profiles = env.config().join("profiles");
    env.fs.fail(Op::List, &profiles, 1);
    store.rescan();
    assert!(Arc::ptr_eq(&before, &store.files()));
    assert!(matches!(
        &store.status().problems[..],
        [Problem::NotListed { .. }]
    ));

    // It goes partway through a look, just before a file in it is read. The edit that was read already doesn't count
    // either: it's a step once the folder is back.
    env.write(&env.path(SETTINGS), "version = 1\n");
    let (from, to) = (env.config(), away.clone());
    env.fs.before(Op::Read, &env.profile("main"), move || {
        std::fs::rename(from, to).unwrap();
    });
    store.rescan();
    assert!(!env.config().exists());
    assert!(Arc::ptr_eq(&before, &store.files()));
    assert_eq!(steps(&store), 0);
    std::fs::rename(&away, env.config()).unwrap();
    store.rescan();
    assert_eq!(undo_label(&store), Some("Edited settings.toml"));
    assert_eq!(steps(&store), 1);
}

#[test]
fn what_couldnt_be_used_at_the_start_loads_late_without_a_step() {
    let env = Env::new();
    env.write(&env.path(SETTINGS), BROKEN);
    env.write(&env.profile("main"), &profile_text("Main"));
    env.write(&env.profile("late"), BROKEN);
    let mut store = env.open();
    assert_eq!(settings(&store), Settings::default());
    assert!(!file_status(&store, SETTINGS).is_loaded);
    assert!(profile(&store, "late").is_none());
    assert_eq!(env.read(&env.path(SETTINGS)), BROKEN);

    rename(&mut store, "main", "Other", at(1)).unwrap();
    store.undo(at(2)).unwrap();
    env.write(&env.path(SETTINGS), OFF);
    store.rescan();
    assert!(!settings(&store).auto);
    assert!(file_status(&store, SETTINGS).is_loaded);
    // It clears no redo.
    assert_eq!(store.history().status(), (false, true));

    // Mended with an edit to another file: the step has it in its `before`, so undoing that doesn't take it away.
    env.write(&env.profile("late"), &profile_text("Late"));
    env.write(&env.profile("main"), &profile_text("Hand"));
    store.rescan();
    assert_eq!(undo_label(&store), Some("Edited profiles/main.toml"));
    store.undo(at(3)).unwrap();
    assert_eq!(name_of(&store, "late"), "Late");
    assert_eq!(name_of(&store, "main"), "Main");

    // A whole folder that wasn't there at the start.
    let away = env.tmp.path().join("away");
    std::fs::rename(env.config(), &away).unwrap();
    let mut store = env.open();
    std::fs::rename(&away, env.config()).unwrap();
    store.rescan();
    assert_eq!(store.files().names().count(), 4);
    assert_eq!(steps(&store), 0);
}

#[test]
fn named_files_are_used_together() {
    let env = Env::new();
    env.write(&env.path(SETTINGS), OFF);
    env.write(&env.path(SECRETS), "password = \"one\"\n");
    env.write(&env.profile("main"), &profile_text("Main"));
    let mut store = env.open();
    let before = store.files();
    env.write(&env.path(SETTINGS), "version = 1\n");
    env.write(&env.path(SECRETS), BROKEN);
    store.rescan();
    assert!(Arc::ptr_eq(&before, &store.files()));
    let error = edit_settings(&mut store, at(1), |s| s.keep = 3).unwrap_err();
    assert!(error.to_string().contains(SECRETS), "{error}");
    assert!(rename(&mut store, "main", "Works", at(2)).unwrap());
    env.write(&env.path(SECRETS), "password = \"two\"\n");
    store.rescan();
    assert!(settings(&store).auto);
    assert_eq!(undo_label(&store), Some("Edited 2 config files"));
}

#[test]
fn a_name_that_isnt_ours_is_reported_and_a_letter_case_rename_is_no_deletion() {
    // In memory: Windows can't hold two of these names.
    let fs = MemoryFs::default();
    let root = Path::new("/");
    let write = |name: &str, text: &str| {
        let path = path_in(root, name);
        fs.create_dir(path.parent().unwrap(), false).unwrap();
        fs.write_new(&path, text.as_bytes(), false).unwrap();
    };
    let rename_file = |from: &str, to: &str| {
        fs.rename_new(&path_in(root, from), &path_in(root, to))
            .unwrap();
    };
    write("profiles/ab.toml", &profile_text("Mine"));
    write("profiles/my profile.toml", "");
    write("profiles/x.TOML", "");
    write("profiles/notes.txt", "");
    let mut store = Store::open(fs.clone(), rules(root));
    let not_ours = |name: &str| Problem::NotOurs(format!("profiles/{name}"));
    let problems = [not_ours("my profile.toml"), not_ours("x.TOML")];
    assert_eq!(store.status().problems, problems);

    // Another valid name. The old one's value isn't deleted: Windows still finds the file under it.
    rename_file("profiles/ab.toml", "profiles/AB.toml");
    store.rescan();
    assert!(profile(&store, "ab").is_none());
    assert_eq!(name_of(&store, "AB"), "Mine");
    assert_eq!(undo_label(&store), Some("Added profiles/AB.toml"));
    // A new file that Windows couldn't tell from it.
    let new = |files: &mut Files| files.set("profiles/Ab.toml", &Profile::default());
    let error = store.edit(&Edit::new("New"), new, at(1)).unwrap_err();
    assert!(error.to_string().contains("AB.toml"), "{error}");
    let error = store.create("profiles/Ab.toml", &Profile::default(), at(1));
    assert!(matches!(error, Err(StoreError::Refused { .. })));

    // Both there, as after a copy from another system: neither is used, and the known one keeps its value.
    write("profiles/ab.toml", &profile_text("Copy"));
    store.rescan();
    assert_eq!(name_of(&store, "AB"), "Mine");
    assert!(profile(&store, "ab").is_none());
    assert!(rename(&mut store, "AB", "Nope", at(2)).is_err());
}

// ---- Edits ----

#[test]
fn an_edit_is_saved_backed_up_and_a_step_and_a_hand_edit_before_it_is_another() {
    let env = Env::new();
    let mine = |name: &str| format!("# my profile\n{}", profile_text(name));
    env.write(&env.profile("main"), &mine("First"));
    let mut store = env.open();
    env.write(&env.profile("main"), &mine("Hand"));
    assert!(rename(&mut store, "main", "Edited", at(1)).unwrap());
    assert_eq!(env.read(&env.profile("main")), mine("Edited"));
    let names: Vec<String> = store
        .history()
        .configs()
        .map(|files| files.get::<Profile>("profiles/main.toml").unwrap().name)
        .collect();
    assert_eq!(names, ["First", "Hand", "Hand", "Edited"]);
    let backups = env.backup_texts();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].0.starts_with("profiles-main-"));
    assert_eq!(backups[0].1, mine("Hand"));

    // What was written isn't a hand edit, and what changes nothing isn't a step.
    let now = store.files();
    store.rescan();
    assert!(!rename(&mut store, "main", "Edited", at(2)).unwrap());
    assert!(Arc::ptr_eq(&now, &store.files()));
    assert_eq!(steps(&store), 2);

    let undone = store.undo(at(3)).unwrap().unwrap();
    assert_eq!((undone.label.as_str(), undone.target), ("A change", None));
    assert_eq!(store.history().status(), (true, true));
    rename(&mut store, "main", "Again", at(4)).unwrap();
    assert_eq!(store.history().status(), (true, false));
}

#[test]
fn an_edit_keeps_line_endings_and_the_byte_order_mark() {
    let env = Env::new();
    let text = "\u{feff}# mine\r\nversion = 1\r\nname    = 'Main'   # why\r\nspeed = 1_000";
    env.write(&env.profile("main"), text);
    let mut store = env.open();
    edit_profile(&mut store, "main", at(1), |p| p.speed = 500).unwrap();
    assert_eq!(env.read(&env.profile("main")), text.replace("1_000", "500"));
    store.undo(at(2)).unwrap();
    assert_eq!(
        env.read(&env.profile("main")),
        text.replace("1_000", "1000")
    );
}

#[test]
fn an_edit_that_cant_be_made_changes_nothing() {
    let env = Env::new();
    env.write(&env.profile("main"), &profile_text("Main"));
    let mut store = env.open();
    let before = store.files();
    type Change = fn(&mut Files) -> Result<(), String>;
    let changes: [(Change, &str); 5] = [
        (|_| Err("not that".to_owned()), "not that"),
        (
            |files| files.set("profiles/a.b.toml", &Profile::default()),
            "a.b.toml",
        ),
        (
            |files| files.set("../x.toml", &Profile::default()),
            "../x.toml",
        ),
        (
            |files| {
                files.remove(SETTINGS);
                Ok(())
            },
            "always has a value",
        ),
        (
            |files| {
                let keep = 1000;
                files.set(
                    SETTINGS,
                    &Settings {
                        keep,
                        ..Settings::default()
                    },
                )
            },
            "settings.toml: keep",
        ),
    ];
    for (change, message) in changes {
        let error = store.edit(&Edit::new("No"), change, at(1)).unwrap_err();
        assert!(matches!(error, StoreError::Invalid(_)), "{error:?}");
        assert!(error.to_string().contains(message), "{error}");
    }
    assert!(Arc::ptr_eq(&before, &store.files()));
    assert_eq!(steps(&store), 0);
    assert!(!env.backups().exists());
}

#[test]
fn a_locked_file_is_tried_again_and_a_read_only_one_isnt() {
    let env = Env::new();
    env.write(&env.profile("main"), &profile_text("First"));
    let mut store = env.open();
    let path = env.profile("main");
    env.fs.fail_with(Op::Replace, &path, 4, locked);
    let error = rename(&mut store, "main", "Edited", at(1)).unwrap_err();
    assert!(matches!(&error, StoreError::Save { file, .. } if file == "profiles/main.toml"));
    assert_eq!(env.fs.pauses().len(), 3);
    assert_eq!(env.read(&path), profile_text("First"));

    env.fs
        .fail_with(Op::Replace, &path, 2, || io::Error::from_raw_os_error(5));
    rename(&mut store, "main", "Edited", at(2)).unwrap();
    assert_eq!(env.fs.pauses().len(), 5);

    env.fs.fail(Op::Replace, &path, 1);
    rename(&mut store, "main", "Third", at(3)).unwrap_err();
    assert_eq!(env.fs.pauses().len(), 5);
    assert_eq!(name_of(&store, "main"), "Edited");
    assert_eq!(steps(&store), 1);
}

#[test]
fn a_file_edited_by_hand_after_it_was_written_isnt_put_back() {
    let env = Env::new();
    env.write(&env.path(SETTINGS), OFF);
    env.write(&env.profile("main"), &profile_text("First"));
    let mut store = env.open();
    let both = |files: &mut Files| {
        let mut settings: Settings = files.get(SETTINGS).unwrap();
        settings.pinned = "main".into();
        files.set(SETTINGS, &settings)?;
        files.set(
            "profiles/main.toml",
            &Profile {
                name: "Edited".into(),
                ..Profile::default()
            },
        )
    };
    // The profile is written first. Then somebody edits it, and the settings can't be written.
    let path = env.profile("main");
    env.fs.before(Op::Replace, &env.path(SETTINGS), move || {
        std::fs::write(path, profile_text("Hand")).unwrap();
    });
    env.fs.fail(Op::Replace, &env.path(SETTINGS), 1);
    let error = store.edit(&Edit::new("Both"), both, at(1)).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("profiles/main.toml was changed by someone else"),
        "{error}"
    );
    assert_eq!(env.read(&env.profile("main")), profile_text("Hand"));
    assert_eq!(env.read(&env.path(SETTINGS)), OFF);
    store.rescan();
    assert_eq!(name_of(&store, "main"), "Hand");
    assert_eq!(steps(&store), 1);
}

#[test]
fn private_files_are_never_backed_up() {
    let env = Env::new();
    env.write(&env.path(SECRETS), "password = \"one\"\n");
    let mut store = env.open();
    let change = |files: &mut Files| {
        let password = "two".to_owned();
        files.set(
            SECRETS,
            &Secrets {
                password,
                ..Secrets::default()
            },
        )
    };
    store.edit(&Edit::new("Password"), change, at(1)).unwrap();
    assert!(env.read(&env.path(SECRETS)).contains("two"));
    assert!(env.backup_texts().is_empty());
    let shown = format!("{store:?} {:?} {:?}", store.files(), store.status());
    assert!(shown.contains(SECRETS) && !shown.contains("two"), "{shown}");
}

// ---- Undo ----

#[test]
fn undo_and_redo_bring_a_deleted_file_back_and_take_it_away() {
    let env = Env::new();
    env.write(&env.profile("main"), &profile_text("Main"));
    let mut store = env.open();
    let remove = |files: &mut Files| {
        assert!(files.remove("profiles/main.toml"));
        Ok(())
    };
    store.edit(&Edit::new("Removed"), remove, at(1)).unwrap();
    assert!(!env.profile("main").exists());
    assert_eq!(env.backup_texts().len(), 1);
    // One that can't be saved changes nothing.
    env.fs.fail(Op::Replace, &env.profile("main"), 1);
    store.undo(at(2)).unwrap_err();
    assert_eq!(store.status().files.len(), 2);
    assert_eq!(store.history().status(), (true, false));

    store.undo(at(3)).unwrap();
    assert_eq!(name_of(&store, "main"), "Main");
    store.redo(at(4)).unwrap();
    assert!(!env.profile("main").exists());
    assert_eq!(store.undo(at(5)).unwrap().unwrap().label, "Removed");
    assert_eq!(store.undo(at(6)).unwrap(), None);
}

#[test]
fn a_named_file_that_an_edit_made_is_kept_by_undo() {
    let env = Env::new();
    let mut store = env.open();
    edit_settings(&mut store, at(1), |s| s.keep = 3).unwrap();
    let text = env.read(&env.path(SETTINGS));
    env.write(&env.path(SETTINGS), &format!("{text}# mine\n"));
    store.undo(at(2)).unwrap();
    assert_eq!(settings(&store), Settings::default());
    assert!(env.read(&env.path(SETTINGS)).contains("# mine"));
}

#[test]
fn an_undo_leaves_what_was_changed_since_without_a_step() {
    let env = Env::new();
    let mut store = env.open();
    let quiet = |step| Edit {
        target: Some("login".into()),
        step,
        ..Edit::new("Login")
    };
    let set = |login: &str, password: &str| {
        let secrets = Secrets {
            login: login.into(),
            password: password.into(),
        };
        move |files: &mut Files| files.set(SECRETS, &secrets)
    };
    store
        .edit(&Edit::new("Password"), set("", "one"), at(1))
        .unwrap();
    store.undo(at(2)).unwrap();
    store.redo(at(3)).unwrap();
    store.undo(at(4)).unwrap();
    store
        .edit(&quiet(StepKind::None), set("me", ""), at(5))
        .unwrap();
    // No step, and redo stays.
    assert_eq!(store.history().status(), (false, true));
    store.redo(at(6)).unwrap();
    let secrets: Secrets = store.files().get(SECRETS).unwrap();
    assert_eq!(
        (secrets.login.as_str(), secrets.password.as_str()),
        ("me", "one")
    );
    store.undo(at(7)).unwrap();
    let secrets: Secrets = store.files().get(SECRETS).unwrap();
    assert_eq!(
        (secrets.login.as_str(), secrets.password.as_str()),
        ("me", "")
    );
}

#[test]
fn a_drag_is_one_step_until_something_else_changes() {
    let env = Env::new();
    env.write(&env.profile("main"), &profile_text("Main"));
    let mut store = env.open();
    let drag = Edit {
        target: Some("speed".into()),
        step: StepKind::Merge,
        ..Edit::new("Speed")
    };
    let set = |store: &mut Store<_>, speed, secs| {
        let change = move |files: &mut Files| {
            let mut profile: Profile = files.get("profiles/main.toml").unwrap();
            profile.speed = speed;
            files.set("profiles/main.toml", &profile)
        };
        store.edit(&drag, change, at(secs)).unwrap();
    };
    for n in 1..=5 {
        set(&mut store, n, 1);
    }
    assert_eq!(steps(&store), 1);
    // A hand edit, even of a comment, ends it.
    let text = env.read(&env.profile("main"));
    env.write(&env.profile("main"), &format!("# mine\n{text}"));
    set(&mut store, 6, 2);
    assert_eq!(steps(&store), 2);
    store.end_merge();
    set(&mut store, 7, 3);
    assert_eq!(steps(&store), 3);
    let undone = store.undo(at(4)).unwrap().unwrap();
    assert_eq!(undone.target.as_deref(), Some("speed"));
    store.undo(at(5)).unwrap();
    store.undo(at(6)).unwrap();
    assert_eq!(profile(&store, "main").unwrap().speed, 0);
}

#[test]
fn a_file_the_program_made_is_no_step_and_counts_as_missing_for_undo() {
    let env = Env::new();
    let mut store = env.open();
    let name = "profiles/main.toml";
    let made = Profile {
        name: "Default".into(),
        ..Profile::default()
    };
    assert!(store.create(name, &made, at(1)).unwrap());
    assert!(!store.create(name, &made, at(1)).unwrap());
    assert_eq!(steps(&store), 0);
    assert_eq!(name_of(&store, "main"), "Default");

    // Edited, removed, and made again by the program: undo brings back the user's, not the program's.
    rename(&mut store, "main", "Mine", at(2)).unwrap();
    let remove = |files: &mut Files| {
        files.remove(name);
        Ok(())
    };
    store.edit(&Edit::new("Removed"), remove, at(3)).unwrap();
    assert!(store.create(name, &made, at(4)).unwrap());
    store.undo(at(5)).unwrap();
    assert_eq!(name_of(&store, "main"), "Mine");

    // One that the user has changed since is theirs.
    store.redo(at(6)).unwrap();
    store.create(name, &made, at(7)).unwrap();
    env.write(&env.profile("main"), &profile_text("Hand"));
    store.rescan();
    assert_eq!(store.skip().as_deref(), Some("Edited profiles/main.toml"));
    store.undo(at(8)).unwrap();
    assert_eq!(name_of(&store, "main"), "Hand");
}

#[test]
fn a_file_isnt_made_where_one_may_be() {
    let env = Env::new();
    env.write(&env.profile("broken"), BROKEN);
    let mut store = env.open();
    let create = |store: &mut Store<_>, id: &str| {
        store.create(&format!("profiles/{id}.toml"), &Profile::default(), at(1))
    };
    assert!(!create(&mut store, "broken").unwrap());
    assert_eq!(env.read(&env.profile("broken")), BROKEN);
    env.fs.fail(Op::List, &env.config().join("profiles"), 1);
    assert!(matches!(
        create(&mut store, "new"),
        Err(StoreError::Refused { .. })
    ));
    // One that turns up at the last moment is read instead.
    let path = env.profile("new");
    env.fs.before(Op::Replace, &env.profile("new"), move || {
        std::fs::write(path, profile_text("Hand")).unwrap();
    });
    assert!(!create(&mut store, "new").unwrap());
    assert_eq!(name_of(&store, "new"), "Hand");
}

// ---- Backups ----

/// A store whose settings were changed once, and the name of the backup of the old ones.
fn with_a_backup() -> (Env, Store<beals_files::TestFs>, String) {
    let env = Env::new();
    env.write(&env.path(SETTINGS), OFF);
    env.write(&env.profile("main"), &profile_text("Main"));
    let mut store = env.open();
    edit_settings(&mut store, at(1000), |s| s.auto = true).unwrap();
    let backups = store.backups().unwrap();
    assert_eq!((backups.len(), backups[0].1.file.as_str()), (1, SETTINGS));
    let name = backups[0].0.clone();
    (env, store, name)
}

#[test]
fn a_restore_is_one_step_and_backs_up_the_file_first() {
    let (env, mut store, backup) = with_a_backup();
    let changed = env.read(&env.path(SETTINGS));
    // A hand edit just before is a step of its own.
    env.write(&env.profile("main"), &profile_text("Hand"));
    assert_eq!(
        store.restore(&backup, "Restored", at(1002)).unwrap(),
        Restored::Step
    );
    assert_eq!(env.read(&env.path(SETTINGS)), OFF);
    assert!(!settings(&store).auto);
    assert_eq!(steps(&store), 3);
    assert_eq!(undo_label(&store), Some("Restored"));
    assert!(env.backup_texts().iter().any(|(_, text)| *text == changed));
    assert_eq!(
        store.restore(&backup, "Again", at(1003)).unwrap(),
        Restored::Same
    );
    assert_eq!(steps(&store), 3);
    store.undo(at(1004)).unwrap();
    assert_eq!(env.read(&env.path(SETTINGS)), changed);
    // Only the text differs.
    env.write(&env.path(SETTINGS), &format!("# mine\n{OFF}"));
    store.rescan();
    let now = steps(&store);
    assert_eq!(
        store.restore(&backup, "Text", at(1005)).unwrap(),
        Restored::WithoutStep
    );
    assert_eq!(steps(&store), now);
}

#[test]
fn a_restore_brings_back_a_deleted_file_and_replaces_a_broken_one() {
    let (env, mut store, settings_backup) = with_a_backup();
    rename(&mut store, "main", "Renamed", at(2000)).unwrap();
    let backups = store.backups().unwrap();
    let backup = &backups
        .iter()
        .find(|(_, b, _)| b.file == "profiles/main.toml")
        .unwrap()
        .0;
    std::fs::remove_file(env.profile("main")).unwrap();
    assert_eq!(
        store.restore(backup, "Back", at(2001)).unwrap(),
        Restored::Step
    );
    assert_eq!(name_of(&store, "main"), "Main");

    env.write(&env.path(SETTINGS), BROKEN);
    assert_eq!(
        store.restore(&settings_backup, "Mended", at(2002)).unwrap(),
        Restored::Step
    );
    assert!(!settings(&store).auto);
    assert!(env.backup_texts().iter().any(|(_, text)| text == BROKEN));
    // Broken since the start: its value then was never the user's, so there's nothing to go back to.
    env.write(&env.path(SETTINGS), BROKEN);
    let mut store = env.open();
    let restored = store.restore(&settings_backup, "Mended", at(2003)).unwrap();
    assert_eq!(restored, Restored::WithoutStep);
    assert!(!settings(&store).auto && file_status(&store, SETTINGS).is_loaded);
}

#[test]
fn what_isnt_a_good_backup_isnt_restored() {
    let (env, mut store, backup) = with_a_backup();
    let before = env.read(&env.path(SETTINGS));
    std::fs::write(env.backups().join("notes.txt"), "x").unwrap();
    for name in [
        "notes.txt",
        "..\\settings.toml",
        "../settings.toml",
        "settings-20261130-142501.toml",
    ] {
        let error = store.restore(name, "No", at(1002)).unwrap_err();
        assert!(matches!(error, StoreError::Invalid(_)), "{name}: {error:?}");
    }
    for bad in [&b"version = 1\nauto = 3\n"[..], b"\xFF\xFE", b"[x]"] {
        std::fs::write(env.backups().join(&backup), bad).unwrap();
        let error = store.restore(&backup, "No", at(1002)).unwrap_err();
        assert!(matches!(error, StoreError::Invalid(_)), "{error:?}");
        assert_eq!(env.read(&env.path(SETTINGS)), before);
    }
    std::fs::write(env.backups().join(&backup), OFF).unwrap();
    std::fs::rename(env.config(), env.tmp.path().join("away")).unwrap();
    let error = store.restore(&backup, "No", at(1003)).unwrap_err();
    assert!(matches!(error, StoreError::Refused { .. }), "{error:?}");
    assert!(!env.config().exists());
}

#[test]
fn as_many_backups_are_kept_as_was_said() {
    let env = Env::new();
    env.write(&env.profile("main"), &profile_text("0"));
    let mut store = env.open();
    store.set_backup_limits(Duration::from_secs(1), 3);
    for n in 1..=6 {
        rename(&mut store, "main", &n.to_string(), at(n * 10)).unwrap();
    }
    assert_eq!(store.backups().unwrap().len(), 3);
}

// ---- Links ----

/// A link that takes no rights to make: a junction on Windows.
fn link(link: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([link, target])
            .stdout(std::process::Stdio::null())
            .status();
        assert!(made.unwrap().success(), "mklink /J {}", link.display());
    }
}

#[test]
fn a_store_that_refuses_links_writes_nothing_through_one() {
    for swapped in ["config", "config/profiles", "data", "data/backups"] {
        let tmp = tempfile::tempdir().unwrap();
        // The app's own folder: links above it are the user's.
        let root = tmp.path().join("test");
        for (name, text) in [
            (SETTINGS, OFF),
            ("profiles/main.toml", &profile_text("Main")),
        ] {
            let path = path_in(&root, name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let fs = RealFs::new("test").refusing_links(true);
        let mut store = Store::open(fs, rules(&root));
        let change = |n: u32| {
            move |files: &mut Files| {
                files.set(
                    SETTINGS,
                    &Settings {
                        keep: n,
                        ..Settings::default()
                    },
                )?;
                let name = n.to_string();
                files.set(
                    "profiles/main.toml",
                    &Profile {
                        name,
                        ..Profile::default()
                    },
                )
            }
        };
        store
            .edit(&Edit::new("Works"), change(1), at(1000))
            .unwrap();

        // Swapped after the last look.
        // One part at a time: `mklink` takes a `/` for an option.
        let dir = root.join(swapped.split('/').collect::<std::path::PathBuf>());
        let target = tmp.path().join("target");
        std::fs::rename(&dir, &target).unwrap();
        link(&dir, &target);
        let all = |dir: &Path| {
            let files = RealFs::new("test").walk(dir).unwrap().unwrap();
            let read = |path| (std::fs::read(&path).unwrap(), path);
            files.into_iter().map(read).collect::<Vec<_>>()
        };
        let before = all(&target);
        let error = store
            .edit(&Edit::new("No"), change(2), at(5000))
            .unwrap_err();
        assert!(
            !matches!(error, StoreError::Invalid(_)),
            "{swapped}: {error:?}"
        );
        assert!(
            error.to_string().contains("is a link"),
            "{swapped}: {error}"
        );
        assert_eq!(all(&target), before, "{swapped}");
        assert!(store.undo(at(9000)).is_err(), "{swapped}");
        assert_eq!(all(&target), before, "{swapped}");
    }
}
