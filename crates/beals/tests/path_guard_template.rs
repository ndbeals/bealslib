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
    // The project's own files, its lock included (it holds a copy of test.sh), pass its own guard.
    p.git(&["add", "-A"]);
    p.git(&["config", "user.email", "1+test@users.noreply.github.com"]);
    let guard = Command::new("bash")
        .args([".githooks/check-paths.sh", "staged"])
        .current_dir(p.path())
        .env("CI", "1")
        .output()
        .unwrap();
    assert!(
        guard.status.success(),
        "{}",
        String::from_utf8_lossy(&guard.stderr)
    );
    p.commit();
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes.keys());
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
}
