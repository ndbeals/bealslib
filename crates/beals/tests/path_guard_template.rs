mod common;

use std::process::Command;

use beals::engine::Engine;
use beals::template::builtin;
use common::Proj;

/// This repo uses the path guard it ships: the template's scripts and this repo's `.githooks` must
/// not drift apart. `allow-paths` is left out, because each project lists its own files there.
#[test]
fn renders_the_scripts_this_repo_uses() {
    let templates = builtin().unwrap();
    let t = templates.iter().find(|t| t.name == "path-guard").unwrap();
    let files = t.render(&common::value_defaults(t)).unwrap();
    for (path, repo) in [
        (
            ".githooks/allowed-emails",
            include_str!("../../../.githooks/allowed-emails"),
        ),
        (
            ".githooks/check-paths.awk",
            include_str!("../../../.githooks/check-paths.awk"),
        ),
        (
            ".githooks/check-paths.sh",
            include_str!("../../../.githooks/check-paths.sh"),
        ),
        (
            ".githooks/pre-commit",
            include_str!("../../../.githooks/pre-commit"),
        ),
        (
            ".githooks/pre-push",
            include_str!("../../../.githooks/pre-push"),
        ),
        (
            ".githooks/test.sh",
            include_str!("../../../.githooks/test.sh"),
        ),
    ] {
        assert_eq!(files[path], repo.replace("\r\n", "\n"), "{path}");
    }
    // The workflow is wrapped in raw tags so GitHub's `${{ }}` survives rendering.
    assert!(files[".github/workflows/path-guard.yml"].contains("${{ github.sha }}"));
    files["mise.toml"].parse::<toml::Table>().unwrap();
    // A checkout on Windows must not give the scripts CRLF line ends.
    assert!(files[".gitattributes"].contains(".githooks/** text eol=lf"));
}

#[test]
fn applies_cleanly_and_stays_up_to_date() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    let plan = engine.plan_apply(p.path(), "path-guard", &[]).unwrap();
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    assert!(plan.writes.contains_key(".githooks/check-paths.sh"));
    p.put(&plan);
    p.git_init();
    // The project's own guard, started by git so that its sh is the one that runs (on Windows,
    // that is Git's own shell).
    let noreply = "1+test@users.noreply.github.com";
    let guard = || {
        Command::new("git")
            .args([
                "-c",
                "alias.guard=!sh .githooks/check-paths.sh staged",
                "guard",
            ])
            .current_dir(p.path())
            .env("CI", "1")
            .env("GIT_AUTHOR_EMAIL", noreply)
            .env("GIT_COMMITTER_EMAIL", noreply)
            .output()
            .unwrap()
    };
    // Its own files, the lock included (it holds a copy of test.sh), pass.
    p.git(&["add", "-A"]);
    let out = guard();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The check can fail: a file with a drive path (built from pieces) is named and refused.
    p.write("leak.md", &format!("see {}:/Home/x\n", "H"));
    p.git(&["add", "leak.md"]);
    let out = guard();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("leak.md"));
    p.git(&["rm", "-q", "-f", "leak.md"]);
    p.commit();
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes.keys());
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
}
