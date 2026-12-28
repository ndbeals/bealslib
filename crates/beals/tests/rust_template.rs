mod common;

use beals::engine::{AllDecisions, Engine, Plan};
use beals::lock::{LOCK_PATH, Lock};
use beals::template::{Template, builtin};
use common::Proj;

const PIN: &str = "\"github:ndbeals/bealslib\" = ";

fn engine<'a>(templates: &'a [Template], version: &'a str) -> Engine<'a> {
    Engine { templates, version }
}

/// The beals version that the project's `mise.toml` pins.
fn pin(p: &Proj) -> String {
    let mise: toml::Table = p.read("mise.toml").parse().unwrap();
    let pin = &mise["tools"]["github:ndbeals/bealslib"];
    assert_eq!(pin["minimum_release_age"].as_str(), Some("0s"));
    pin["version"].as_str().unwrap().to_owned()
}

/// The pin's line as the template writes it.
fn table(version: &str) -> String {
    format!("{PIN}{{ version = \"{version}\", minimum_release_age = \"0s\" }}")
}

fn put(p: &Proj, plan: &Plan) {
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    p.put(plan);
}

/// The values the lock has for the rust template.
fn locked(p: &Proj) -> toml::Table {
    let lock = Lock::load(p.path()).unwrap().unwrap();
    lock.templates["rust"].vars.clone()
}

// An older one, first on the PATH in the project, would refuse the lock.
#[test]
fn pins_the_beals_that_writes_the_lock() {
    let templates = builtin().unwrap();
    let p = Proj::new();
    p.git_init();
    let version = env!("CARGO_PKG_VERSION");
    put(
        &p,
        &engine(&templates, version)
            .plan_apply(p.path(), "rust", &[])
            .unwrap(),
    );
    let lock = Lock::load(p.path()).unwrap().unwrap();
    assert_eq!(pin(&p), lock.templates["rust"].beals);
}

#[test]
fn an_update_moves_the_pin_also_one_edited_by_hand() {
    let templates = builtin().unwrap();
    for (by_hand, after) in [
        ("0.3.0", "0.3.5"),
        ("0.3.4", "0.3.5"),
        ("0.2.0", "0.3.5"),
        ("0.4.0", "0.4.0"),
    ] {
        let p = Proj::new();
        p.git_init();
        put(
            &p,
            &engine(&templates, "0.3.0")
                .plan_apply(p.path(), "rust", &[])
                .unwrap(),
        );
        let edited = p
            .read("mise.toml")
            .replace(&table(&pin(&p)), &format!("{} # mine", table(by_hand)));
        p.write("mise.toml", &edited);
        p.commit();
        let plan = engine(&templates, "0.3.5")
            .plan_update(p.path(), None)
            .unwrap();
        p.put(&plan);
        assert_eq!(pin(&p), after, "{by_hand}");
        assert!(p.read("mise.toml").contains(" # mine\n"), "{by_hand}");
        // Only a pin newer than this beals is the project's to settle.
        assert_eq!(plan.conflicts.is_empty(), after == "0.3.5", "{by_hand}");
    }
}

// Up to v0.3.6 the pin was only a version.
#[test]
fn an_update_gives_an_old_pin_the_new_form() {
    let templates = builtin().unwrap();
    for by_hand in ["0.3.0", "0.3.4", "0.3.7"] {
        let p = Proj::new();
        p.git_init();
        put(
            &p,
            &engine(&templates, "0.3.0")
                .plan_apply(p.path(), "rust", &[])
                .unwrap(),
        );
        for (path, version) in [("mise.toml", by_hand), (LOCK_PATH, "0.3.0")] {
            let text = p.read(path);
            let old = text.replace(&table("0.3.0"), &format!("{PIN}\"{version}\""));
            assert_ne!(text, old, "{path}");
            p.write(path, &old);
        }
        p.commit();
        put(
            &p,
            &engine(&templates, "0.3.7")
                .plan_update(p.path(), None)
                .unwrap(),
        );
        assert_eq!(pin(&p), "0.3.7", "{by_hand}");
    }
}

// Any template's entry in the lock stops an older beals.
#[test]
fn applying_or_updating_another_template_moves_the_pin() {
    let templates = builtin().unwrap();
    let p = Proj::new();
    p.git_init();
    p.write("mise.toml", &format!("[tools]\r\n{PIN}\"0.3.0\"\r\n"));
    p.commit();
    put(
        &p,
        &engine(&templates, "0.3.4")
            .plan_apply(p.path(), "rust", &[])
            .unwrap(),
    );
    assert_eq!(pin(&p), "0.3.4");
    p.commit();
    put(
        &p,
        &engine(&templates, "0.3.5")
            .plan_apply(p.path(), "path-guard", &[])
            .unwrap(),
    );
    assert_eq!(pin(&p), "0.3.5");
    p.commit();
    let newer = engine(&templates, "0.3.6");
    let plan = newer.plan_update(p.path(), Some("path-guard")).unwrap();
    // What it changes can be written: the file was seen before it was planned.
    assert!(plan.seen["mise.toml"].is_some());
    put(&p, &plan);
    assert_eq!(pin(&p), "0.3.6");
    assert!(
        p.read("mise.toml")
            .contains(&format!("{}\r\n", table("0.3.6")))
    );
    p.commit();
    // The rust template's own update still merges cleanly afterwards.
    put(
        &p,
        &engine(&templates, "0.3.7")
            .plan_update(p.path(), None)
            .unwrap(),
    );
    assert_eq!(pin(&p), "0.3.7");
}

// The lock is committed, and `holder` starts as git's user name.
#[test]
fn the_lock_has_the_holder_only_with_a_license() {
    let templates = builtin().unwrap();
    let e = engine(&templates, "0.3.5");
    let p = Proj::new();
    p.git_init();
    p.write("Cargo.toml", "[workspace]\n");
    p.commit();
    put(&p, &e.plan_apply(p.path(), "rust", &[]).unwrap());
    assert_eq!(locked(&p)["license"], false.into());
    assert!(!locked(&p).contains_key("holder"), "{:?}", locked(&p));

    // A lock from before this loses it on the next update.
    let old = p.read(LOCK_PATH).replace(
        "license = false\n",
        "holder = \"Old Name\"\nlicense = false\n",
    );
    p.write(LOCK_PATH, &old);
    assert_eq!(locked(&p)["holder"], "Old Name".into());
    p.commit();
    put(&p, &e.plan_update(p.path(), None).unwrap());
    assert!(!locked(&p).contains_key("holder"), "{:?}", locked(&p));
    p.commit();

    // Turned on later, it gets its starting value again.
    let set = toml::Table::from_iter([("license".to_owned(), true.into())]);
    let plan = e.plan_update_with(p.path(), None, &set, &AllDecisions::new());
    put(&p, &plan.unwrap());
    assert_eq!(locked(&p)["holder"], "Test".into());
    assert!(p.read("LICENSE").contains("Test"));
}

#[test]
fn renders_both_ways() {
    let templates = builtin().unwrap();
    let t = templates.iter().find(|t| t.name == "rust").unwrap();
    for (gui, license) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut vars = common::value_defaults(t);
        vars.insert("gui".into(), gui.into());
        vars.insert("license".into(), license.into());
        vars.insert("holder".into(), "Test Holder".into());
        vars.insert("edition".into(), "2021".into());
        let files = t.render(&vars).unwrap();

        for (path, text) in &files {
            if std::path::Path::new(path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
            {
                text.parse::<toml::Table>()
                    .unwrap_or_else(|e| panic!("{path}: {e}"));
            }
        }
        serde_json::from_str::<serde_json::Value>(&files[".claude/settings.json"]).unwrap();
        let settings: serde_json::Value =
            serde_json::from_str(&files[".claude/settings.json"]).unwrap();
        let pwsh = settings["hooks"]["PreToolUse"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["matcher"] == "PowerShell")
            .unwrap();
        // Through mise, whose tools are often not on a hook's PATH.
        assert_eq!(
            pwsh["hooks"][0]["command"],
            r#"mise -C "$CLAUDE_PROJECT_DIR" exec -- beals hooks ai run mise-path-pwsh"#
        );
        let all: String = files.values().map(|s| s.to_lowercase()).collect();
        assert_eq!(all.contains("cmake"), gui);
        assert_eq!(all.contains("gpui-kit"), gui);
        assert_eq!(files.contains_key("LICENSE"), license);
        // `cargo new --lib crates/x` starts a nested repository when crates/ doesn't exist yet.
        assert!(files.contains_key("crates/.gitkeep"));
        // The unsafe-review skill ships with the language it reviews.
        let skill = &files[".claude/skills/rust-unsafe-review/SKILL.md"];
        assert!(
            skill.starts_with("---\nname: rust-unsafe-review\n"),
            "{skill}"
        );
        let lints = |text: &str| text.parse::<toml::Table>().unwrap()["workspace"]["lints"].clone();
        assert_eq!(
            lints(&files["Cargo.toml"]),
            lints(include_str!("../../../Cargo.toml"))
        );
        assert!(files["Cargo.toml"].contains(r#"edition = "2021""#));
        assert!(
            !files
                .get("LICENSE")
                .is_some_and(|l| l.contains("Copyright (c) 2"))
        );
        assert_eq!(files["Cargo.toml"].contains(r#"license = "MIT""#), license);
        for path in ["mise.toml", ".cargo/config.toml"] {
            assert!(
                files[path].contains(r#"SCCACHE_CLIENT_SIDE = "1""#),
                "{path}"
            );
        }
    }
}

// mise evaluates its own expressions, so ours must leave them alone.
#[test]
fn mise_picks_the_compiler_cache() {
    let templates = builtin().unwrap();
    let p = Proj::new();
    p.git_init();
    put(
        &p,
        &engine(&templates, env!("CARGO_PKG_VERSION"))
            .plan_apply(p.path(), "rust", &[])
            .unwrap(),
    );
    let mise: toml::Table = p.read("mise.toml").parse().unwrap();
    for tool in ["mr-boxington", "sccache"] {
        assert!(mise["tools"][tool].is_str(), "{tool}");
    }
    assert_eq!(
        mise["env"]["RUSTC_WRAPPER"].as_str(),
        Some("{% if env.CI is defined %}sccache{% endif %}")
    );
    let cargo = &mise["wrappers"]["cargo"];
    assert_eq!(
        cargo["command"].as_str(),
        Some("{% if env.CI is defined %}cargo{% else %}mbx{% endif %}")
    );
    assert_eq!(cargo["env"]["MBX_CARGO_SHIM_MODE"].as_str(), Some("1"));
}

#[test]
fn listed_crates_build() {
    let p = common::Proj::new();
    let templates = builtin().unwrap();
    let engine = beals::engine::Engine {
        templates: &templates,
        version: "0.1.0",
    };
    let set = [
        "project_name=app",
        "holder=Test",
        "license=true",
        "programs=app,cli",
        "libraries=core,app",
    ];
    let plan = engine
        .plan_apply(p.path(), "rust", &set.map(str::to_owned))
        .unwrap();
    let crates: Vec<&str> = plan
        .writes
        .keys()
        .filter_map(|path| path.strip_prefix("crates/"))
        .collect();
    assert_eq!(
        crates,
        [
            "app-cli/Cargo.toml",
            "app-cli/src/main.rs",
            "app-core/Cargo.toml",
            "app-core/src/lib.rs",
            "app/Cargo.toml",
            "app/src/lib.rs",
            "app/src/main.rs",
        ]
    );
    p.put(&plan);
    // The template's compile cache need not be installed here.
    let out = std::process::Command::new(env!("CARGO"))
        .args(["check", "--workspace", "--offline"])
        .env("RUSTC_WRAPPER", "")
        .env("CARGO_TARGET_DIR", p.path().join("target"))
        .current_dir(p.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && !err.contains("warning"), "{err}");
}

/// Each app has its own paths there.
#[test]
fn a_gui_project_owns_its_icon_task() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.git_init();
    let set = ["project_name=my-app", "gui=true"].map(String::from);
    p.put(&engine.plan_apply(p.path(), "rust", &set).unwrap());
    p.commit();
    let mise = p.read("mise.toml");
    assert!(mise.contains("magick") && mise.contains("assets/app-icon.svg"));
    p.write("mise.toml", &mise.replace("assets/app-icon", "gui/icon"));
    p.commit();
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes.keys());
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
}
