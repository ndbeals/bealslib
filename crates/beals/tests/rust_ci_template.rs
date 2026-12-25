mod common;

use std::collections::BTreeMap;
use std::process::{Command, Output};

use beals::deps::{Target, locate};
use beals::engine::Engine;
use beals::lock::{Applied, LOCK_PATH, Lock};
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
const CROSS_WORKFLOW: &str = ".github/workflows/cross-test.yml";
const CROSS_ENV: &str = ".github/cross/env.sh";
const CROSS_ZIGAR: &str = ".github/cross/zigar.sh";
const CROSS_ZIGCC: &str = ".github/cross/zigcc-macos.sh";
const CROSS_ZIGRC: &str = ".github/cross/zigrc.sh";
const CROSS_TOOLS: [&str; 3] = ["zig", "cargo-zigbuild", "github:rust-cross/cargo-xwin"];

fn find<'a>(templates: &'a [Template], name: &str) -> &'a Template {
    templates.iter().find(|t| t.name == name).unwrap()
}

fn without_uses(text: &str) -> String {
    text.replace("\r\n", "\n")
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("uses:") && !trimmed.starts_with("- uses:")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Replaces each `(repo_text, template_text)` pair once in `repo`, failing unless every pair
/// matches exactly once.
fn replace_once(name: &str, repo: &str, pairs: &[(&str, &str)]) -> String {
    let mut text = repo.to_owned();
    for &(here, there) in pairs {
        let count = text.matches(here).count();
        assert_eq!(
            count, 1,
            "{name}: expected 1 match for {here:?}, found {count}"
        );
        text = text.replacen(here, there, 1);
    }
    text
}

/// GitHub uses this repo's copies, so a template that renders the same ones is known to work.
#[test]
fn renders_this_repos_ci() {
    let templates = builtin().unwrap();
    let t = find(&templates, "rust-ci");
    let mut vars = common::value_defaults(t);
    vars.insert("windows_cross".into(), true.into());
    let files = t.render(&vars).unwrap();
    for (path, repo) in [
        (
            ".github/drop-sccache-libs.py",
            include_str!("../../../.github/drop-sccache-libs.py"),
        ),
        (
            ".github/dependabot.yml",
            include_str!("../../../.github/dependabot.yml"),
        ),
        (CROSS_ENV, include_str!("../../../.github/cross/env.sh")),
        (CROSS_ZIGAR, include_str!("../../../.github/cross/zigar.sh")),
        (
            CROSS_ZIGCC,
            include_str!("../../../.github/cross/zigcc-macos.sh"),
        ),
        (CROSS_ZIGRC, include_str!("../../../.github/cross/zigrc.sh")),
    ] {
        assert_eq!(files[path], repo.replace("\r\n", "\n"), "{path}");
    }

    let test_pairs = [
        (
            "  linux:\n    runs-on: ubuntu-latest\n",
            "  test:\n    strategy:\n      fail-fast: false\n      matrix:\n        os: [ubuntu-latest]\n    runs-on: ${{ matrix.os }}\n",
        ),
        (
            "      # GPUI finds fonts with fontconfig and reads keys with xkbcommon; building and linking it needs the\n      # development files of both.\n      - run: sudo apt-get update && sudo apt-get install -y --no-install-recommends libfontconfig-dev libxkbcommon-dev\n",
            "",
        ),
        (
            "      # Needs passwordless sudo, which the runner has.\n      - env:\n          BEALS_SUDO_TESTS: \"1\"\n        run: mise exec -- cargo nextest run -p beals-daemon --features test-daemon --run-ignored only -E 'test(live_root)'\n",
            "",
        ),
        (
            "      # Clippy with warnings as errors, after the tests so a failed test shows first. cross-test.yml lints\n      # the other OSes' cfg code.\n      - run: mise run lint -- -- -D warnings\n",
            "      # Clippy with warnings as errors, after the tests so a failed test shows first. Each OS lints its\n      # own cfg code, so a warning only Linux has fails here. bash, so that PowerShell on\n      # Windows can't change how the `--` arguments reach mise.\n      - shell: bash\n        run: mise run lint -- -- -D warnings\n",
        ),
    ];
    let repo_test = replace_once(
        WORKFLOW,
        &without_uses(include_str!("../../../.github/workflows/test.yml")),
        &test_pairs,
    );
    assert_eq!(without_uses(&files[WORKFLOW]), repo_test, "{WORKFLOW}");

    let cross_pairs = [
        (
            "      - name: Features check\n        shell: bash\n        run: |\n          . .github/cross/env.sh\n          mise run features\n",
            "",
        ),
        (
            "      # Two archives, because beals is built apart (see mise.toml's test task). Not in them: what only\n      # Linux runs, the tests built for the host (proc macros) and those that need the compiler.\n      - name: Build the tests\n        shell: bash\n        run: |\n          . .github/cross/env.sh\n          mkdir archives\n          # beals-build is for build scripts, which run on this machine: its embed-resource links for Windows only when built on it.\n          cargo nextest archive --cargo-quiet --workspace --exclude beals --exclude beals-build --all-features \\\n            -E 'platform(target) and not binary(compile_fail) and not binary(plan_fail)' \\\n            --archive-file archives/workspace.tar.zst\n          cargo nextest archive --cargo-quiet -p beals --all-features --archive-file archives/beals.tar.zst\n",
            "      # The same tests as `mise run test`, without those built for the host (proc macros). One that needs\n      # the compiler can't run from an archive: leave it out with `and not binary(<name>)`.\n      - name: Build the tests\n        shell: bash\n        run: |\n          . .github/cross/env.sh\n          mkdir archives\n          cargo nextest archive --cargo-quiet --workspace -E 'platform(target)' --archive-file archives/tests.tar.zst\n",
        ),
        (
            "          # uv for the test of drop-sccache-libs.py.\n          install_args: aqua:nextest-rs/nextest/cargo-nextest uv\n",
            "          install_args: aqua:nextest-rs/nextest/cargo-nextest\n",
        ),
        (
            "      # The second archive runs even if the first fails, so one run shows every failure. The test left out\n      # compiles a project: that needs the pinned Rust, and Linux runs it.\n      - name: Tests\n        shell: bash\n        run: |\n          failed=0\n          for archive in archives/*; do\n            cargo-nextest nextest run --archive-file \"$archive\" --workspace-remap . \\\n              -E 'not test(=listed_crates_build)' || failed=1\n          done\n          exit \"$failed\"",
            "      - name: Tests\n        shell: bash\n        run: cargo-nextest nextest run --archive-file archives/tests.tar.zst --workspace-remap . --no-tests=pass",
        ),
    ];
    let repo_cross = replace_once(
        CROSS_WORKFLOW,
        &without_uses(include_str!("../../../.github/workflows/cross-test.yml")),
        &cross_pairs,
    );
    assert_eq!(
        without_uses(&files[CROSS_WORKFLOW]),
        repo_cross,
        "{CROSS_WORKFLOW}"
    );
}

/// Minimal structural YAML check that needs no external parser: rejects tabs, CRLF, odd
/// indentation outside block scalars, unbalanced brackets, and returns the job names under `jobs:`.
fn check_yaml_jobs(path: &str, text: &str) -> Vec<String> {
    assert!(!text.contains('\t'), "{path}: contains a tab");
    assert!(!text.contains('\r'), "{path}: contains CR");
    let mut jobs = Vec::new();
    let mut in_jobs = false;
    let mut block_indent: Option<usize> = None;
    for (line_no, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if let Some(base) = block_indent {
            if indent > base {
                continue;
            }
            block_indent = None;
        }
        assert_eq!(indent % 2, 0, "{path}:{}: odd indent {indent}", line_no + 1);
        if indent == 0 {
            in_jobs = trimmed == "jobs:";
        } else if in_jobs && indent == 2 {
            let name = trimmed
                .strip_suffix(':')
                .unwrap_or_else(|| panic!("{path}:{}: bad job header {trimmed:?}", line_no + 1));
            assert!(
                !jobs.contains(&name.to_owned()),
                "{path}: duplicate job {name}"
            );
            jobs.push(name.to_owned());
        }
        let key_val = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        if key_val.ends_with('|') {
            block_indent = Some(indent);
        }
        assert!(
            key_val.contains(':') || trimmed.starts_with("- "),
            "{path}:{}: unexpected line {trimmed:?}",
            line_no + 1
        );
    }
    assert!(!jobs.is_empty(), "{path}: no jobs");
    jobs
}

#[test]
fn all_os_combinations_render_valid_ci() {
    let templates = builtin().unwrap();
    let t = find(&templates, "rust-ci");
    for bits in 0..16 {
        let windows = bits & 1 != 0;
        let linux = bits & 2 != 0;
        let macos = bits & 4 != 0;
        let windows_cross = bits & 8 != 0;
        let label = format!("w={windows} l={linux} m={macos} wc={windows_cross}");

        let mut vars = toml::Table::new();
        vars.insert("windows".into(), windows.into());
        vars.insert("linux".into(), linux.into());
        vars.insert("macos".into(), macos.into());
        if windows {
            vars.insert("windows_cross".into(), windows_cross.into());
        }
        vars.insert("tools".into(), toml::Value::Array(Vec::new()));
        let files = t.render(&vars).unwrap();

        let has_native = linux || (windows && !windows_cross);
        let has_win_cross = windows && windows_cross;
        let has_cross = macos || has_win_cross;
        let has_any = windows || linux || macos;

        assert_eq!(files.contains_key(WORKFLOW), has_any, "{label}");
        assert_eq!(files.contains_key(CROSS_WORKFLOW), has_cross, "{label}");
        assert_eq!(files.contains_key(CROSS_ENV), has_cross, "{label}");
        assert_eq!(files.contains_key(CROSS_ZIGAR), macos, "{label}");
        assert_eq!(files.contains_key(CROSS_ZIGCC), macos, "{label}");
        assert_eq!(files.contains_key(CROSS_ZIGRC), has_win_cross, "{label}");

        if has_any {
            let mut expected_jobs = Vec::new();
            if has_native {
                expected_jobs.push("test");
            }
            if has_cross {
                expected_jobs.push("cross");
            }
            let jobs = check_yaml_jobs(WORKFLOW, &files[WORKFLOW]);
            assert_eq!(jobs, expected_jobs, "{label}");

            let mut native_os = Vec::new();
            if windows && !windows_cross {
                native_os.push("windows-latest");
            }
            if linux {
                native_os.push("ubuntu-latest");
            }
            if has_native {
                let line = format!("        os: [{}]", native_os.join(", "));
                assert!(
                    files[WORKFLOW].lines().any(|l| l == line),
                    "{label}: {line}"
                );
            } else {
                assert!(!files[WORKFLOW].contains("        os:"), "{label}");
            }

            let wf = &files[WORKFLOW];
            assert_eq!(
                wf.contains("target: x86_64-pc-windows-msvc"),
                has_win_cross,
                "{label}"
            );
            // Without an entry that has a runner, actionlint calls this an undefined property.
            assert_eq!(wf.contains("matrix.runner"), has_win_cross, "{label}");
            assert_eq!(
                wf.contains("runner: windows-latest"),
                has_win_cross,
                "{label}"
            );
            assert_eq!(
                wf.contains("target: aarch64-apple-darwin"),
                macos,
                "{label}"
            );
            assert!(!wf.contains("macos-latest"), "{label}");
        }

        if has_cross {
            let jobs = check_yaml_jobs(CROSS_WORKFLOW, &files[CROSS_WORKFLOW]);
            assert_eq!(jobs, ["build", "run"], "{label}");
        }

        let mise: toml::Table = files["mise.toml"].parse().unwrap();
        let tools = mise["tools"].as_table().unwrap();
        assert!(tools.contains_key("uv"), "{label}");
        assert_eq!(tools.contains_key("cargo-zigbuild"), macos, "{label}");
        assert_eq!(
            tools.contains_key("github:rust-cross/cargo-xwin"),
            has_win_cross,
            "{label}"
        );
        assert_eq!(tools.contains_key("zig"), has_cross, "{label}");
    }
}

/// With `tools`, each job installs only these and what it needs itself, and the tasks install nothing.
#[test]
fn listed_tools_are_the_only_ones_ci_installs() {
    let templates = builtin().unwrap();
    let t = find(&templates, "rust-ci");
    let mut vars = common::value_defaults(t);
    vars.insert("windows_cross".into(), true.into());
    let all = t.render(&vars).unwrap();
    assert!(!all[WORKFLOW].contains("install_args"));
    assert!(!all[WORKFLOW].contains("AUTO_INSTALL"));

    vars.insert("tools".into(), vec!["cmake", "uv"].into());
    let files = t.render(&vars).unwrap();
    let nextest = "aqua:nextest-rs/nextest/cargo-nextest";
    let cross = "zig cargo-zigbuild github:rust-cross/cargo-xwin cmake";
    for (path, args) in [
        (WORKFLOW, format!("{nextest} uv cmake")),
        (CROSS_WORKFLOW, format!("{nextest} uv {cross}")),
    ] {
        check_yaml_jobs(path, &files[path]);
        for line in [
            format!("          install_args: \"{args}\"\n"),
            "      MISE_TASK_RUN_AUTO_INSTALL: \"false\"\n".to_owned(),
            "          cache_key: \"{{cache_key_prefix}}-{{platform}}-{{install_args_hash}}-${{ hashFiles('mise.toml') }}\"\n".to_owned(),
        ] {
            assert!(files[path].contains(&line), "{path}: {line}\n{}", files[path]);
        }
    }
}

/// The lock file and the formatting are checked once, also when every OS is built on Linux.
#[test]
fn every_ci_checks_the_lock_file_and_the_formatting() {
    let templates = builtin().unwrap();
    let t = find(&templates, "rust-ci");
    for (linux, windows_cross) in [(true, true), (false, true), (false, false)] {
        let mut vars = common::value_defaults(t);
        vars.insert("linux".into(), linux.into());
        vars.insert("windows_cross".into(), windows_cross.into());
        let files = t.render(&vars).unwrap();
        let both = files[WORKFLOW].clone() + &files[CROSS_WORKFLOW];
        for check in ["cargo fetch --locked", "cargo fmt --all -- --check"] {
            assert_eq!(both.matches(check).count(), 1, "{linux} {windows_cross}");
        }
    }
}

/// Cargo warns about a profile for a crate that isn't there, and one that got a new name is built with less
/// optimization. This repo uses the gpui-kit that the template is for.
#[test]
fn the_rust_template_optimizes_crates_that_exist() {
    let templates = builtin().unwrap();
    let mut vars = common::value_defaults(find(&templates, "rust"));
    vars.insert("gui".into(), true.into());
    vars.insert("license".into(), false.into());
    vars.insert("holder".into(), "".into());
    let files = find(&templates, "rust").render(&vars).unwrap();
    let manifest: toml::Table = files["Cargo.toml"].parse().unwrap();
    let lock = include_str!("../../../Cargo.lock").replace("\r\n", "\n");
    let packages = manifest["profile"]["dev"]["package"].as_table().unwrap();
    assert!(packages.len() > 1);
    for name in packages.keys().filter(|name| *name != "*") {
        assert!(lock.contains(&format!("\nname = \"{name}\"\n")), "{name}");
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
        (
            locate(&t.files[file], &place.find, tool).unwrap().1,
            place.find.clone(),
        )
    };
    assert_eq!(pin("rust-ci", "uv").0, pin("ai-coding", "uv").0);
    assert_eq!(pin("rust", "hk").0, pin("ai-coding", "hk").0);
    assert_eq!(pin("rust", "hk").0, pin("path-guard", "hk").0);

    let repo_mise = include_str!("../../../mise.toml").replace("\r\n", "\n");
    for tool in CROSS_TOOLS {
        let (tpl_ver, find_pat) = pin("rust-ci", tool);
        let (_, repo_ver) = locate(&repo_mise, &find_pat, tool).unwrap();
        assert_eq!(tpl_ver, repo_ver, "{tool}");
    }

    // Each template with hooks ships the same loader, so any of them works alone.
    let loader = |template| &find(&templates, template).files["hk.pkl"];
    assert_eq!(loader("rust"), loader("ai-coding"));
    assert_eq!(loader("rust"), loader("path-guard"));
}

#[test]
fn updates_from_the_old_native_workflow() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let old_workflow = include_str!("fixtures/rust-ci-native.yml").replace("\r\n", "\n");
    let own_step = "      - run: echo custom-step\n";
    let edited_workflow = old_workflow.replace(
        "      - run: mise run test\n",
        &format!("      - run: mise run test\n{own_step}"),
    );
    assert_ne!(old_workflow, edited_workflow);

    let t = find(&templates, "rust-ci");
    let old_mise = "[tools]\n# Runs .github/drop-sccache-libs.py in CI.\nuv = \"0.14.0\"\n";
    let old_drop = &t.files[".github/drop-sccache-libs.py"];
    let old_dependabot = &t.files[".github/dependabot.yml"];
    let mut old_vars = toml::Table::new();
    old_vars.insert("linux".into(), true.into());
    old_vars.insert("macos".into(), true.into());
    old_vars.insert("windows".into(), true.into());
    let old_files = BTreeMap::from([
        (".github/dependabot.yml".to_owned(), old_dependabot.clone()),
        (".github/drop-sccache-libs.py".to_owned(), old_drop.clone()),
        (WORKFLOW.to_owned(), old_workflow.clone()),
        ("mise.toml".to_owned(), old_mise.to_owned()),
    ]);
    let mut lock = Lock::default();
    lock.templates.insert(
        "rust-ci".to_owned(),
        Applied {
            beals: "0.3.10".to_owned(),
            skipped: Vec::new(),
            vars: old_vars,
            files: old_files,
        },
    );
    let lock_toml = lock.to_toml().unwrap();

    for (edited, disk_workflow) in [(false, &old_workflow), (true, &edited_workflow)] {
        let p = Proj::new();
        p.git_init();
        p.write(WORKFLOW, disk_workflow);
        p.write(".github/drop-sccache-libs.py", old_drop);
        p.write(".github/dependabot.yml", old_dependabot);
        p.write("mise.toml", old_mise);
        p.write(LOCK_PATH, &lock_toml);
        p.commit();

        let plan = engine.plan_update(p.path(), Some("rust-ci")).unwrap();
        assert!(
            plan.conflicts.is_empty(),
            "edited={edited}: {:?}",
            plan.conflicts
        );
        p.put(&plan);

        let workflow = p.read(WORKFLOW);
        assert!(
            workflow.contains("        os: [windows-latest, ubuntu-latest]\n"),
            "edited={edited}:\n{workflow}"
        );
        assert!(
            workflow.contains("          - target: aarch64-apple-darwin\n"),
            "edited={edited}:\n{workflow}"
        );
        assert!(
            !workflow.contains("x86_64-pc-windows-msvc"),
            "edited={edited}:\n{workflow}"
        );
        assert_eq!(workflow.contains(own_step), edited, "edited={edited}");
        assert!(p.path().join(CROSS_WORKFLOW).exists());
        assert!(p.path().join(CROSS_ENV).exists());
        assert!(p.path().join(CROSS_ZIGAR).exists());
        assert!(p.path().join(CROSS_ZIGCC).exists());
        assert!(!p.path().join(CROSS_ZIGRC).exists());

        let mise = p.read("mise.toml");
        assert!(!mise.contains("cargo-xwin"), "edited={edited}:\n{mise}");
        assert!(mise.contains("cargo-zigbuild"), "edited={edited}:\n{mise}");
        assert!(mise.contains("zig = {"), "edited={edited}:\n{mise}");
    }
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
