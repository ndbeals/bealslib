//! `beals try`: a command runs on an overlay, and what it changed is applied afterwards. Ignored by
//! default: they mount a FUSE file system, over temporary folders only.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use beals::trial::Trial;
use tempfile::TempDir;

fn sh(dir: &Path, script: &str) -> String {
    let out = Command::new("sh")
        .args(["-ec", script])
        .current_dir(dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{script}\n{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

/// A repository with one commit that ignores `out/`.
fn repo() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    sh(
        dir.path(),
        "git init -q -b main; git config user.name t; git config user.email t@t
         git config commit.gpgsign false; git config core.hooksPath .git/hooks
         mkdir sub; echo a > a; echo b > sub/b; echo out/ > .gitignore
         git add .; git commit -qm first",
    );
    dir
}

fn run(dir: &Path, script: &str) -> Trial {
    Trial::run(dir, &["sh", "-ec", script].map(str::to_owned)).unwrap()
}

fn paths(trial: &Trial) -> Vec<&str> {
    let outside_git = trial.changes.iter().filter(|c| !c.in_git());
    outside_git.map(|c| c.path.as_str()).collect()
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_a_commit_lands_only_when_applied() {
    let repo = repo();
    let trial = run(
        repo.path(),
        "echo two > a; git add .; git commit -qm second; git tag v1",
    );
    assert!(trial.status.success());
    assert_eq!(paths(&trial), ["a"]);
    assert_eq!(
        sh(
            repo.path(),
            "cat a; git log --format=%s; git tag; git --no-optional-locks status --short"
        ),
        "a\nfirst\n"
    );
    trial.apply().unwrap();
    assert_eq!(
        sh(
            repo.path(),
            "cat a; git log --format=%s; git tag; git status --short; git fsck --strict"
        ),
        "two\nsecond\nfirst\nv1\n"
    );
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_every_kind_of_change_is_applied() {
    let repo = repo();
    let real = repo.path();
    symlink("a", real.join("link")).unwrap();
    fs::set_permissions(real.join("a"), fs::Permissions::from_mode(0o600)).unwrap();
    let trial = run(
        real,
        "chmod +x a; echo more >> a; rm -r sub; echo file > sub; rm link; mkdir link
         echo in > link/in; mkdir -p new/deep; echo n > new/deep/n; ln -s nowhere dangling
         touch -d 2020-01-01T00:00:00Z new/deep/n",
    );
    trial.apply().unwrap();
    assert_eq!(fs::read_to_string(real.join("a")).unwrap(), "a\nmore\n");
    // The rest of the mode stays: what was private is still private.
    let mode = fs::metadata(real.join("a")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(fs::read_to_string(real.join("sub")).unwrap(), "file\n");
    assert_eq!(fs::read_to_string(real.join("link/in")).unwrap(), "in\n");
    assert_eq!(
        fs::read_link(real.join("dangling")).unwrap(),
        Path::new("nowhere")
    );
    assert_eq!(sh(real, "date -u -r new/deep/n +%Y"), "2020\n");
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_files_git_ignores_are_left_out() {
    let repo = repo();
    let trial = run(repo.path(), "mkdir out; echo x > out/x; echo c > c");
    assert_eq!((paths(&trial), trial.ignored), (vec!["c"], 1));
    trial.apply().unwrap();
    assert!(repo.path().join("c").exists() && !repo.path().join("out").exists());
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_nothing_is_applied_over_a_file_changed_meanwhile() {
    for path in ["a", "c", "sub/b"] {
        let repo = repo();
        let trial = run(repo.path(), "echo mine > a; echo c > c; rm sub/b");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(repo.path().join(path), "theirs").unwrap();
        let error = trial.apply().unwrap_err().to_string();
        assert!(
            error.contains(path) && error.contains("nothing written"),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(repo.path().join(path)).unwrap(),
            "theirs"
        );
        let changed = sh(repo.path(), "git status --short");
        assert_eq!(changed.lines().count(), 1, "{changed}");
    }
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_it_runs_where_it_was_called_over_the_whole_repository() {
    let repo = repo();
    let trial = run(
        &repo.path().join("sub"),
        "cat ../a > c; test \"$PWD\" = \"$(pwd -P)\"",
    );
    assert!(trial.status.success());
    assert_eq!(paths(&trial), ["sub/c"]);
    // Outside a repository it is the folder itself.
    let plain = tempfile::tempdir().unwrap();
    assert_eq!(paths(&run(plain.path(), "echo x > x")), ["x"]);
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_a_program_left_running_is_waited_for() {
    let repo = repo();
    let trial = run(
        repo.path(),
        "echo x > lock; (sleep 0.3; rm lock; echo late > late) > /dev/null 2>&1 &",
    );
    assert_eq!((paths(&trial), trial.still_used), (vec!["late"], false));
    trial.apply().unwrap();
    assert_eq!(
        fs::read_to_string(repo.path().join("late")).unwrap(),
        "late\n"
    );
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_git_does_no_maintenance_in_the_overlay() {
    let repo = repo();
    sh(
        repo.path(),
        "git config gc.auto 1; git config maintenance.auto true",
    );
    let trial = run(
        repo.path(),
        "echo two > a; git commit -qam second; git config maintenance.auto",
    );
    assert!(
        trial
            .changes
            .iter()
            .all(|c| !c.path.contains("pack") && !c.path.ends_with(".lock"))
    );
    let asked = run(repo.path(), "git config maintenance.auto > seen");
    let seen = asked.changes.iter().find(|c| c.path == "seen").unwrap();
    assert_eq!(
        asked.contents(seen).unwrap()[1].as_deref(),
        Some(&b"false\n"[..])
    );
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_a_linked_worktree_is_refused() {
    let repo = repo();
    let at = tempfile::tempdir().unwrap();
    let tree = at.path().join("tree");
    sh(
        repo.path(),
        &format!("git worktree add -q {}", tree.display()),
    );
    let Err(error) = Trial::run(&tree, &["true".to_owned()]) else {
        panic!("a commit there would have been real");
    };
    assert!(error.to_string().contains("worktree"), "{error}");
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_the_command_line_shows_changes_and_passes_the_exit_code_on() {
    let repo = repo();
    let beals = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_beals"))
            .args(args)
            .current_dir(repo.path())
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            out.status.code().unwrap(),
            text(out.stdout),
            text(out.stderr),
        )
    };
    let script =
        "echo two > a; rm sub/b; chmod +x .gitignore; mkdir out; echo > out/x; git tag v1; exit 3";
    let (code, out, _) = beals(&["-n", "try", "--", "sh", "-c", script]);
    assert_eq!(code, 3, "{out}");
    for line in [
        "-a\n+two\n",
        "would write a\n",
        "would delete sub/b\n",
        "would make .gitignore executable\n",
        "would write .git/refs/tags/v1\n",
        "left out: 1 file that git ignores\n",
        "dry run, nothing changed\n",
    ] {
        assert!(out.contains(line), "{line:?} is not in\n{out}");
    }
    // Everything after the first `--` is the command's, a second one included.
    let words = ["-n", "try", "--", "echo", "-n", "--", "--review"];
    assert!(beals(&words).1.starts_with("-- --review"));
    let (code, _, error) = beals(&["-n", "try", "echo"]);
    assert!(code == 2 && error.contains("--"), "{error}");
    // It has to ask, so without a terminal it does not even run the command.
    let (code, out, error) = beals(&["try", "--", "sh", "-c", "echo ran"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(error.contains("terminal"), "{error}");
}

#[test]
#[ignore = "mounts a FUSE file system"]
fn live_a_large_file_is_named_but_not_shown_and_still_applied() {
    let repo = repo();
    let script = "yes | head -c 3M > large; yes | head -c 300M > out-of-place; rm out-of-place";
    let trial = run(repo.path(), script);
    trial.apply().unwrap();
    assert_eq!(
        fs::metadata(repo.path().join("large")).unwrap().len(),
        3 << 20
    );
    assert_eq!(
        &fs::read(repo.path().join("large")).unwrap()[..4],
        b"y\ny\n"
    );
    let out = Command::new(env!("CARGO_BIN_EXE_beals"))
        .args(["-n", "try", "--", "sh", "-c", "yes | head -c 4M > large"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        text,
        "would write large (4 MB, too large to show)\ndry run, nothing changed\n"
    );
}
