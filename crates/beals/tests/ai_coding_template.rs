mod common;

use std::collections::BTreeSet;

use beals::engine::Engine;
use beals::template::builtin;
use common::Proj;
use serde_json::Value;

fn tags(settings: &Value, event: &str) -> BTreeSet<String> {
    settings["hooks"][event]
        .as_array()
        .unwrap_or_else(|| panic!("no {event} hooks"))
        .iter()
        .map(|g| {
            g["_tag"]
                .as_str()
                .expect("every group is tagged")
                .to_owned()
        })
        .collect()
}

#[test]
fn renders_valid_files() {
    let templates = builtin().unwrap();
    let t = templates.iter().find(|t| t.name == "ai-coding").unwrap();
    let files = t.render(&common::value_defaults(t)).unwrap();
    for path in [
        "CLAUDE.md",
        ".gitignore",
        "mise.toml",
        ".claude/settings.json",
        ".claude/rules/git.md",
        ".claude/rules/worktrees-and-docs.md",
        ".claude/rules/agent-safety.md",
        ".claude/rules/graphify.md",
    ] {
        assert!(files.contains_key(path), "{path}");
    }
    files["mise.toml"].parse::<toml::Table>().unwrap();
    let settings: Value = serde_json::from_str(&files[".claude/settings.json"]).unwrap();
    assert_eq!(settings["env"]["MCP_TOOL_TIMEOUT"], "900000");
    assert_eq!(settings["worktree"]["baseRef"], "head");
    // The rust template owns none of the AI files any more.
    let rust = templates.iter().find(|t| t.name == "rust").unwrap();
    let mut vars = common::value_defaults(rust);
    vars.insert("holder".into(), "Test".into());
    vars.insert("license".into(), false.into());
    vars.insert("edition".into(), "2024".into());
    let rust_files = rust.render(&vars).unwrap();
    for path in [
        "CLAUDE.md",
        ".claude/rules/git.md",
        ".claude/rules/graphify.md",
    ] {
        assert!(!rust_files.contains_key(path), "{path}");
    }
    assert!(!rust_files["mise.toml"].contains("graphify"));
    assert!(!rust_files[".gitignore"].contains("graphify"));
}

#[test]
fn rust_and_ai_coding_share_settings_gitignore_and_mise_in_either_order() {
    for order in [["rust", "ai-coding"], ["ai-coding", "rust"]] {
        let templates = builtin().unwrap();
        let engine = Engine {
            templates: &templates,
            version: env!("CARGO_PKG_VERSION"),
        };
        let p = Proj::new();
        let set = vec!["holder=Test".to_owned()];
        p.put(
            &engine
                .plan_apply(
                    p.path(),
                    order[0],
                    if order[0] == "rust" { &set } else { &[] },
                )
                .unwrap(),
        );
        p.git_init();
        p.commit();
        let plan = engine
            .plan_apply(
                p.path(),
                order[1],
                if order[1] == "rust" { &set } else { &[] },
            )
            .unwrap();
        assert!(plan.notes.is_empty(), "{order:?}: {:?}", plan.notes);
        p.put(&plan);
        p.commit();

        let settings: Value = serde_json::from_str(&p.read(".claude/settings.json")).unwrap();
        assert_eq!(settings["env"]["MCP_TOOL_TIMEOUT"], "900000");
        assert_eq!(
            tags(&settings, "PreToolUse"),
            [
                "ai-coding/graphify-read",
                "ai-coding/graphify-search",
                "rust/mise-path-pwsh"
            ]
            .map(String::from)
            .into()
        );
        assert_eq!(
            tags(&settings, "SessionStart"),
            ["ai-coding/graphify-compact", "rust/mise-env"]
                .map(String::from)
                .into()
        );
        assert!(settings["hooks"]["CwdChanged"].is_array());

        let mise: toml::Table = p.read("mise.toml").parse().unwrap();
        assert!(
            mise["tools"]
                .as_table()
                .unwrap()
                .contains_key("pipx:graphifyy")
        );
        assert!(mise["tools"].as_table().unwrap().contains_key("sccache"));
        assert!(mise["tasks"].as_table().unwrap().contains_key("graph"));
        assert!(mise["tasks"].as_table().unwrap().contains_key("build"));

        let ignore = p.read(".gitignore");
        assert!(
            ignore.contains("/graphify-out/") && ignore.contains("\ntarget\n"),
            "{ignore}"
        );

        // Nothing left to do on a repeat update.
        let plan = engine.plan_update(p.path(), None).unwrap();
        assert!(
            plan.writes.is_empty(),
            "{order:?}: {:?}",
            plan.writes.keys()
        );
        assert!(plan.notes.is_empty(), "{order:?}: {:?}", plan.notes);
    }
}
