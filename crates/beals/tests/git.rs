mod common;

use beals::git::{can_restore, diff, is_work_tree, tracked_as, user_name};
use common::Proj;
use std::process::Command;

const OLD: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";
const NEW: &str = "one\n2\nthree\nfour\nfive\nsix\nseven\neight\nnine\n";

const SIDES: (&str, &str) = ("template", "project");

#[test]
fn diff_of_a_new_file() {
    // What `git diff --no-index /dev/null f.txt` prints, for a file with text and an empty one.
    assert_eq!(
        diff("f.txt", ("a", "b"), None, Some(b"x\n")).unwrap(),
        "diff --git a/f.txt b/f.txt\nnew file mode 100644\nindex 0000000..587be6b\n--- /dev/null\n+++ b/f.txt\n@@ -0,0 +1 @@\n+x\n"
    );
    assert_eq!(
        diff("empty", ("a", "b"), None, Some(b"")).unwrap(),
        "diff --git a/empty b/empty\nnew file mode 100644\nindex 0000000..e69de29\n"
    );
}

#[test]
fn diff_matches_gits_format() {
    // What `git diff --no-index --src-prefix=template/ --dst-prefix=project/` prints for these files.
    assert_eq!(
        diff("f.txt", SIDES, Some(OLD.as_bytes()), Some(NEW.as_bytes())).unwrap(),
        "diff --git template/f.txt project/f.txt\nindex b00a0f1..9aca2fb 100644\n--- template/f.txt\n+++ project/f.txt\n@@ -1,8 +1,9 @@\n one\n-two\n+2\n three\n four\n five\n six\n seven\n eight\n+nine\n"
    );
}

#[test]
fn diff_marks_a_missing_final_newline() {
    assert_eq!(
        diff("nl", SIDES, Some(b"a"), Some(b"b\n")).unwrap(),
        "diff --git template/nl project/nl\nindex 2e65efe..6178079 100644\n--- template/nl\n+++ project/nl\n@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+b\n"
    );
}

#[test]
fn diff_of_a_missing_file_and_a_binary_file() {
    let gone = diff("f.txt", SIDES, Some(b"x\ny\n"), None).unwrap();
    assert!(gone.contains("deleted file mode 100644\n"), "{gone}");
    assert!(
        gone.ends_with("--- template/f.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-x\n-y\n"),
        "{gone}"
    );
    let bin = diff("b", SIDES, Some(b"x"), Some(b"\0\x01")).unwrap();
    assert!(
        bin.ends_with("Binary files template/b and project/b differ\n"),
        "{bin}"
    );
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

/// Only Linux lets a folder have such a name.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_whose_name_is_not_unicode_is_no_obstacle() {
    use std::os::unix::ffi::OsStrExt;
    let p = committed();
    let odd = p.path().join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
    std::fs::create_dir(&odd).unwrap();
    std::fs::write(odd.join("c.txt"), "c\n").unwrap();
    assert!(!can_restore(&odd, "c.txt").unwrap(), "untracked");
    p.commit();
    assert!(can_restore(&odd, "c.txt").unwrap());
    assert!(tracked_as(&odd, "C.txt").unwrap().is_some());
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

/// Git's output for `args` in the project, trimmed.
fn git_out(p: &Proj, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(p.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_tracked_symlink_cannot_be_restored() {
    let p = committed();
    // Tracked as a link (mode 120000); a checkout without symlinks leaves a plain file like this.
    let id = git_out(&p, &["hash-object", "-w", "a.txt"]);
    p.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("120000,{id},link"),
    ]);
    p.git(&["commit", "-q", "-m", "link"]);
    p.write("link", "a.txt");
    assert!(!can_restore(p.path(), "link").unwrap());
}

#[cfg(unix)]
#[test]
fn a_symlink_in_place_of_a_tracked_file_cannot_be_restored() {
    let p = committed();
    std::fs::remove_file(p.path().join("a.txt")).unwrap();
    std::os::unix::fs::symlink("sub/b.txt", p.path().join("a.txt")).unwrap();
    assert!(!can_restore(p.path(), "a.txt").unwrap());
}

#[test]
fn a_file_in_a_linked_worktree_is_judged_by_that_worktree() {
    let p = committed();
    let elsewhere = tempfile::tempdir().unwrap();
    let linked = elsewhere.path().join("linked");
    p.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "side",
        linked.to_str().unwrap(),
    ]);
    assert!(can_restore(&linked, "a.txt").unwrap());
    std::fs::write(linked.join("a.txt"), "mine\n").unwrap();
    assert!(!can_restore(&linked, "a.txt").unwrap());
    assert!(
        can_restore(p.path(), "a.txt").unwrap(),
        "the main checkout is untouched"
    );
}

#[test]
fn a_clean_crlf_checkout_can_be_restored() {
    let p = Proj::new();
    p.git_init();
    p.git(&["config", "core.autocrlf", "true"]);
    p.write("a.txt", "a\nb\n");
    p.commit();
    std::fs::remove_file(p.path().join("a.txt")).unwrap();
    p.git(&["checkout", "--", "a.txt"]);
    assert_eq!(
        std::fs::read(p.path().join("a.txt")).unwrap(),
        b"a\r\nb\r\n"
    );
    assert!(can_restore(p.path(), "a.txt").unwrap());
    p.write("a.txt", "a\r\nc\r\n");
    assert!(!can_restore(p.path(), "a.txt").unwrap(), "edited");
}

#[test]
fn another_spelling_of_a_tracked_name_cannot_be_restored() {
    let p = committed();
    // Git's index is case-sensitive, so this is not the tracked file even where the disk would
    // open it.
    assert!(!can_restore(p.path(), "A.TXT").unwrap());
    assert_eq!(
        tracked_as(p.path(), "A.TXT").unwrap().as_deref(),
        Some("a.txt")
    );
    assert_eq!(
        tracked_as(&p.path().join("sub"), "B.txt")
            .unwrap()
            .as_deref(),
        Some("sub/b.txt")
    );
    assert_eq!(
        tracked_as(p.path(), "a.txt").unwrap(),
        None,
        "same spelling"
    );
    assert_eq!(tracked_as(p.path(), "new.txt").unwrap(), None, "untracked");
}

#[test]
fn a_name_tracked_in_both_spellings_is_not_a_respelling() {
    // A repository made on Linux can track README.md and readme.md. Neither is "another
    // spelling": an edit in one needs a commit, not a rename.
    let p = committed();
    let id = git_out(&p, &["hash-object", "-w", "a.txt"]);
    for name in ["README.md", "readme.md"] {
        p.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{id},{name}"),
        ]);
    }
    p.git(&["commit", "-q", "-m", "both"]);
    assert_eq!(tracked_as(p.path(), "readme.md").unwrap(), None);
    assert_eq!(tracked_as(p.path(), "README.md").unwrap(), None);
    assert_eq!(
        tracked_as(p.path(), "Readme.md").unwrap().as_deref(),
        Some("README.md")
    );
}

#[test]
fn ignores_follows_every_rule_file() {
    let dir = tempfile::tempdir().unwrap();
    let at = |path: &str| dir.path().join(path);
    gix::init(dir.path()).unwrap();
    std::fs::create_dir_all(at("sub")).unwrap();
    std::fs::write(at(".gitignore"), "/target/\n*.log\n").unwrap();
    std::fs::write(at("sub/.gitignore"), "!keep.log\n/made\n").unwrap();
    std::fs::write(at(".git/info/exclude"), "mine\n").unwrap();
    let mut ignores = beals::git::ignores(dir.path()).unwrap();
    // None of these exist: a build is about to write them.
    for path in [
        "target/debug/deps/a.o",
        "x.log",
        "sub/x.log",
        "sub/made",
        "sub/mine",
    ] {
        assert!(ignores(path), "{path}");
    }
    for path in ["a", "sub/target/a", "sub/keep.log", "made", "new/deep/file"] {
        assert!(!ignores(path), "{path}");
    }
}
