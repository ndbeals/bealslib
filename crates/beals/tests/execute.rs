mod common;

use beals::engine::{Plan, execute};
use beals::lock::{LOCK_PATH, Lock};
use common::Proj;

fn plan(paths: &[&str]) -> Plan {
    Plan {
        writes: paths
            .iter()
            .map(|p| (p.to_string(), "template\n".to_string()))
            .collect(),
        notes: Vec::new(),
        conflicts: Vec::new(),
        lock: Lock::default(),
    }
}

fn refused(dir: &std::path::Path, paths: &[&str], named: &str) {
    let err = format!("{:#}", execute(dir, &plan(paths)).unwrap_err());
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
    execute(&sub, &plan(&["a.txt"])).unwrap();
    assert_eq!(p.read("sub/a.txt"), "template\n");

    p.write("sub/a.txt", "mine\n");
    refused(&sub, &["a.txt"], "a.txt");
    assert_eq!(p.read("sub/a.txt"), "mine\n");
}
