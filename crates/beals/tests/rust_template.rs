use beals::template::builtin;

#[test]
fn renders_both_ways() {
    let templates = builtin().unwrap();
    let t = templates.iter().find(|t| t.name == "rust").unwrap();
    for (gui, license) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut vars = t.defaults.clone();
        vars.insert("gui".into(), gui.into());
        vars.insert("license".into(), license.into());
        vars.insert("holder".into(), "Test Holder".into());
        vars.insert("year".into(), 2026.into());
        let files = t.render(&vars).unwrap();

        for (path, text) in &files {
            if path.ends_with(".toml") {
                text.parse::<toml::Table>()
                    .unwrap_or_else(|e| panic!("{path}: {e}"));
            }
        }
        serde_json::from_str::<serde_json::Value>(&files[".claude/settings.json"]).unwrap();
        let all: String = files.values().map(|s| s.to_lowercase()).collect();
        assert_eq!(all.contains("cmake"), gui);
        assert_eq!(all.contains("gpui-kit"), gui);
        assert_eq!(files.contains_key("LICENSE"), license);
        assert_eq!(files["Cargo.toml"].contains(r#"license = "MIT""#), license);
        for path in ["mise.toml", ".cargo/config.toml"] {
            assert!(
                files[path].contains(r#"SCCACHE_CLIENT_SIDE = "1""#),
                "{path}"
            );
        }
    }
}
