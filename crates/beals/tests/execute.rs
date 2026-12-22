mod common;

use std::path::Path;

use beals::dry_run::{Change, DryRun};
use beals::engine::{DISK, Plan, execute};
use beals::lock::{LOCK_PATH, Lock};
use common::Proj;

/// A plan that read what is on disk now for `paths` and the lock.
fn plan(dir: &Path, paths: &[&str]) -> Plan {
    Plan {
        writes: paths
            .iter()
            .map(|p| (p.to_string(), "template\n".to_string()))
            .collect(),
        notes: Vec::new(),
        conflicts: Vec::new(),
        lock: Lock::default(),
        seen: paths
            .iter()
            .chain(&[LOCK_PATH])
            .map(|p| (p.to_string(), std::fs::read(dir.join(p)).ok()))
            .collect(),
    }
}

fn refused(dir: &Path, paths: &[&str], named: &str) {
    let err = format!("{:#}", execute(&DISK, dir, &plan(dir, paths)).unwrap_err());
    assert!(err.contains(named), "{err}");
}

#[test]
fn dirty_file_is_refused_and_nothing_written() {
    let p = Proj::new();
    p.write("a.txt", "a\n");
    p.write("b.txt", "b\n");
    p.write(LOCK_PATH, "old lock\n");
    p.git_init();
    p.commit();
    p.write("b.txt", "mine\n");

    refused(p.path(), &["a.txt", "b.txt", "new.txt"], "b.txt");
    assert_eq!(p.read("a.txt"), "a\n");
    assert_eq!(p.read("b.txt"), "mine\n");
    assert_eq!(p.read(LOCK_PATH), "old lock\n");
    assert!(!p.path().join("new.txt").exists());
}

/// Plans a.txt, b.txt and new.txt, then `change`s the project and commits, so git cannot be what
/// refuses. Only `named` is reported, and nothing is written.
fn stale(change: impl FnOnce(&Proj), named: &str) {
    let p = Proj::new();
    p.write("a.txt", "a\n");
    p.write("b.txt", "b\n");
    p.git_init();
    p.commit();
    let plan = plan(p.path(), &["a.txt", "b.txt", "new.txt"]);
    change(&p);
    p.commit();
    let files = ["a.txt", "b.txt", "new.txt", LOCK_PATH];
    let read = || files.map(|f| std::fs::read(p.path().join(f)).ok());
    let before = read();

    let err = format!("{:#}", execute(&DISK, p.path(), &plan).unwrap_err());

    assert!(err.contains("nothing written"), "{err}");
    for f in &files {
        assert_eq!(err.contains(f), *f == named, "{f}: {err}");
    }
    assert_eq!(read(), before);
}

#[test]
fn a_file_changed_after_planning_is_refused_and_nothing_written() {
    stale(|p| p.write("b.txt", "mine\n"), "b.txt");
}

#[test]
fn a_file_that_appeared_after_planning_is_refused_and_nothing_written() {
    stale(|p| p.write("new.txt", "mine\n"), "new.txt");
}

#[test]
fn a_lock_changed_after_planning_is_refused_and_nothing_written() {
    stale(|p| p.write(LOCK_PATH, "edited\n"), LOCK_PATH);
}

#[test]
fn a_file_deleted_after_planning_is_refused_and_nothing_written() {
    stale(
        |p| std::fs::remove_file(p.path().join("b.txt")).unwrap(),
        "b.txt",
    );
}

#[test]
fn ignored_file_is_refused() {
    let p = Proj::new();
    p.write(".gitignore", "a.txt\n");
    p.git_init();
    p.commit();
    p.write("a.txt", "mine\n");

    refused(p.path(), &["a.txt"], "a.txt");
    assert_eq!(p.read("a.txt"), "mine\n");
    assert!(!p.path().join(LOCK_PATH).exists());
}

#[test]
fn existing_file_outside_git_is_refused() {
    let p = Proj::new();
    p.write("a.txt", "mine\n");

    refused(p.path(), &["a.txt"], "a.txt");
    assert_eq!(p.read("a.txt"), "mine\n");
    assert!(!p.path().join(LOCK_PATH).exists());
}

#[test]
fn subdirectory_of_repo_still_checks_dirty() {
    let p = Proj::new();
    p.write("sub/a.txt", "a\n");
    p.git_init();
    p.commit();
    let sub = p.path().join("sub");

    // A committed file is written, so the refusal below is not refusing everything.
    execute(&DISK, &sub, &plan(&sub, &["a.txt"])).unwrap();
    assert_eq!(p.read("sub/a.txt"), "template\n");

    p.write("sub/a.txt", "mine\n");
    refused(&sub, &["a.txt"], "a.txt");
    assert_eq!(p.read("sub/a.txt"), "mine\n");
}

#[test]
fn new_files_are_written_in_a_folder_without_git() {
    let p = Proj::new();
    execute(
        &DISK,
        p.path(),
        &plan(p.path(), &["new.txt", "sub/deep/new.txt"]),
    )
    .unwrap();
    assert_eq!(p.read("new.txt"), "template\n");
    assert_eq!(p.read("sub/deep/new.txt"), "template\n");
    assert!(Lock::load(p.path()).unwrap().is_some());
}

#[test]
fn an_uncommitted_lock_file_does_not_block_an_execute() {
    for committed in [true, false] {
        let p = Proj::new();
        p.write("a.txt", "a\n");
        if committed {
            p.write(LOCK_PATH, "committed lock\n");
        }
        p.git_init();
        p.commit();
        // Edited after the commit, or never committed at all.
        p.write(LOCK_PATH, "edited lock\n");
        execute(&DISK, p.path(), &plan(p.path(), &["a.txt"])).unwrap();
        assert!(
            p.read(LOCK_PATH).starts_with("# Written by beals"),
            "{committed}"
        );
        assert_eq!(p.read("a.txt"), "template\n");
    }
}

#[test]
fn a_hard_linked_target_is_replaced_not_written_through() {
    let p = Proj::new();
    p.write("a.txt", "old\n");
    p.git_init();
    p.commit();
    let outside = tempfile::tempdir().unwrap();
    let other = outside.path().join("other.txt");
    std::fs::hard_link(p.path().join("a.txt"), &other).unwrap();

    execute(&DISK, p.path(), &plan(p.path(), &["a.txt"])).unwrap();

    assert_eq!(p.read("a.txt"), "template\n");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "old\n");
}

#[test]
fn text_is_written_byte_for_byte_and_no_temporary_file_is_left() {
    let p = Proj::new();
    p.write("a.txt", "old\r\n");
    p.git_init();
    p.commit();
    let mut plan = plan(p.path(), &["a.txt"]);
    plan.writes
        .insert("a.txt".into(), "\u{feff}x\r\ny\n".into());
    execute(&DISK, p.path(), &plan).unwrap();
    assert_eq!(
        std::fs::read(p.path().join("a.txt")).unwrap(),
        "\u{feff}x\r\ny\n".as_bytes()
    );
    let mut names: Vec<_> = std::fs::read_dir(p.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, [".config", ".git", "a.txt"]);
}

#[cfg(unix)]
#[test]
fn a_replaced_file_keeps_its_executable_bit() {
    use std::os::unix::fs::PermissionsExt;

    let p = Proj::new();
    p.write("run.sh", "old\n");
    let run = p.path().join("run.sh");
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.git_init();
    p.commit();
    execute(&DISK, p.path(), &plan(p.path(), &["run.sh"])).unwrap();
    assert_eq!(p.read("run.sh"), "template\n");
    let mode = std::fs::metadata(&run).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}

/// The check must refuse by the file's mode, as `RealFs` does, and not only by opening it: root may open
/// a read-only file. The reason given tells the two apart for any user.
#[test]
fn a_read_only_file_is_refused_before_anything_is_written() {
    let p = Proj::new();
    p.write("a.txt", "a\n");
    p.write("b.txt", "b\n");
    p.git_init();
    p.commit();
    let file = p.path().join("b.txt");
    let before = std::fs::metadata(&file).unwrap().permissions();
    let mut read_only = before.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&file, read_only).unwrap();
    let plan = plan(p.path(), &["a.txt", "b.txt"]);
    let real = execute(&DISK, p.path(), &plan);
    let dry = execute(&DryRun::new(p.path()), p.path(), &plan);
    // Windows cannot delete a read-only file, so put it back for the cleanup.
    std::fs::set_permissions(&file, before).unwrap();
    for result in [real, dry] {
        let err = format!("{:#}", result.unwrap_err());
        assert!(err.contains("b.txt: cannot be written"), "{err}");
        assert!(err.contains("b.txt is read-only"), "{err}");
    }
    assert_eq!(p.read("a.txt"), "a\n");
    assert_eq!(p.read("b.txt"), "b\n");
    assert!(!p.path().join(LOCK_PATH).exists());
}

/// A rename needs a writable folder. A folder that isn't must stop the run before the first file is
/// written, not half way through.
#[cfg(unix)]
#[test]
fn a_read_only_folder_is_refused_before_anything_is_written() {
    use std::os::unix::fs::PermissionsExt;

    let p = Proj::new();
    p.write("a.txt", "a\n");
    p.write("ro/b.txt", "b\n");
    p.git_init();
    p.commit();
    let ro = p.path().join("ro");
    let mode = |mode| std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(0o555);
    if std::fs::write(ro.join("probe"), "").is_ok() {
        return; // root writes anywhere
    }
    refused(p.path(), &["a.txt", "ro/b.txt"], "ro/b.txt");
    refused(p.path(), &["a.txt", "ro/new/c.txt"], "ro/new/c.txt");
    mode(0o755);
    assert_eq!(p.read("a.txt"), "a\n");
    assert!(!p.path().join(LOCK_PATH).exists());
}

/// The disk opens `mise.toml` as `Mise.toml`, but git tracks the other spelling: committing first
/// cannot help, so the refusal says what is wrong.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_target_tracked_under_another_case_is_refused_with_the_real_reason() {
    let p = Proj::new();
    p.write("Mise.toml", "a\n");
    if !p.path().join("mise.toml").exists() {
        return; // a case-sensitive volume, which macOS can have: two files
    }
    p.git_init();
    p.commit();
    let err = format!(
        "{:#}",
        execute(&DISK, p.path(), &plan(p.path(), &["mise.toml"])).unwrap_err()
    );
    assert!(
        err.contains("mise.toml is tracked by git as Mise.toml"),
        "{err}"
    );
    assert!(!err.contains("cannot restore"), "{err}");
    assert_eq!(p.read("Mise.toml"), "a\n");
}

/// A rename over a file needs every program holding it open to allow deleting it. One that does
/// not must stop the run before the first file is written, not half way through.
#[cfg(windows)]
#[test]
fn a_file_held_open_without_delete_sharing_is_refused_before_anything_is_written() {
    use std::os::windows::fs::OpenOptionsExt;

    let p = Proj::new();
    p.write("a.txt", "a\n");
    p.write("b.txt", "b\n");
    p.git_init();
    p.commit();
    // Read and write sharing, no delete sharing.
    let _held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(p.path().join("b.txt"))
        .unwrap();

    refused(p.path(), &["a.txt", "b.txt"], "b.txt");
    assert_eq!(p.read("a.txt"), "a\n");
    assert_eq!(p.read("b.txt"), "b\n");
    assert!(!p.path().join(LOCK_PATH).exists());
}

#[test]
fn a_dry_run_collects_the_changes_and_leaves_the_disk_alone() {
    let p = Proj::new();
    p.write("sub/a.txt", "a\n");
    p.write("same.txt", "template\n");
    p.git_init();
    p.commit();
    let dry = DryRun::new(p.path());
    execute(
        &dry,
        p.path(),
        &plan(p.path(), &["sub/a.txt", "same.txt", "new/deep.txt"]),
    )
    .unwrap();
    let mut changes = dry.changes().unwrap();
    let lock = changes.remove(0);
    assert_eq!((lock.path.as_str(), lock.before), (LOCK_PATH, None));
    let change = |path: &str, before: Option<&str>| Change {
        path: path.to_owned(),
        before: before.map(|b| b.as_bytes().to_owned()),
        after: b"template\n".to_vec(),
    };
    // `same.txt` was written what it already held, so it is no change.
    assert_eq!(
        changes,
        [
            change("new/deep.txt", None),
            change("sub/a.txt", Some("a\n"))
        ]
    );
    assert_eq!(p.read("sub/a.txt"), "a\n");
    assert!(!p.path().join("new").exists());
    assert!(!p.path().join(LOCK_PATH).exists());
}
