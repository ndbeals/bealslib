//! The `hk` template and those with hook files for it.

use std::collections::BTreeMap;
use std::process::{Command, Output};

use beals::engine::Engine;
use beals::lock::{LOCK_PATH, Lock};
use beals::template::builtin;

mod common;
use common::Proj;

/// No built-in template writes what another claims, whatever the project has.
#[test]
fn all_templates_go_together() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
    let set = [
        "project_name=demo",
        "gui=true",
        "holder=T",
        "windows_cross=true",
        "product_name=Demo",
        "main=demo",
        "programs=demo",
        "data_folder=demo",
    ];
    let set = set.map(str::to_owned);
    let p = Proj::new();
    let plan = engine.plan_apply(p.path(), &names.join(","), &set).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
}

/// hk would refuse two files with one step, and beals two files with one name.
#[test]
fn hook_files_and_steps_have_names_of_their_own() {
    let templates = builtin().unwrap();
    let loader = &templates.iter().find(|t| t.name == "hk").unwrap().files["hk.pkl"];
    let names = loader.split_once("git_hooks = Set(").unwrap().1;
    let git_hooks: Vec<&str> = names
        .split_once(')')
        .unwrap()
        .0
        .split('"')
        .skip(1)
        .step_by(2)
        .collect();
    assert_eq!(git_hooks.len(), 9);

    let mut from: BTreeMap<String, &str> = BTreeMap::new();
    for t in &templates {
        for (path, text) in &t.files {
            let Some(file) = path.strip_prefix(".config/hk/") else {
                continue;
            };
            assert!(
                t.needs.contains(&"hk".to_owned()),
                "{} does not need hk",
                t.name
            );
            let steps: Vec<String> = git_hooks
                .iter()
                .filter_map(|hook| {
                    let step = text.split_once(&format!("\"{hook}\", Map(\""))?.1;
                    Some(format!("{hook} {}", step.split_once('"')?.0))
                })
                .collect();
            assert!(!steps.is_empty(), "{path}: no hook found");
            for name in steps.into_iter().chain([file.to_owned()]) {
                if let Some(other) = from.insert(name.clone(), &t.name) {
                    panic!("{other} and {} both have {name}", t.name);
                }
            }
        }
    }
}

fn beals(p: &Proj, args: &[&str]) -> Output {
    Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
        .args(args)
        .current_dir(p.path())
        .output()
        .unwrap()
}

#[test]
fn an_update_that_adds_a_template_wants_a_yes() {
    let p = Proj::new();
    p.git_init();
    assert!(beals(&p, &["apply", "path-guard"]).status.success());
    // As a project from before the hk template.
    let mut lock = Lock::load(p.path()).unwrap().unwrap();
    lock.templates.remove("hk").unwrap();
    let old = lock.to_toml().unwrap();
    p.write(LOCK_PATH, &old);
    p.commit();

    let out = beals(&p, &["update"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(
        err.contains("the hk template too, needed by path-guard"),
        "{err}"
    );
    assert!(err.contains("--yes"), "{err}");
    assert_eq!(p.read(LOCK_PATH), old);

    // Neither of these writes, so neither asks.
    assert!(beals(&p, &["diff"]).status.success());
    assert!(beals(&p, &["update", "--dry-run"]).status.success());
    assert_eq!(p.read(LOCK_PATH), old);

    assert!(beals(&p, &["update", "--yes"]).status.success());
    let lock = Lock::load(p.path()).unwrap().unwrap();
    assert!(lock.templates.contains_key("hk"));
}
