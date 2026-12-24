mod common;

use std::collections::BTreeSet;
use std::io::Write as _;
use std::process::{Command, Stdio};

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
        ".claude/rules/plugins.md",
        ".claude/rules/testing.md",
        "scripts/install-ai-plugins.sh",
    ] {
        assert!(files.contains_key(path), "{path}");
    }
    files["mise.toml"].parse::<toml::Table>().unwrap();
    let settings: Value = serde_json::from_str(&files[".claude/settings.json"]).unwrap();
    assert_eq!(settings["env"]["MCP_TOOL_TIMEOUT"], "900000");
    assert_eq!(settings["worktree"]["baseRef"], "head");
    let plugins = settings["enabledPlugins"].as_object().unwrap();
    assert_eq!(plugins.len(), 5);
    assert!(plugins.values().all(|v| v == true));
    // Every plugin's marketplace is either declared here or is the built-in directory.
    let markets = settings["extraKnownMarketplaces"].as_object().unwrap();
    for name in plugins.keys() {
        let market = name.split_once('@').unwrap().1;
        assert!(
            market == "anthropic-plugin-directory" || markets.contains_key(market),
            "{name}"
        );
        assert!(files[".claude/rules/plugins.md"].contains(name.split('@').next().unwrap()));
        assert!(
            files["scripts/install-ai-plugins.sh"].contains(name.as_str()),
            "{name}"
        );
    }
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
        assert_eq!(settings["enabledPlugins"].as_object().unwrap().len(), 5);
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
        // Moving into a folder must not trust it: its mise.toml can run code.
        let moved = &settings["hooks"]["CwdChanged"][0]["hooks"][0]["command"];
        assert!(!moved.as_str().unwrap().contains("mise trust"), "{moved}");
        // It also runs after a compaction, maybe in such a folder: it names the project.
        let start = settings["hooks"]["SessionStart"].as_array().unwrap();
        let start = start.iter().find(|h| h["_tag"] == "rust/mise-env").unwrap();
        let start = start["hooks"][0]["command"].as_str().unwrap();
        assert!(
            start.contains(r#"mise -C "$CLAUDE_PROJECT_DIR" trust"#),
            "{start}"
        );

        // Claude Code runs hooks with /bin/sh, which is dash on Debian and Ubuntu: no bash-only
        // printf %q there.
        for (event, groups) in settings["hooks"].as_object().unwrap() {
            for group in groups.as_array().unwrap() {
                for hook in group["hooks"].as_array().unwrap() {
                    let command = hook["command"].as_str().unwrap();
                    assert!(!command.contains("%q"), "{event}: {command}");
                }
            }
        }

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

/// The pre-push hook this repo uses and ships: a push of main where a pull merged the remote's main is
/// refused, and what the message says to do makes it pass.
#[test]
fn refuses_pull_merges_on_main() {
    let templates = builtin().unwrap();
    let t = templates.iter().find(|t| t.name == "ai-coding").unwrap();
    let files = t.render(&common::value_defaults(t)).unwrap();
    for (path, repo) in [
        (
            ".githooks/check-pull-merges.sh",
            include_str!("../../../.githooks/check-pull-merges.sh"),
        ),
        (
            ".config/hk/pull-merges.pkl",
            include_str!("../../../.config/hk/pull-merges.pkl"),
        ),
    ] {
        assert_eq!(files[path], repo.replace("\r\n", "\n"), "{path}");
    }

    let p = Proj::new();
    p.git_init();
    let script = ".githooks/check-pull-merges.sh";
    p.write(script, &files[script]);
    p.commit();
    let commit_on = |branch: &str| {
        p.git(&["switch", "-q", branch]);
        p.write(&format!("{branch}.txt"), "x");
        p.commit();
        p.git(&["reset", "-q", "--hard"]);
    };
    for branch in ["theirs", "feature"] {
        p.git(&["branch", branch]);
        commit_on(branch);
    }
    commit_on("main");
    let id = |rev: &str| {
        let out = Command::new("git")
            .args(["rev-parse", rev])
            .current_dir(p.path())
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    // Started by git, so that its sh is the one that runs (on Windows, Git's own shell).
    let push = |remote_ref: &str, remote: &str| {
        let mut child = Command::new("git")
            .args(["-c", &format!("alias.hook-test=!sh {script}"), "hook-test"])
            .current_dir(p.path())
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let line = format!("refs/heads/main {} {remote_ref} {remote}", id("main"));
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(line.as_bytes()).unwrap();
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.success(), err.is_empty(), "{err}");
        err
    };
    let main = "refs/heads/main";
    let theirs = id("theirs");
    assert_eq!(push(main, &theirs), "", "a forced push");
    assert_eq!(push(main, &"0".repeat(40)), "", "a new main");

    p.git(&["merge", "-q", "--no-edit", "theirs"]);
    let err = push(main, &theirs);
    let fix = format!("git rebase --rebase-merges=rebase-cousins {theirs}");
    assert!(err.contains(&fix), "{err}");
    assert_eq!(push("refs/heads/topic", &theirs), "", "another branch");

    p.git(&["rebase", "-q", "--rebase-merges=rebase-cousins", &theirs]);
    assert_eq!(push(main, &theirs), "", "rebased");
    assert_eq!(id("main~1"), theirs, "the merge is gone");
    p.git(&["merge", "-q", "--no-edit", "feature"]);
    assert_eq!(push(main, &theirs), "", "a merged branch");
}
