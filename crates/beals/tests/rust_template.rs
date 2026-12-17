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
        // The file has no execute bit outside Windows, so the hook runs it through sh, which is
        // dash on Debian and Ubuntu: the script must stay POSIX.
        assert!(
            pwsh["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .starts_with("sh ")
        );
        assert_eq!(
            files[".claude/hooks/mise-path-pwsh.sh"],
            include_str!("../../../templates/rust/files/.claude/hooks/mise-path-pwsh.sh.jinja")
                .replace("{% raw %}\n", "")
                .replace("{% endraw %}\n", "")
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
