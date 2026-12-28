use std::cmp::Ordering;
use std::process::{Command, Output};

use beals::dry_run::DryRun;
use beals::engine::DISK;
use beals::semver::{
    Part, bump, compare, land, parse, read_version, rehearse, release, write_version,
};

mod common;
use common::Proj;

fn v(text: &str) -> semver::Version {
    parse(text).unwrap()
}

fn beals(args: &[&str]) -> Output {
    Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
        .args(args)
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn bump_clears_lower_parts() {
    let version = v("1.2.3");
    assert_eq!(bump(&version, Part::Major).unwrap().to_string(), "2.0.0");
    assert_eq!(bump(&version, Part::Minor).unwrap().to_string(), "1.3.0");
    assert_eq!(bump(&version, Part::Patch).unwrap().to_string(), "1.2.4");
}

#[test]
fn bump_clears_pre_release_and_build() {
    assert_eq!(
        bump(&v("1.2.3-rc.1+x"), Part::Patch).unwrap().to_string(),
        "1.2.4"
    );
}

#[test]
fn bump_errors_instead_of_overflowing() {
    let max = u64::MAX;
    assert!(bump(&v(&format!("{max}.0.0")), Part::Major).is_err());
    assert!(bump(&v(&format!("1.{max}.0")), Part::Minor).is_err());
    assert!(bump(&v(&format!("1.2.{max}")), Part::Patch).is_err());
    let out = beals(&["semver", "bump", "patch", &format!("1.2.{max}")]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn compare_orders_pre_release_below_release() {
    assert_eq!(compare(&v("1.0.0-rc.1"), &v("1.0.0")), Ordering::Less);
    assert_eq!(compare(&v("1.0.1"), &v("1.0.0")), Ordering::Greater);
}

#[test]
fn compare_ignores_build_metadata() {
    assert_eq!(compare(&v("1.0.0+a"), &v("1.0.0+b")), Ordering::Equal);
}

#[test]
fn parse_accepts_one_v_and_rejects_junk() {
    assert_eq!(v("v1.2.3").to_string(), "1.2.3");
    for bad in ["1.2", "01.2.3", "", "v", "vv1.2.3"] {
        assert!(parse(bad).is_err(), "{bad:?} should be rejected");
    }
}

#[test]
fn cli_bump_prints_the_next_version() {
    let out = beals(&["semver", "bump", "minor", "1.2.3"]);
    assert!(out.status.success());
    assert_eq!(stdout(&out), "1.3.0\n");
}

#[test]
fn cli_bump_rejects_bad_input_with_exit_2() {
    let out = beals(&["semver", "bump", "patch", "1.2"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("error:"));
}

#[test]
fn cli_compare_prints_the_order() {
    assert_eq!(
        stdout(&beals(&["semver", "compare", "1.0.0-rc.1", "1.0.0"])),
        "less\n"
    );
    assert_eq!(
        stdout(&beals(&["semver", "compare", "1.0.0+a", "1.0.0+b"])),
        "equal\n"
    );
    assert_eq!(
        stdout(&beals(&["semver", "compare", "2.0.0", "1.9.9"])),
        "greater\n"
    );
}

#[test]
fn cli_check_exits_0_or_1() {
    let ok = beals(&["semver", "check", "1.2.3"]);
    assert_eq!(ok.status.code(), Some(0));
    assert!(ok.stdout.is_empty());
    let bad = beals(&["semver", "check", "1.2"]);
    assert_eq!(bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad.stderr).starts_with("error:"));
}

const WORKSPACE: &str = "# the workspace
[workspace]
members = [\"crates/*\"]

[workspace.package]
# lockstep
version = \"0.1.0\" # bumped by beals
edition = \"2024\"

[workspace.lints.rust]
unsafe_code = \"deny\"
";

#[test]
fn get_reads_workspace_version() {
    let p = Proj::new();
    p.write("Cargo.toml", WORKSPACE);
    assert_eq!(read_version(p.path()).unwrap().to_string(), "0.1.0");
}

#[test]
fn set_keeps_comments() {
    let p = Proj::new();
    for manifest in [WORKSPACE.to_owned(), WORKSPACE.replace('\n', "\r\n")] {
        p.write("Cargo.toml", &manifest);
        write_version(&DISK, p.path(), &v("0.2.0")).unwrap();
        assert_eq!(
            p.read("Cargo.toml"),
            manifest.replace("\"0.1.0\"", "\"0.2.0\"")
        );
    }
}

#[test]
fn get_without_workspace_version_errors() {
    let p = Proj::new();
    p.write(
        "Cargo.toml",
        "[package]\nname = \"x\"\nversion = \"1.0.0\"\n",
    );
    let err = format!("{:#}", read_version(p.path()).unwrap_err());
    assert!(err.contains("workspace.package"), "{err}");
    assert!(err.contains("Cargo.toml"), "{err}");
    assert!(write_version(&DISK, p.path(), &v("1.0.1")).is_err());
}

#[test]
fn set_does_not_create_a_missing_version() {
    for manifest in [
        "[workspace]\nmembers = []\n",
        "[workspace]\nmembers = []\n\n[workspace.package]\nedition = \"2024\"\n",
    ] {
        let p = Proj::new();
        p.write("Cargo.toml", manifest);
        let err = format!(
            "{:#}",
            write_version(&DISK, p.path(), &v("1.0.0")).unwrap_err()
        );
        assert!(err.contains("workspace.package"), "{err}");
        assert_eq!(p.read("Cargo.toml"), manifest);
    }
}

#[test]
fn get_rejects_a_version_that_is_not_a_string_or_not_cargo_valid() {
    for (value, want) in [("1", "not a string"), ("\"v1.2.3\"", "v1.2.3")] {
        let p = Proj::new();
        p.write(
            "Cargo.toml",
            &format!("[workspace]\n\n[workspace.package]\nversion = {value}\n"),
        );
        let err = format!("{:#}", read_version(p.path()).unwrap_err());
        assert!(err.contains(want), "{value}: {err}");
    }
}

#[test]
fn get_without_a_manifest_errors() {
    let p = Proj::new();
    let err = format!("{:#}", read_version(p.path()).unwrap_err());
    assert!(err.contains("Cargo.toml"), "{err}");
}

#[test]
fn cli_get_prints_the_version() {
    let p = Proj::new();
    p.write("Cargo.toml", WORKSPACE);
    let out = beals(&["semver", "get", p.path().to_str().unwrap()]);
    assert!(out.status.success());
    assert_eq!(stdout(&out), "0.1.0\n");
}

#[test]
fn cli_set_writes_without_a_leading_v() {
    let p = Proj::new();
    p.write("Cargo.toml", WORKSPACE);
    let out = beals(&["semver", "set", "v0.3.1", p.path().to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        p.read("Cargo.toml")
            .contains("version = \"0.3.1\" # bumped")
    );
}

/// What `cargo generate-lockfile` writes for [`repo`].
const LOCKFILE: &str = "# This file is automatically @generated by Cargo.\n# It is not intended for manual editing.\nversion = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n";

/// A temp git repo on `main` holding a one-crate workspace at 0.1.0, committed with its lockfile.
fn repo() -> Proj {
    let p = Proj::new();
    p.git_init();
    p.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n\n[workspace.package]\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    p.write(
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\nversion.workspace = true\nedition.workspace = true\n",
    );
    p.write("crates/a/src/lib.rs", "");
    p.write("Cargo.lock", LOCKFILE);
    p.commit();
    p
}

fn git_out(p: &Proj, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(p.path())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Everything a refusal must leave alone: HEAD, tags, worktrees, the index and work tree, and the
/// manifest.
fn snapshot(p: &Proj) -> [String; 6] {
    [
        git_out(p, &["worktree", "list"]),
        git_out(p, &["rev-parse", "HEAD"]),
        git_out(p, &["tag"]),
        git_out(p, &["status", "--porcelain", "-uall"]),
        p.read("Cargo.toml"),
        p.read("Cargo.lock"),
    ]
}

#[test]
fn release_patch_commits_and_tags() {
    let p = repo();
    let version = release(p.path(), Part::Patch).unwrap();
    assert_eq!(version.to_string(), "0.1.1");
    assert_eq!(
        git_out(&p, &["log", "-1", "--format=%s"]),
        "chore(release): v0.1.1\n"
    );
    assert_eq!(git_out(&p, &["tag"]), "v0.1.1\n");
    assert!(p.read("Cargo.toml").contains("version = \"0.1.1\""));
    assert!(p.read("Cargo.lock").contains("version = \"0.1.1\""));
    assert_eq!(git_out(&p, &["status", "--porcelain", "-uall"]), "");
}

#[test]
fn dry_run_changes_nothing() {
    let p = repo();
    let before = snapshot(&p);
    let rehearsal = rehearse(p.path(), Part::Minor).unwrap();
    assert_eq!(rehearsal.version.to_string(), "0.2.0");
    assert_eq!(rehearsal.files, ["Cargo.lock", "Cargo.toml"]);
    assert_eq!(snapshot(&p), before);
}

#[test]
fn refuses_dirty_tree() {
    let p = repo();
    p.write("untracked.txt", "x");
    let before = snapshot(&p);
    let err = format!("{:#}", release(p.path(), Part::Patch).unwrap_err());
    assert!(err.contains("uncommitted"), "{err}");
    assert_eq!(snapshot(&p), before);
}

#[test]
fn refuses_other_branch() {
    let p = repo();
    p.git(&["switch", "-q", "-c", "topic"]);
    let before = snapshot(&p);
    let err = format!("{:#}", release(p.path(), Part::Patch).unwrap_err());
    assert!(err.contains("main"), "{err}");
    assert_eq!(snapshot(&p), before);
}

#[test]
fn refuses_existing_tag() {
    let p = repo();
    p.git(&["tag", "v0.1.1"]);
    let before = snapshot(&p);
    let err = format!("{:#}", release(p.path(), Part::Patch).unwrap_err());
    assert!(err.contains("v0.1.1"), "{err}");
    assert_eq!(snapshot(&p), before);
}

#[test]
fn failure_after_write_restores_cargo_toml() {
    let p = repo();
    // A member that is not on disk makes `cargo update` fail after the version was written.
    let broken = p.read("Cargo.toml").replace("crates/*", "crates/gone");
    p.write("Cargo.toml", &broken);
    p.commit();
    let before = snapshot(&p);
    let err = format!("{:#}", release(p.path(), Part::Patch).unwrap_err());
    assert!(err.contains("cargo update"), "{err}");
    assert!(err.contains("cargo fetch"), "{err}");
    assert_eq!(snapshot(&p), before);
}

#[test]
fn cli_release_prints_the_tag_and_the_push_line() {
    let p = repo();
    let dir = p.path().to_str().unwrap();
    let dry = beals(&["semver", "release", "patch", dir, "--dry-run"]);
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let text = stdout(&dry);
    assert!(
        text.contains("-version = \"0.1.0\"\n+version = \"0.1.1\"\n"),
        "{text}"
    );
    assert!(
        text.ends_with("would write Cargo.toml\nwould release v0.1.1 (dry run, nothing changed)\n"),
        "{text}"
    );
    let out = beals(&["semver", "release", "patch", dir]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        stdout(&out),
        "v0.1.1\npush with: git push --atomic origin main v0.1.1\n"
    );
}

#[test]
fn cli_release_push_sends_main_and_the_tag_to_origin() {
    let p = repo();
    let remote = Proj::new();
    remote.git(&["init", "-q", "--bare"]);
    p.git(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
    let out = beals(&[
        "semver",
        "release",
        "patch",
        p.path().to_str().unwrap(),
        "--push",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(stdout(&out), "v0.1.1\npushed main and v0.1.1 to origin\n");
    let at = |args: &[&str]| {
        let o = Command::new("git")
            .args(args)
            .current_dir(remote.path())
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    assert_eq!(at(&["tag"]), "v0.1.1\n");
    assert_eq!(
        at(&["rev-parse", "main"]),
        git_out(&p, &["rev-parse", "HEAD"])
    );
}

#[test]
fn cli_release_push_refuses_when_origin_is_ahead() {
    let p = repo();
    let remote = Proj::new();
    remote.git(&["init", "-q", "--bare"]);
    p.git(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
    // Pushed by another clone: this one has never fetched the commit.
    let other = Proj::new();
    let url = p.path().to_str().unwrap();
    other.git(&["clone", "-q", url, "."]);
    let commit = ["commit", "-q", "--allow-empty", "-m", "theirs"];
    let who = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
    other.git(&[&who[..], &["-c", "commit.gpgsign=false"], &commit].concat());
    other.git(&["push", "-q", remote.path().to_str().unwrap(), "main"]);
    let before = snapshot(&p);
    for dry in [&[][..], &["-n"]] {
        let out = beals(&[dry, &["semver", "release", "patch", url, "--push"]].concat());
        assert_eq!(out.status.code(), Some(2));
        assert!(stderr(&out).contains("git pull"), "{}", stderr(&out));
        assert_eq!(snapshot(&p), before);
    }
    assert_eq!(git_out(&remote, &["tag"]), "");
}

#[test]
fn failed_tag_removes_the_release_commit() {
    let p = repo();
    // A tag named `v0.1.1/x` makes `git tag v0.1.1` fail after the commit, but passes the
    // exact-name check beforehand.
    p.git(&["tag", "v0.1.1/x"]);
    let before = snapshot(&p);
    let err = format!("{:#}", release(p.path(), Part::Patch).unwrap_err());
    assert!(err.contains("git tag"), "{err}");
    assert_eq!(snapshot(&p), before);
}

#[test]
fn failed_commit_restores_the_tree() {
    let p = repo();
    refuse_commits(&p);
    let before = snapshot(&p);
    let err = format!("{:#}", release(p.path(), Part::Patch).unwrap_err());
    assert!(err.contains("git commit"), "{err}");
    assert_eq!(snapshot(&p), before);
}

/// hk's hooks are in git's config, where `core.hooksPath` does not reach them.
#[test]
fn no_hook_in_gits_config_stops_the_restoring() {
    let p = repo();
    refuse_commits(&p);
    p.git(&["config", "hook.hk.event", "post-checkout"]);
    p.git(&["config", "hook.hk.command", "test \"$HK\" = 0 || false"]);
    let before = snapshot(&p);
    let err = format!("{:#}", release(p.path(), Part::Patch).unwrap_err());
    assert!(
        err.contains("git commit") && !err.contains("restoring"),
        "{err}"
    );
    assert_eq!(snapshot(&p), before);
}

#[test]
fn failed_tag_removes_a_lockfile_release_created() {
    let p = repo();
    p.git(&["rm", "-q", "Cargo.lock"]);
    p.git(&["commit", "-q", "-m", "no lock"]);
    p.git(&["tag", "v0.1.1/x"]);
    let head = git_out(&p, &["rev-parse", "HEAD"]);
    release(p.path(), Part::Patch).unwrap_err();
    assert_eq!(git_out(&p, &["rev-parse", "HEAD"]), head);
    assert!(!p.path().join("Cargo.lock").exists());
    assert_eq!(git_out(&p, &["status", "--porcelain", "-uall"]), "");
}

#[test]
fn release_leaves_an_ignored_lockfile_out_of_the_commit() {
    let p = repo();
    p.write(".gitignore", "Cargo.lock\n");
    p.git(&["rm", "-q", "--cached", "Cargo.lock"]);
    p.commit();
    release(p.path(), Part::Patch).unwrap();
    let files = git_out(&p, &["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(files, "Cargo.toml\n");
}

fn check_tag(p: &Proj) -> Output {
    beals(&["semver", "check-tag", p.path().to_str().unwrap()])
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn check_tag_passes_when_the_newest_tag_is_the_manifest_version() {
    let p = repo();
    p.git(&["tag", "v0.1.0"]);
    let out = check_tag(&p);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stdout(&out), "v0.1.0\n");
}

#[test]
fn check_tag_fails_with_both_versions_on_drift() {
    let p = repo();
    p.git(&["tag", "v0.1.0"]);
    let bumped = p.read("Cargo.toml").replace("0.1.0", "0.1.1");
    p.write("Cargo.toml", &bumped);
    let out = check_tag(&p);
    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(
        err.starts_with("error:") && err.contains("0.1.1") && err.contains("v0.1.0"),
        "{err}"
    );
}

#[test]
fn check_tag_without_a_tag_says_so() {
    let p = repo();
    // Tags that are not releases do not count.
    p.git(&["tag", "nightly"]);
    p.git(&["tag", "v0.1.0-rc.1"]);
    let out = check_tag(&p);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("no vX.Y.Z tag"), "{}", stderr(&out));
}

#[test]
fn check_tag_orders_versions_by_number_not_text() {
    let p = repo();
    p.git(&["tag", "v0.1.9"]);
    p.git(&["tag", "v0.1.10"]);
    let bumped = p.read("Cargo.toml").replace("0.1.0", "0.1.10");
    p.write("Cargo.toml", &bumped);
    assert_eq!(check_tag(&p).status.code(), Some(0));
}

#[test]
fn check_tag_reads_tags_whatever_the_column_setting() {
    let p = repo();
    p.git(&["config", "column.ui", "always"]);
    p.git(&["tag", "v0.1.0"]);
    p.git(&["tag", "v0.0.9"]);
    assert_eq!(check_tag(&p).status.code(), Some(0));
}

#[test]
fn check_tag_ignores_tags_not_reachable_from_head() {
    let p = repo();
    p.git(&["tag", "v0.1.0"]);
    p.git(&["switch", "-q", "-c", "elsewhere"]);
    p.write("other.txt", "x");
    p.commit();
    p.git(&["tag", "v0.2.0"]);
    p.git(&["switch", "-q", "main"]);
    assert_eq!(check_tag(&p).status.code(), Some(0));
}

#[test]
fn check_tag_outside_a_repository_is_an_error_not_a_no() {
    let p = Proj::new();
    p.write("Cargo.toml", WORKSPACE);
    let out = check_tag(&p);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn cli_dry_run_set_changes_nothing() {
    let p = repo();
    let dir = p.path().to_str().unwrap();
    let before = snapshot(&p);
    let out = beals(&["semver", "set", "9.9.9", dir, "-n"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout(&out);
    assert!(
        text.contains("-version = \"0.1.0\"\n+version = \"9.9.9\"\n"),
        "{text}"
    );
    assert!(
        text.ends_with("would set the version to 9.9.9 (dry run, nothing changed)\n"),
        "{text}"
    );
    assert_eq!(snapshot(&p), before);

    // What the real one refuses, the dry run refuses.
    p.write("Cargo.toml", "[workspace]\n");
    let out = beals(&["semver", "set", "9.9.9", dir, "-n"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn cli_dry_run_release_does_not_push() {
    let p = repo();
    let remote = Proj::new();
    remote.git(&["init", "-q", "--bare"]);
    p.git(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
    let before = snapshot(&p);
    let dir = p.path().to_str().unwrap();
    let out = beals(&["-n", "semver", "release", "patch", dir, "--push"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = stdout(&out);
    assert!(
        text.ends_with("would release and push v0.1.1 (dry run, nothing changed)\n"),
        "{text}"
    );
    assert_eq!(snapshot(&p), before);
    assert_eq!(git_out(&remote, &["for-each-ref"]), "");
}

#[test]
fn dry_run_set_refuses_a_read_only_manifest() {
    let p = Proj::new();
    p.write("Cargo.toml", WORKSPACE);
    let file = p.path().join("Cargo.toml");
    let before = std::fs::metadata(&file).unwrap().permissions();
    let mut read_only = before.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&file, read_only).unwrap();
    let result = write_version(&DryRun::new(p.path()), p.path(), &v("0.2.0"));
    // Windows cannot delete a read-only file, so put it back for the cleanup.
    std::fs::set_permissions(&file, before).unwrap();
    let err = format!("{:#}", result.unwrap_err());
    assert!(err.contains("writing"), "{err}");
    // By its mode, as the real write does: root may open it.
    assert!(err.contains("is read-only"), "{err}");
    assert_eq!(p.read("Cargo.toml"), WORKSPACE);
}

#[test]
fn cli_review_without_a_terminal_does_not_set_or_release() {
    let p = repo();
    let remote = Proj::new();
    remote.git(&["init", "-q", "--bare"]);
    p.git(&["remote", "add", "origin", remote.path().to_str().unwrap()]);
    let before = snapshot(&p);
    let dir = p.path().to_str().unwrap();
    for args in [
        &["semver", "set", "9.9.9", dir, "--review"][..],
        &["semver", "release", "patch", dir, "--push", "--review"],
    ] {
        let out = beals(args);
        assert_eq!(out.status.code(), Some(2));
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("needs a terminal"), "{err}");
        assert_eq!(snapshot(&p), before);
    }
}

/// A pre-commit hook that says no.
fn refuse_commits(p: &Proj) {
    let hook = p.path().join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\necho hook says no >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn cli_dry_run_release_shows_the_lockfile_and_what_a_hook_says() {
    let p = repo();
    let dir = p.path().to_str().unwrap();
    let before = snapshot(&p);
    let out = beals(&["-n", "semver", "release", "patch", dir]);
    let text = stdout(&out);
    assert!(text.contains("+++ b/Cargo.lock\n"), "{text}");
    assert!(text.contains("would write Cargo.lock\n"), "{text}");
    assert_eq!(snapshot(&p), before);

    refuse_commits(&p);
    let out = beals(&["-n", "semver", "release", "patch", dir]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("hook says no"), "{}", stderr(&out));
    assert_eq!(snapshot(&p), before);
}

#[test]
fn rehearsal_finds_a_tag_that_cannot_be_made() {
    let p = repo();
    p.git(&["tag", "v0.1.1/x"]);
    let before = snapshot(&p);
    let err = format!("{:#}", rehearse(p.path(), Part::Patch).unwrap_err());
    assert!(err.contains("git tag v0.1.1"), "{err}");
    assert_eq!(snapshot(&p), before);
}

#[test]
fn rehearsal_leaves_an_ignored_lockfile_out() {
    let p = repo();
    p.write(".gitignore", "Cargo.lock\n");
    p.git(&["rm", "-q", "--cached", "Cargo.lock"]);
    p.commit();
    let before = snapshot(&p);
    let rehearsal = rehearse(p.path(), Part::Patch).unwrap();
    assert_eq!(rehearsal.files, ["Cargo.toml"]);
    assert_eq!(snapshot(&p), before);
}

#[test]
fn land_moves_main_to_the_rehearsed_commit() {
    let p = repo();
    let rehearsal = rehearse(p.path(), Part::Patch).unwrap();
    land(p.path(), &rehearsal).unwrap();
    assert_eq!(
        git_out(&p, &["log", "-2", "--format=%s"]),
        "chore(release): v0.1.1\ntest\n"
    );
    assert_eq!(
        git_out(&p, &["rev-parse", "v0.1.1"]),
        git_out(&p, &["rev-parse", "main"])
    );
    assert_eq!(
        git_out(&p, &["diff", "--no-color", "HEAD~1", "HEAD"]),
        rehearsal.diff
    );
    assert!(p.read("Cargo.lock").contains("version = \"0.1.1\""));
    assert_eq!(git_out(&p, &["status", "--porcelain", "-uall"]), "");
}

#[test]
fn land_refuses_a_project_that_moved_on() {
    let p = repo();
    let rehearsal = rehearse(p.path(), Part::Patch).unwrap();
    p.write("new.txt", "x");
    let err = format!("{:#}", land(p.path(), &rehearsal).unwrap_err());
    assert!(err.contains("uncommitted"), "{err}");
    p.commit();
    let before = snapshot(&p);
    let err = format!("{:#}", land(p.path(), &rehearsal).unwrap_err());
    assert!(err.contains("main moved"), "{err}");
    assert_eq!(snapshot(&p), before);
}
