mod common;

use std::collections::BTreeMap;

use beals::engine::Engine;
use beals::template::{Template, builtin};
use common::Proj;

const WXS: &str = "packaging/windows/main.wxs";

fn msi() -> Template {
    let templates = builtin().unwrap();
    templates.into_iter().find(|t| t.name == "msi").unwrap()
}

fn vars(t: &Template, more: &str) -> toml::Table {
    let mut vars = common::value_defaults(t);
    vars.insert("project_name".into(), "my-app".into());
    vars.insert("product_name".into(), "My App".into());
    vars.insert("main".into(), "my-app-gui".into());
    vars.extend(more.parse::<toml::Table>().unwrap());
    vars
}

fn render(more: &str) -> BTreeMap<String, String> {
    let t = msi();
    t.render(&vars(&t, more)).unwrap()
}

#[test]
fn every_program_is_built_packed_and_stopped() {
    let files = render(
        r#"
        other_programs = ["my-tray", "myd"]
        stop_command = "my.exe daemon stop"
        autostart = "my app"
        "#,
    );
    let mise: toml::Table = files["mise.toml"].parse().unwrap();
    assert_eq!(
        mise["tasks"]["dist"]["run"].as_str().unwrap(),
        "cargo build --release --locked --bin my-app-gui --bin my-tray --bin myd"
    );
    let cargo: toml::Table = files["crates/my-app-gui/Cargo.toml"].parse().unwrap();
    let packager = &cargo["package"]["metadata"]["packager"];
    let binaries: Vec<_> = packager["binaries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| (b["path"].as_str().unwrap(), b.get("main").is_some()))
        .collect();
    assert_eq!(
        binaries,
        [("my-app-gui", true), ("my-tray", false), ("myd", false)]
    );
    let wxs = &files[WXS];
    // The tray is ended before the daemon that it restarts.
    let kill = "/F /IM my-tray.exe /IM myd.exe /IM my-app-gui.exe\"";
    assert_eq!(wxs.matches(kill).count(), 2);
    for part in [
        "Value=\"&quot;[INSTALLDIR]my.exe&quot; daemon stop\"",
        "-TaskName 'my app', 'my app-S-1-*'",
        "-Name 'my app', 'my app-S-1-*'",
        // Packager fills these in.
        "UpgradeCode=\"{{upgrade_code}}\"",
        "{{#each binaries as |bin| ~}}",
    ] {
        assert!(wxs.contains(part), "{part}");
    }
}

#[test]
fn an_app_with_one_program_needs_no_more_than_names() {
    let files = render("");
    let wxs = &files[WXS];
    assert!(wxs.contains("/F /IM my-app-gui.exe\""));
    for action in ["StopApp", "RemoveTasks", "RemoveRunValue"] {
        assert!(!wxs.contains(action), "{action}");
    }
}

#[test]
fn what_would_break_the_installer_is_refused() {
    let t = msi();
    let wrong = |more: &str| {
        beals::vars::problems(&t.vars, &vars(&t, more), std::path::Path::new("."))
            .unwrap()
            .len()
    };
    assert_eq!(wrong("stop_command = 'my.exe daemon stop'"), 0);
    for bad in [
        "stop_command = 'my daemon stop'",
        "stop_command = 'my.exe \"x\"'",
        "autostart = \"it's\"",
        "autostart = '*'",
        "product_name = 'A & B'",
        "main = 'my.exe'",
        "other_programs = ['a b']",
    ] {
        assert_eq!(wrong(bad), 1, "{bad}");
    }
}

#[test]
fn applies_to_a_crate_that_is_there_and_stays_up_to_date() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.git_init();
    let manifest = "[package]\nname = \"my-app-gui\"\n\n[dependencies]\n";
    p.write("crates/my-app-gui/Cargo.toml", manifest);
    p.commit();
    let set = [
        "project_name=my-app",
        "product_name=My App",
        "main=my-app-gui",
    ]
    .map(String::from);
    for (name, set) in [("rust", &[][..]), ("msi", &set)] {
        let plan = engine.plan_apply(p.path(), name, set).unwrap();
        assert!(plan.conflicts.is_empty(), "{name}: {:?}", plan.conflicts);
        p.put(&plan);
        p.commit();
    }
    let cargo: toml::Table = p.read("crates/my-app-gui/Cargo.toml").parse().unwrap();
    assert_eq!(cargo["package"]["name"].as_str(), Some("my-app-gui"));
    assert!(cargo["package"]["metadata"].get("packager").is_some());
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes.keys());
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
}
