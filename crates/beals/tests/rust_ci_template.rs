mod common;

use std::process::{Command, Output};

use beals::deps::{Target, locate};
use beals::engine::Engine;
use beals::merge::NoteKind;
use beals::template::{Template, builtin};
use common::Proj;

/// Adds a build unit to a made-up `target/debug`, in cargo's build-dir layout v2.
fn unit(p: &Proj, name: &str, id: u64, kind: &str, output: &str, deps: &[u64]) {
    let folder = format!("build/{name}/{id}");
    let hex: String = id
        .to_le_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let deps: Vec<_> = deps
        .iter()
        .map(|dep| serde_json::json!([0, "dep", false, dep]))
        .collect();
    p.write(&format!("{folder}/fingerprint/{kind}-{name}"), &hex);
    p.write(
        &format!("{folder}/fingerprint/{kind}-{name}.json"),
        &serde_json::json!({ "deps": deps }).to_string(),
    );
    p.write(&format!("{folder}/out/{output}"), "");
}

fn drop_libs(p: &Proj) -> Output {
    Command::new("uv")
        .args(["run", "--no-project"])
        .arg(format!(
            "{}/../../.github/drop-sccache-libs.py",
            std::env::var("CARGO_MANIFEST_DIR").unwrap()
        ))
        .arg(p.path())
        .output()
        .unwrap()
}

#[test]
fn drop_script_keeps_what_macros_use() {
    let p = Proj::new();
    unit(&p, "a", 1, "lib", "liba.rlib", &[]);
    unit(&p, "m", 2, "lib", "libm.so", &[1]);
    unit(&p, "b", u64::MAX, "lib", "libb.rlib", &[1]);
    let out = drop_libs(&p);
    assert!(out.status.success(), "{out:?}");
    assert!(p.path().join("build/a/1").exists());
    assert!(p.path().join("build/m/2").exists());
    assert!(!p.path().join(format!("build/b/{}", u64::MAX)).exists());
}

#[test]
fn drop_script_needs_units_not_libraries() {
    // A project without dependencies has units, but no library.
    let p = Proj::new();
    unit(&p, "app", 1, "bin", "app", &[]);
    let out = drop_libs(&p);
    assert!(out.status.success(), "{out:?}");

    let out = drop_libs(&Proj::new());
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("build-dir layout"));
}

const WORKFLOW: &str = ".github/workflows/test.yml";

fn find<'a>(templates: &'a [Template], name: &str) -> &'a Template {
    templates.iter().find(|t| t.name == name).unwrap()
}

/// The text without its `uses:` lines, because Dependabot upgrades those in this repo only.
fn without_actions(text: &str) -> String {
    text.lines()
        .filter(|line| !line.contains("uses: "))
        .map(|line| format!("{line}\n"))
        .collect()
}

/// GitHub runs this repo's workflow, so a template that renders the same one is known to work.
#[test]
fn renders_this_repos_ci() {
    let templates = builtin().unwrap();
    let t = find(&templates, "rust-ci");
    let files = t.render(&common::value_defaults(t)).unwrap();
    for (path, repo) in [
        (
            ".github/drop-sccache-libs.py",
            include_str!("../../../.github/drop-sccache-libs.py"),
        ),
        (
            ".github/dependabot.yml",
            include_str!("../../../.github/dependabot.yml"),
        ),
    ] {
        assert_eq!(files[path], repo.replace("\r\n", "\n"), "{path}");
    }
    let repo = include_str!("../../../.github/workflows/test.yml").replace("\r\n", "\n");
    // The one step that is only for this repo.
    let start = repo.find("      # Needs passwordless sudo").unwrap();
    let end = repo.find("      # Clippy with warnings").unwrap();
    let shared = format!("{}{}", &repo[..start], &repo[end..]);
    assert_eq!(without_actions(&files[WORKFLOW]), without_actions(&shared));
}

#[test]
fn runs_on_the_chosen_oses() {
    let templates = builtin().unwrap();
    let t = find(&templates, "rust-ci");
    for bits in 0..8 {
        let mut vars = toml::Table::new();
        let mut chosen = Vec::new();
        for (bit, name, runner) in [
            (1, "windows", "windows-latest"),
            (2, "linux", "ubuntu-latest"),
            (4, "macos", "macos-latest"),
        ] {
            let on = bits & bit != 0;
            vars.insert(name.into(), on.into());
            if on {
                chosen.push(runner);
            }
        }
        let files = t.render(&vars).unwrap();
        if chosen.is_empty() {
            assert!(!files.contains_key(WORKFLOW));
            continue;
        }
        let line = format!("        os: [{}]", chosen.join(", "));
        assert!(files[WORKFLOW].lines().any(|l| l == line), "{line}");
        // Without another OS, a pull request would have no job left, which GitHub reports as an error.
        let skips_macos = chosen.len() > 1 && chosen.contains(&"macos-latest");
        assert_eq!(files[WORKFLOW].contains("exclude:"), skips_macos, "{line}");
    }
}

#[test]
fn tool_versions_match_the_other_templates() {
    let templates = builtin().unwrap();
    let render = |name| {
        let t = find(&templates, name);
        let mut vars = common::value_defaults(t);
        vars.insert("license".into(), false.into());
        vars.insert("holder".into(), "".into());
        t.render(&vars).unwrap()
    };
    let tool = |template, tool: &str| {
        let mise: toml::Table = render(template)["mise.toml"].parse().unwrap();
        mise["tools"][tool].as_str().unwrap().to_owned()
    };
    // A project can keep an older sccache in its mise.toml, so CI reads the version from there.
    let workflow = &render("rust-ci")[WORKFLOW];
    assert!(workflow.contains("$(mise current sccache)"));
    assert!(!workflow.contains(&tool("rust", "sccache")));
    assert_eq!(tool("rust-ci", "uv"), tool("ai-coding", "uv"));
}

/// `beals template upgrade-deps` moves only what a manifest lists, so a pin missing here would fall
/// behind the other templates on the next upgrade.
#[test]
fn upgrades_the_tools_it_shares() {
    let templates = builtin().unwrap();
    let pin = |template, tool: &str| {
        let t = find(&templates, template);
        let dep = t.deps.iter().find(|dep| dep.tool == tool);
        let place = &dep
            .unwrap_or_else(|| panic!("{template} does not list {tool}"))
            .places[0];
        let Target::Template(file) = &place.file else {
            panic!("{template}: {tool} is not pinned in the template")
        };
        locate(&t.files[file], &place.find, tool).unwrap().1
    };
    assert_eq!(pin("rust-ci", "uv"), pin("ai-coding", "uv"));
    assert_eq!(pin("rust", "hk"), pin("ai-coding", "hk"));
    assert_eq!(pin("rust", "hk"), pin("path-guard", "hk"));
    // Each template with hooks ships the same loader, so any of them works alone.
    let loader = |template| &find(&templates, template).files["hk.pkl"];
    assert_eq!(loader("rust"), loader("ai-coding"));
    assert_eq!(loader("rust"), loader("path-guard"));
}

#[test]
fn applies_with_the_other_templates() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.git_init();
    for name in ["rust", "ai-coding", "path-guard", "rust-ci"] {
        let plan = engine.plan_apply(p.path(), name, &[]).unwrap();
        assert!(plan.conflicts.is_empty(), "{name}: {:?}", plan.conflicts);
        p.put(&plan);
        p.commit();
    }
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes.keys());
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
}

#[test]
fn an_existing_workflow_stays() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.write(WORKFLOW, "name: Mine\n");
    let plan = engine.plan_apply(p.path(), "rust-ci", &[]).unwrap();
    assert!(!plan.writes.contains_key(WORKFLOW));
    assert!(
        plan.notes
            .iter()
            .any(|note| note.path == WORKFLOW && note.kind == NoteKind::Kept),
        "{:?}",
        plan.notes
    );
}
