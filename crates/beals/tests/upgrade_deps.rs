use std::process::Command;

use beals::engine::Engine;
use beals::template::from_dir;
use beals::upgrade_deps::{Prepared, land, prepare};

mod common;
use common::Proj;

const BEALS: &str = "0.2.1";

/// Two tools, whose versions are listed in the repository's own `versions/<tool>`.
const MANIFEST: &str = r#"
[vars]
gui = false

[[upgrade]]
from = "custom"
versions = "git show HEAD:versions/{{ tool }}"
tools = ["jq", "uv"]
file = "tool.toml"
find = '{{ tool }} = "{{ version }}"'
"#;

const PINS: &str = "# pins
[tools]
jq = \"1.0.0\" # json
{% if gui %}
cmake = \"1.0.0\"
{% endif %}
uv = \"1.0.0\"
";

const PINS_PATH: &str = "templates/demo/files/tool.toml.jinja";

/// A repository with the `demo` template; `more` ends its manifest. Not committed yet.
fn repo(more: &str) -> Proj {
    let p = Proj::new();
    p.git_init();
    p.write("templates/demo/template.toml", &format!("{MANIFEST}{more}"));
    p.write(PINS_PATH, PINS);
    p.write("versions/jq", "2.0.0\n1.1.0\n1.0.0\n");
    p.write("versions/uv", "1.0.0\n");
    p
}

/// Applies the template to the repository itself.
fn apply(p: &Proj) {
    let templates = from_dir(&p.path().join("templates")).unwrap();
    let engine = Engine {
        templates: &templates,
        version: BEALS,
    };
    p.put(&engine.plan_apply(p.path(), "demo", &[]).unwrap());
}

fn git(p: &Proj, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(p.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Prepares, and checks that the checkout, its branch and its worktrees are as before.
fn prepared(p: &Proj) -> anyhow::Result<Prepared> {
    let state = || {
        (
            git(p, &["rev-parse", "HEAD"]),
            git(p, &["status", "--porcelain"]),
            git(p, &["worktree", "list"]),
        )
    };
    let before = state();
    let done = prepare(p.path(), BEALS);
    assert_eq!(state(), before);
    done
}

/// The file at `path` in the prepared commit.
fn committed(p: &Proj, done: &Prepared, path: &str) -> String {
    let commit = done.commit.as_ref().expect("a commit");
    let out = Command::new("git")
        .args(["show", &format!("{commit}:{path}")])
        .current_dir(p.path())
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

fn error(p: &Proj) -> String {
    format!("{:#}", prepared(p).unwrap_err())
}

#[test]
fn upgrades_every_place_in_one_commit() {
    let p = repo(
        "[upgrade.override.jq]
also = [{ repo_file = 'ci.yml', find = 'jq: v{{ version }} # same' }]",
    );
    p.write("ci.yml", "a: 1.0.0\njq: v1.0.0 # same\n");
    p.commit();
    let start = git(&p, &["rev-parse", "HEAD"]);
    let done = prepared(&p).unwrap();
    assert_eq!(done.subject, "chore(templates): jq 1.1.0");
    let commit = done.commit.clone().unwrap();
    assert_eq!(
        git(&p, &["log", "-1", "--format=%s", &commit]),
        done.subject
    );
    assert_eq!(git(&p, &["rev-parse", &format!("{commit}^")]), start);
    assert_eq!(
        committed(&p, &done, PINS_PATH),
        PINS.replace("jq = \"1.0.0\"", "jq = \"1.1.0\"")
    );
    assert_eq!(
        committed(&p, &done, "ci.yml"),
        "a: 1.0.0\njq: v1.1.0 # same\n"
    );
    assert!(done.diff.contains("+jq: v1.1.0 # same"), "{}", done.diff);
}

#[test]
fn updates_the_projects_own_copy_and_lock() {
    let p = repo("");
    apply(&p);
    p.commit();
    let done = prepared(&p).unwrap();
    assert!(committed(&p, &done, "tool.toml").contains("jq = \"1.1.0\" # json"));
    assert!(committed(&p, &done, ".config/beals.lock").contains("jq = \"1.1.0\""));
    assert!(done.diff.contains("tool.toml"));
    assert!(!done.diff.contains("beals.lock"));
}

#[test]
fn a_held_back_version_is_reported() {
    let p = repo("");
    p.commit();
    let done = prepared(&p).unwrap();
    assert_eq!(done.held.len(), 1);
    assert_eq!(done.held[0].tool, "jq");
    assert_eq!(done.held[0].from.to_string(), "1.0.0");
    assert_eq!(done.held[0].to.to_string(), "2.0.0");
}

#[test]
fn nothing_new_makes_no_commit() {
    let p = repo("");
    p.write("versions/jq", "0.9.0\n1.0.0\n");
    p.commit();
    let done = prepared(&p).unwrap();
    assert!(done.upgraded.is_empty() && done.failed.is_empty());
    assert_eq!(done.commit, None);
    assert_eq!(done.diff, "");
}

#[test]
fn places_that_disagree_stop_the_run() {
    let p = repo(
        "[upgrade.override.jq]
also = [{ repo_file = 'ci.yml', find = 'jq: {{ version }}' }]",
    );
    p.write("ci.yml", "jq: 1.0.1\n");
    p.commit();
    let e = error(&p);
    assert!(e.contains("ci.yml") && e.contains("1.0.1"), "{e}");
}

#[test]
fn a_place_without_a_version_stops_the_run() {
    let p = repo("");
    p.write(
        PINS_PATH,
        &PINS.replace("jq = \"1.0.0\"", "jq = \"latest\""),
    );
    p.commit();
    let e = error(&p);
    assert!(e.contains("jq") && e.contains(PINS_PATH), "{e}");
}

#[test]
fn a_dirty_tree_is_refused() {
    let p = repo("");
    p.commit();
    p.write("new", "");
    assert!(error(&p).contains("uncommitted changes"));
}

#[test]
fn a_project_behind_its_templates_is_refused() {
    let p = repo("");
    apply(&p);
    p.write(PINS_PATH, &PINS.replace("# pins", "# versions"));
    p.commit();
    let e = error(&p);
    assert!(e.contains("behind") && e.contains("demo"), "{e}");
}

#[test]
fn a_new_beals_raises_its_pin_with_the_next_upgrade() {
    let p = repo("");
    let mise = |version: &str| {
        format!(
            "[tools]\n\"github:ndbeals/bealslib\" = {{ version = \"{version}\", minimum_release_age = \"0s\" }}\n"
        )
    };
    p.write(
        "templates/demo/files/mise.toml.jinja",
        &mise("{{ beals_version }}"),
    );
    apply(&p);
    p.commit();
    assert_eq!(p.read("mise.toml"), mise(BEALS));

    let done = prepare(p.path(), "0.2.2").unwrap();
    assert_eq!(done.upgraded.len(), 1);
    land(p.path(), &done).unwrap();
    assert_eq!(p.read("mise.toml"), mise("0.2.2"));
}

#[test]
fn a_conflict_stops_the_run() {
    let p = repo("");
    apply(&p);
    p.write(
        "tool.toml",
        &p.read("tool.toml")
            .replace("jq = \"1.0.0\"", "jq = \"0.5.0\""),
    );
    p.commit();
    let e = error(&p);
    assert!(e.contains("tool.toml") && e.contains("conflict"), "{e}");
}

#[test]
fn a_folder_without_templates_is_refused() {
    let p = Proj::new();
    p.git_init();
    p.write("a", "");
    p.commit();
    assert!(error(&p).contains("templates"));
}

#[test]
fn a_failed_lookup_leaves_out_only_its_tool() {
    let p = repo("");
    p.write("versions/uv", "nightly\n");
    p.commit();
    let done = prepared(&p).unwrap();
    assert_eq!(done.failed.len(), 1);
    assert_eq!(done.failed[0].0, "uv");
    assert_eq!(done.upgraded.len(), 1);

    git(&p, &["rm", "-q", "versions/uv"]);
    p.commit();
    let done = prepared(&p).unwrap();
    assert_eq!(done.failed.len(), 1);
    assert!(
        done.failed[0].1.contains("versions/uv"),
        "{:?}",
        done.failed
    );
    assert_eq!(done.subject, "chore(templates): jq 1.1.0");
}

#[test]
fn a_failing_test_undoes_only_its_tool() {
    let p = repo(
        "test = ['git grep --no-index -q \"{{ tool }} = .{{ version }}\" tool.toml']
[upgrade.override.uv]
test = ['git no-such-command']",
    );
    p.write("versions/uv", "1.3.0\n");
    p.commit();
    let done = prepared(&p).unwrap();
    assert_eq!(done.failed.len(), 1, "{:?}", done.failed);
    assert_eq!(done.failed[0].0, "uv");
    assert_eq!(
        committed(&p, &done, PINS_PATH),
        PINS.replace("jq = \"1.0.0\"", "jq = \"1.1.0\"")
    );
}

const EXTRA_PATH: &str = "templates/extra/files/tool.toml.jinja";

/// [`repo`] with a second template, `extra`, that pins only uv; `more` ends its manifest. uv has
/// 1.1.0 and 1.3.0.
fn two_templates(more: &str) -> Proj {
    let p = repo("");
    let manifest = MANIFEST.replace("\"jq\", ", "");
    p.write(
        "templates/extra/template.toml",
        &format!("{manifest}{more}"),
    );
    p.write(EXTRA_PATH, "uv = \"1.0.0\"\n");
    p.write("versions/uv", "1.3.0\n1.1.0\n1.0.0\n");
    p
}

#[test]
fn a_tool_in_two_templates_moves_in_both_and_is_reported_once() {
    let p = two_templates("");
    p.commit();
    let done = prepared(&p).unwrap();
    assert!(committed(&p, &done, PINS_PATH).contains("uv = \"1.3.0\""));
    assert_eq!(committed(&p, &done, EXTRA_PATH), "uv = \"1.3.0\"\n");
    let tools: Vec<&str> = done.upgraded.iter().map(|up| up.tool.as_str()).collect();
    assert_eq!(tools, ["jq", "uv"]);
}

#[test]
fn a_test_that_fails_in_one_template_keeps_the_tool_in_all() {
    let p = two_templates("test = ['git no-such-command']");
    p.commit();
    let done = prepared(&p).unwrap();
    assert_eq!(committed(&p, &done, EXTRA_PATH), "uv = \"1.0.0\"\n");
    assert!(committed(&p, &done, PINS_PATH).contains("uv = \"1.0.0\""));
    assert_eq!(done.subject, "chore(templates): jq 1.1.0");
    assert_eq!(done.failed.len(), 1, "{:?}", done.failed);
    assert_eq!(done.failed[0].0, "uv");
    assert!(done.failed[0].1.contains("extra"), "{:?}", done.failed);
}

#[test]
fn the_rules_of_all_templates_count() {
    let p = two_templates("allow = '<1.2'");
    p.commit();
    let done = prepared(&p).unwrap();
    assert!(committed(&p, &done, PINS_PATH).contains("uv = \"1.1.0\""));
    assert_eq!(committed(&p, &done, EXTRA_PATH), "uv = \"1.1.0\"\n");
    let held: Vec<String> = done
        .held
        .iter()
        .map(|h| format!("{} {}", h.tool, h.to))
        .collect();
    assert_eq!(held, ["jq 2.0.0", "uv 1.3.0"]);
}

#[test]
fn templates_that_disagree_on_a_tool_stop_the_run() {
    let p = two_templates("");
    p.write(EXTRA_PATH, "uv = \"1.1.0\"\n");
    p.commit();
    let e = error(&p);
    assert!(e.contains(PINS_PATH) && e.contains(EXTRA_PATH), "{e}");

    let p = two_templates("[upgrade.override.uv]\nversions = 'git show HEAD:versions/jq'");
    p.commit();
    let e = error(&p);
    assert!(e.contains("uv") && e.contains("`versions`"), "{e}");
}

#[test]
fn crlf_files_keep_their_line_endings() {
    let p = repo("");
    let crlf = PINS.replace('\n', "\r\n");
    p.write(PINS_PATH, &crlf);
    p.commit();
    let done = prepared(&p).unwrap();
    assert_eq!(
        committed(&p, &done, PINS_PATH),
        crlf.replace("jq = \"1.0.0\"", "jq = \"1.1.0\"")
    );
}

#[test]
fn a_crlf_manifest_with_a_find_of_two_lines_matches() {
    let p = repo("");
    let manifest = MANIFEST.replace(
        "find = '{{ tool }} = \"{{ version }}\"'",
        "find = '''\n[{{ tool }}]\nversion = \"{{ version }}\"'''",
    );
    p.write(
        "templates/demo/template.toml",
        &manifest.replace('\n', "\r\n"),
    );
    let pins = "[jq]\nversion = \"1.0.0\"\n[uv]\nversion = \"1.0.0\"\n";
    p.write(PINS_PATH, pins);
    p.commit();
    let done = prepared(&p).unwrap();
    assert_eq!(
        committed(&p, &done, PINS_PATH),
        pins.replacen("1.0.0", "1.1.0", 1)
    );
}

fn cli(p: &Proj, flags: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
        .args(["template", "upgrade-deps"])
        .args(flags)
        .current_dir(p.path())
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

#[test]
fn cli_commits_the_upgrade() {
    let p = repo("");
    p.commit();
    let (code, stdout, stderr) = cli(&p, &[]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.contains("jq: 1.0.0 -> 1.1.0"), "{stdout}");
    assert!(stdout.contains("jq: 2.0.0 held back"), "{stdout}");
    assert_eq!(
        git(&p, &["log", "-1", "--format=%s"]),
        "chore(templates): jq 1.1.0"
    );
    assert_eq!(git(&p, &["status", "--porcelain"]), "");
    assert!(p.read(PINS_PATH).contains("jq = \"1.1.0\""));

    let (code, stdout, _) = cli(&p, &[]);
    assert_eq!(code, Some(0));
    assert!(stdout.contains("nothing to upgrade"), "{stdout}");
}

#[test]
fn cli_dry_run_changes_nothing() {
    let p = repo("");
    p.commit();
    let start = git(&p, &["rev-parse", "HEAD"]);
    let (code, stdout, stderr) = cli(&p, &["--dry-run"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.contains("+jq = \"1.1.0\" # json"), "{stdout}");
    assert!(stdout.contains("dry run, nothing changed"), "{stdout}");
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), start);
    assert_eq!(git(&p, &["status", "--porcelain"]), "");
}

#[test]
fn cli_exits_1_when_a_tool_is_left_out() {
    let p = repo("");
    p.write("versions/uv", "nightly\n");
    p.commit();
    let (code, _, stderr) = cli(&p, &[]);
    assert_eq!(code, Some(1));
    assert!(stderr.contains("left out uv"), "{stderr}");
    assert_eq!(
        git(&p, &["log", "-1", "--format=%s"]),
        "chore(templates): jq 1.1.0"
    );
}

#[test]
fn cli_exits_2_when_it_stops() {
    let p = repo("");
    p.commit();
    p.write("new", "");
    let (code, _, stderr) = cli(&p, &[]);
    assert_eq!(code, Some(2));
    assert!(stderr.starts_with("error: uncommitted changes"), "{stderr}");
}

#[test]
fn land_refuses_a_moved_branch() {
    let p = repo("");
    p.commit();
    let done = prepared(&p).unwrap();
    p.write("new", "");
    p.commit();
    let head = git(&p, &["rev-parse", "HEAD"]);
    let e = format!("{:#}", land(p.path(), &done).unwrap_err());
    assert!(e.contains("moved"), "{e}");
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), head);
}

/// The other branch is at the same commit, so only its name differs.
#[test]
fn land_refuses_another_branch() {
    let p = repo("");
    p.commit();
    let done = prepared(&p).unwrap();
    p.git(&["checkout", "-q", "-b", "other"]);
    let e = format!("{:#}", land(p.path(), &done).unwrap_err());
    assert!(e.contains("refs/heads/other"), "{e}");
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), done.start);

    // No branch at all is not the same branch either.
    p.git(&["checkout", "-q", "--detach"]);
    assert!(land(p.path(), &done).is_err());
}

#[test]
fn land_refuses_a_dirty_tree() {
    let p = repo("");
    p.commit();
    let done = prepared(&p).unwrap();
    p.write(PINS_PATH, "mine");
    assert!(land(p.path(), &done).is_err());
    assert_eq!(p.read(PINS_PATH), "mine");
}

/// Git sets `GIT_DIR` for an alias or a `rebase -x` in a linked worktree. It must not lead the
/// throwaway worktree's commit onto the user's branch.
#[test]
fn an_inherited_git_dir_is_ignored() {
    let p = repo("");
    p.commit();
    let start = git(&p, &["rev-parse", "HEAD"]);
    let out = Command::new(std::env::var("CARGO_BIN_EXE_beals").unwrap())
        .args(["template", "upgrade-deps", "--dry-run"])
        .current_dir(p.path())
        .env("GIT_DIR", p.path().join(".git"))
        .env("GIT_INDEX_FILE", p.path().join(".git/index"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), start);
    assert_eq!(git(&p, &["status", "--porcelain"]), "");
}

#[test]
fn a_repo_file_is_found_from_a_subfolder() {
    let p = Proj::new();
    p.git_init();
    let also = "[upgrade.override.jq]
also = [{ repo_file = 'ci.yml', find = 'jq: {{ version }}' }]";
    let manifest = format!("{MANIFEST}{also}");
    p.write("sub/templates/demo/template.toml", &manifest);
    p.write(&format!("sub/{PINS_PATH}"), PINS);
    p.write("versions/jq", "1.1.0\n");
    p.write("versions/uv", "1.0.0\n");
    p.write("ci.yml", "jq: 1.0.0\n");
    p.commit();
    let done = prepare(&p.path().join("sub"), BEALS).unwrap();
    assert_eq!(committed(&p, &done, "ci.yml"), "jq: 1.1.0\n");
    assert!(committed(&p, &done, &format!("sub/{PINS_PATH}")).contains("jq = \"1.1.0\""));
    assert!(done.diff.contains("+jq: 1.1.0"), "{}", done.diff);
}
