mod common;

use beals::template::builtin;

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
        assert!(files["mise.toml"].contains("\"github:ndbeals/bealslib\" = "));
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
