mod common;

use beals::git::{can_restore, diff, is_work_tree, user_name};
use common::Proj;

const OLD: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
const NEW: &str = "one\n2\nthree\nfour\nfive\nsix\nseven\neight\nnine\n";

#[test]
fn diff_matches_gits_format() {
    // Expected text is what `git diff --no-index --no-prefix` printed for these two files.
    assert_eq!(
        diff("f.txt", OLD, Some(NEW.as_bytes())).unwrap(),
        "diff --git a/f.txt b/f.txt\nindex b00a0f1..9aca2fb 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1,8 +1,9 @@\n one\n-two\n+2\n three\n four\n five\n six\n seven\n eight\n+nine\n"
    );
}

#[test]
fn diff_marks_a_missing_final_newline() {
    assert_eq!(
        diff("nl", "a", Some(b"b\n")).unwrap(),
        "diff --git a/nl b/nl\nindex 2e65efe..6178079 100644\n--- a/nl\n+++ b/nl\n@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n"
    );
}

#[test]
fn diff_of_a_missing_file_and_a_binary_file() {
    let gone = diff("f.txt", "x\ny\n", None).unwrap();
    assert!(gone.contains("deleted file mode 100644\n"), "{gone}");
    assert!(
        gone.ends_with("--- a/f.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-x\n-y\n"),
        "{gone}"
    );
    let bin = diff("b", "x", Some(b"\0\x01")).unwrap();
    assert!(bin.ends_with("Binary files a/b and b/b differ\n"), "{bin}");
}

#[test]
fn work_tree_detection() {
    let p = Proj::new();
    assert!(!is_work_tree(p.path()));
    p.git_init();
    p.write("sub/a.txt", "a\n");
    assert!(is_work_tree(p.path()));
    assert!(is_work_tree(&p.path().join("sub")));
    assert!(!is_work_tree(&p.path().join(".git")));
    assert!(!is_work_tree(&p.path().join("missing")));
}

#[test]
fn user_name_comes_from_the_repository_config() {
    let p = Proj::new();
    p.git_init();
    assert_eq!(user_name(p.path()), "Test");
    // A folder that does not exist yet falls back to the global files and never panics.
    let _ = user_name(&p.path().join("missing"));
}

fn committed() -> Proj {
    let p = Proj::new();
    p.write("a.txt", "a\n");
    p.write("sub/b.txt", "b\n");
    p.write(".gitignore", "ign.txt\n");
    p.git_init();
    p.commit();
    p
}

#[test]
fn clean_tracked_file_can_be_restored() {
    let p = committed();
    assert!(can_restore(p.path(), "a.txt").unwrap());
    assert!(can_restore(&p.path().join("sub"), "b.txt").unwrap());
}

#[test]
fn changed_untracked_ignored_or_missing_files_cannot() {
    let p = committed();
    p.write("a.txt", "mine\n");
    assert!(!can_restore(p.path(), "a.txt").unwrap(), "modified");
    p.write("new.txt", "n\n");
    assert!(!can_restore(p.path(), "new.txt").unwrap(), "untracked");
    p.write("ign.txt", "i\n");
    assert!(!can_restore(p.path(), "ign.txt").unwrap(), "ignored");
    assert!(!can_restore(p.path(), "nope.txt").unwrap(), "unknown");
    assert!(!can_restore(p.path(), "sub").unwrap(), "a directory");
}

#[test]
fn staged_change_cannot_be_restored() {
    let p = committed();
    p.write("a.txt", "staged\n");
    p.git(&["add", "a.txt"]);
    assert!(!can_restore(p.path(), "a.txt").unwrap());
}

#[test]
fn added_but_never_committed_cannot_be_restored() {
    let p = Proj::new();
    p.write("a.txt", "a\n");
    p.git_init();
    p.git(&["add", "a.txt"]);
    assert!(!can_restore(p.path(), "a.txt").unwrap());
}

#[test]
fn assume_unchanged_and_skip_worktree_cannot_be_restored() {
    let p = committed();
    p.git(&["update-index", "--assume-unchanged", "a.txt"]);
    p.write("a.txt", "hidden edit\n");
    assert!(!can_restore(p.path(), "a.txt").unwrap(), "assume-unchanged");
    p.git(&["update-index", "--no-assume-unchanged", "a.txt"]);
    p.git(&["checkout", "--", "a.txt"]);
    p.git(&["update-index", "--skip-worktree", "a.txt"]);
    assert!(!can_restore(p.path(), "a.txt").unwrap(), "skip-worktree");
}

#[test]
fn outside_a_repository_is_an_error() {
    let p = Proj::new();
    p.write("a.txt", "a\n");
    assert!(can_restore(p.path(), "a.txt").is_err());
}
