mod common;

use std::collections::BTreeMap;

use beals::engine::Engine;
use beals::template::builtin;
use common::Proj;

const WORKFLOW: &str = ".github/workflows/release.yml";

fn render(more: &str) -> BTreeMap<String, String> {
    let templates = builtin().unwrap();
    let t = templates.iter().find(|t| t.name == "release").unwrap();
    let mut vars = common::value_defaults(t);
    vars.insert("project_name".into(), "my-app".into());
    vars.extend(more.parse::<toml::Table>().unwrap());
    if vars["windows"].as_bool() == Some(true) {
        vars.entry("msi").or_insert(false.into());
    }
    t.render(&vars).unwrap()
}

fn workflow(more: &str) -> String {
    render(&format!("programs = ['my-app', 'myd']\n{more}"))
        .remove(WORKFLOW)
        .unwrap()
}

#[test]
fn each_choice_adds_its_steps() {
    let build = "run: cargo build --release --locked --target \"$TARGET\" --bin my-app --bin myd\n";
    let installer = "mise run package:msi\n";
    let (windows, linux) = (
        "target: x86_64-pc-windows-msvc }",
        "target: x86_64-unknown-linux-musl }",
    );
    for (more, has, lacks) in [
        (
            "",
            &[build, windows, "+crt-static"][..],
            &[installer, linux, "MISE_TASK_RUN_AUTO_INSTALL"][..],
        ),
        (
            "windows = false\nlinux = true",
            &[build, linux],
            &[installer, windows, "crt-static"],
        ),
        // Packager's task builds the programs.
        (
            "msi = true",
            &[
                installer,
                "'cargo:cargo-packager'",
                "cp dist/*.msi",
                "+crt-static",
            ],
            &[build, linux],
        ),
        (
            "msi = true\nlinux = true\ntools = ['cmake']",
            &[build, installer, windows, linux, "\"rust sccache cmake ${{"],
            &["if: runner.os == 'Windows'\n        with:"],
        ),
    ] {
        let text = workflow(more);
        for part in has {
            assert!(text.contains(part), "{more}: no {part:?} in\n{text}");
        }
        for part in lacks {
            assert!(!text.contains(part), "{more}: {part:?} in\n{text}");
        }
    }
    let none = render("programs = ['a']\nwindows = false");
    assert!(!none.contains_key(WORKFLOW));
}

/// What runs the project's and its dependencies' code gets no token that can write, and no job starts without the
/// checks.
#[test]
fn only_the_last_job_may_write() {
    let text = workflow("msi = true\nlinux = true");
    let (before, release) = text.split_once("\n  release:\n").unwrap();
    assert!(before.contains("\npermissions: {}\n"));
    assert!(!before.contains(": write"), "{before}");
    assert!(release.contains("needs: [check, build]"));
    assert!(!release.contains("cargo") && !release.contains("mise run"));
    for line in text.lines().filter(|l| l.contains("uses:")) {
        let (_, pin) = line.split_once('@').unwrap();
        let commit = pin.split(' ').next().unwrap();
        assert!(
            commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
            "{line}"
        );
    }
}

/// This repo's release.yml has the same checks, so a fix to one belongs in both.
#[test]
fn checks_a_tag_as_this_repo_does() {
    let checks = |text: &str| {
        let (_, rest) = text
            .split_once("      - name: The tag is the version in Cargo.toml\n")
            .unwrap();
        rest.split_once("\n\n  ").unwrap().0.to_owned()
    };
    let ours = checks(&workflow(""));
    assert!(ours.contains("Test was cancelled on"), "{ours}");
    let repo = include_str!("../../../.github/workflows/release.yml").replace("\r\n", "\n");
    assert_eq!(ours, checks(&repo));
}

/// This repo's releases get their notes the way the template's do.
#[test]
fn writes_notes_as_this_repo_does() {
    let ours = render("programs = ['a']").remove("cliff.toml").unwrap();
    let repo = include_str!("../../../cliff.toml").replace("\r\n", "\n");
    assert_eq!(ours, repo);
}

#[test]
fn the_installer_is_on_with_the_msi_template() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.git_init();
    p.write(
        "crates/my-app/Cargo.toml",
        "[package]\nname = \"my-app\"\n\n[dependencies]\n",
    );
    p.commit();
    let msi = ["project_name=my-app", "product_name=My App", "main=my-app"].map(String::from);
    let release = ["programs=my-app".to_owned()];
    for (name, set) in [("rust", &[][..]), ("msi", &msi), ("release", &release)] {
        let plan = engine.plan_apply(p.path(), name, set).unwrap();
        assert!(plan.conflicts.is_empty(), "{name}: {:?}", plan.conflicts);
        p.put(&plan);
        p.commit();
    }
    assert!(p.read(WORKFLOW).contains("mise run package:msi"));
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes.keys());
}
