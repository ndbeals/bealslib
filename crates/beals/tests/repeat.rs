//! Folders rendered once for each name in a list, and variables in paths.

mod common;

use beals::engine::{Engine, NeedsVars, Plan, execute};
use beals::flow::update;
use beals::lock::Lock;
use beals::merge::NoteKind;
use beals::template::Template;
use common::Proj;

const VARS: &str = r#"
[vars]
mods = []
bins = []
pattern = "{{ project_name }}-{{ m }}"
"#;
const REPEAT: &str = r#"
[[repeat]]
folder = "src/{{ full }}"
lists = ["bins", "mods"]
item = "m"
name = "full"
pattern = "pattern"
"#;
const FILES: [(&str, &str); 4] = [
    ("top.txt.jinja", "top\n"),
    ("src/{{ full }}/a.toml.jinja", "name = \"{{ full }}\"\n"),
    (
        "src/{{ full }}/{{ m }}/bin.txt.jinja",
        "{% if m in bins %}bin{% endif %}\n",
    ),
    (
        "src/{{ full }}/mod.txt.jinja",
        "{% if m in mods %}mod{% endif %}\n",
    ),
];

fn template() -> Template {
    Template::new("t", &format!("{VARS}{REPEAT}"), &FILES).unwrap()
}

fn engine(templates: &[Template]) -> Engine<'_> {
    Engine {
        templates,
        version: "0.1.0",
    }
}

fn apply(p: &Proj, templates: &[Template], set: &[&str]) -> anyhow::Result<Plan> {
    let mut all = vec!["project_name=app".to_owned()];
    all.extend(set.iter().map(|s| (*s).to_owned()));
    engine(templates).plan_apply(p.path(), "t", &all)
}

fn paths(plan: &Plan) -> Vec<&str> {
    plan.writes.keys().map(String::as_str).collect()
}

fn error(result: anyhow::Result<Plan>) -> String {
    format!("{:#}", result.expect_err("should fail"))
}

#[test]
fn each_name_gets_the_folder_once() {
    let p = Proj::new();
    let plan = apply(&p, &[template()], &["bins=app, cli", "mods=core,app,"]).unwrap();
    assert_eq!(
        paths(&plan),
        [
            "src/app-cli/a.toml",
            "src/app-cli/cli/bin.txt",
            "src/app-core/a.toml",
            "src/app-core/mod.txt",
            "src/app/a.toml",
            "src/app/app/bin.txt",
            "src/app/mod.txt",
            "top.txt",
        ]
    );
    assert_eq!(plan.writes["src/app-cli/a.toml"], "name = \"app-cli\"\n");
    let lock = plan.lock.to_toml().unwrap();
    assert!(lock.contains(r#"bins = ["app", "cli"]"#), "{lock}");
    assert!(!lock.contains("src/"), "{lock}");
}

#[test]
fn blank_lists_make_nothing_and_need_no_name() {
    let p = Proj::new();
    let templates = [template()];
    let dir = p.path().join("1 bad name");
    let plan = engine(&templates).plan_apply(&dir, "t", &[]).unwrap();
    assert_eq!(paths(&plan), ["top.txt"]);
    let set = ["mods=core".to_owned()];
    let e = engine(&templates).plan_apply(&dir, "t", &set).unwrap_err();
    let needs = e.downcast::<NeedsVars>().unwrap();
    assert_eq!(needs.problems[0].name, "project_name");
}

#[test]
fn the_pattern_can_be_changed() {
    let p = Proj::new();
    let plan = apply(&p, &[template()], &["mods=core", "pattern={{ m }}"]).unwrap();
    assert!(plan.writes.contains_key("src/core/a.toml"));
}

#[test]
fn bad_names_and_patterns_are_errors() {
    let p = Proj::new();
    for (set, want) in [
        (&["mods=Core,core"][..], "both give the name"),
        (&["mods=a,b", "pattern=x"], "both give the name x"),
        (&["mods=a", "pattern={{ nope }}"], "variable pattern"),
        (&["mods=a", "pattern={{ m"], "variable pattern"),
        (&["mods=a", "pattern=../{{ m }}"], "../a"),
        (&["mods=con", "pattern={{ m }}"], "con"),
        // Its name does not go through the pattern, but the lock keeps the pattern.
        (&["mods=app", "pattern={{ m"], "variable pattern"),
        (&["mods=a b"], "app-a b"),
    ] {
        let e = error(apply(&p, &[template()], set));
        assert!(e.contains(want), "{set:?}: {e}");
    }
}

#[test]
fn a_folder_that_is_not_empty_is_left_alone() {
    let p = Proj::new();
    p.write("src/app-core/mine.txt", "mine\n");
    std::fs::create_dir_all(p.path().join("src/app-ipc")).unwrap();
    let plan = apply(&p, &[template()], &["mods=core,ipc"]).unwrap();
    assert_eq!(
        paths(&plan),
        ["src/app-ipc/a.toml", "src/app-ipc/mod.txt", "top.txt"]
    );
    let note = &plan.notes[0];
    assert_eq!(
        (note.kind, note.path.as_str()),
        (NoteKind::Kept, "src/app-core")
    );
    execute(&beals::engine::DISK, p.path(), &plan).unwrap();
    assert_eq!(p.read("src/app-ipc/mod.txt"), "mod");
}

#[test]
fn update_and_diff_never_touch_them() {
    let p = Proj::new();
    let templates = [template()];
    p.git_init();
    p.put(&apply(&p, &templates, &["mods=core,ipc,ui"]).unwrap());
    p.write("src/app-core/a.toml", "name = \"edited\"\n");
    std::fs::remove_dir_all(p.path().join("src/app-ipc")).unwrap();
    std::fs::rename(p.path().join("src/app-ui"), p.path().join("src/gui")).unwrap();
    p.commit();

    let mut newer = template();
    let source = newer.files.get_mut("src/{{ full }}/a.toml").unwrap();
    *source = "name = \"new\"\n".into();
    let newer = [newer];
    let e = engine(&newer);
    let set = "project_name = \"other\"".parse().unwrap();
    let plan = e
        .plan_update_with(p.path(), None, &set, &std::collections::BTreeMap::new())
        .unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    let stored = &plan.lock.templates["t"].vars["mods"];
    assert_eq!(stored.as_array().unwrap().len(), 3);
    assert_eq!(e.diff(p.path(), None).unwrap(), "");
}

#[test]
fn update_refuses_to_set_them_and_does_not_check_them() {
    let p = Proj::new();
    let templates = [template()];
    p.git_init();
    p.put(&apply(&p, &templates, &["mods=core"]).unwrap());
    for pair in ["mods=core,ipc", "pattern={{ m }}"] {
        let set = [pair.to_owned()];
        let e = error(update(
            &engine(&templates),
            p.path(),
            None,
            &set,
            None,
            false,
        ));
        assert!(e.contains("only apply") && e.contains("cargo new"), "{e}");
    }
    // A newer template that no longer allows the stored names.
    let strict = "
[vars]
bins = []
pattern = \"\"
[vars.mods]
type = \"array\"
items.pattern = \"^x\"
";
    let strict = [Template::new("t", &format!("{strict}{REPEAT}"), &FILES).unwrap()];
    let plan = engine(&strict).plan_update(p.path(), None).unwrap();
    assert_eq!(
        plan.lock.templates["t"].vars["mods"],
        toml::Value::from(vec!["core"])
    );
}

#[test]
fn a_lock_from_before_the_lists_updates_with_no_new_folders() {
    let p = Proj::new();
    p.git_init();
    let old = [Template::new("t", "[vars]\n", &FILES[..1]).unwrap()];
    p.put(&apply(&p, &old, &[]).unwrap());
    assert!(
        Lock::load(p.path()).unwrap().unwrap().templates["t"]
            .vars
            .is_empty()
    );
    let new = [template()];
    let plan = engine(&new).plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty() && plan.notes.is_empty(), "{plan:?}");
}

#[test]
fn an_ordinary_path_can_hold_variables() {
    let p = Proj::new();
    p.git_init();
    let vars = "[vars]\ndir = \"one\"\nother = \"b\"\n";
    let files = [
        ("{{ dir }}/{{ project_name }}.txt.jinja", "x\n"),
        ("one/{{ other }}.txt.jinja", "y\n"),
    ];
    let t = [Template::new("t", vars, &files).unwrap()];
    let plan = apply(&p, &t, &[]).unwrap();
    assert_eq!(paths(&plan), ["one/app.txt", "one/b.txt"]);
    let e = error(apply(&p, &t, &["other=APP"]));
    assert!(e.contains("two files get the path"), "{e}");
    let e = error(apply(&p, &t, &["dir=.."]));
    assert!(e.contains("not a plain path"), "{e}");

    p.put(&plan);
    let set = "dir = \"two\"".parse().unwrap();
    let plan = engine(&t)
        .plan_update_with(p.path(), None, &set, &std::collections::BTreeMap::new())
        .unwrap();
    assert_eq!(paths(&plan), ["two/app.txt"]);
    assert_eq!(plan.notes[0].kind, NoteKind::Removed);
}

#[test]
fn a_bad_repeat_is_a_manifest_error() {
    for (from, to, want) in [
        ("lists = [\"bins\", \"mods\"]", "lists = []", "non-empty"),
        ("\"mods\"]", "\"pattern\"]", "not an array variable"),
        (
            "pattern = \"pattern\"",
            "pattern = \"mods\"",
            "not a string variable",
        ),
        ("item = \"m\"", "item = \"mods\"", "already a variable"),
        ("item = \"m\"", "item = \"full\"", "item and name"),
        ("name = \"full\"", "name = \"other\"", "does not hold other"),
        ("item = \"m\"", "item = \"m\"\nmore = 1", "unknown key more"),
        (
            "folder = \"src/{{ full }}\"",
            "folder = \"x/{{ full }}\"",
            "no file is in",
        ),
    ] {
        let repeat = REPEAT.replace(from, to);
        assert_ne!(repeat, REPEAT, "{from}");
        let e = Template::new("t", &format!("{VARS}{repeat}"), &FILES).err();
        let e = format!("{:#}", e.unwrap_or_else(|| panic!("{to} should fail")));
        assert!(e.contains(want), "{to}: {e}");
    }
}

#[test]
fn a_second_template_shares_the_lists_only_within_one_apply() {
    let second = Template::new("u", &format!("{VARS}{REPEAT}"), &FILES).unwrap();
    let mut upper = Template::new("v", &format!("{VARS}{REPEAT}"), &FILES).unwrap();
    upper.repeats[0].folder = "SRC/{{ full }}".into();
    upper.files = upper
        .files
        .into_iter()
        .map(|(path, text)| (path.replace("src/", "SRC/"), text))
        .collect();
    let templates = [template(), second, upper];
    let e = engine(&templates);
    let set = ["project_name=app", "mods=core"].map(str::to_owned);

    // Together: one answer, and the folder is the first template's, also if only the case differs.
    let p = Proj::new();
    let plan = e.plan_apply(p.path(), "t,u,v", &set).unwrap();
    assert_eq!(
        paths(&plan),
        ["src/app-core/a.toml", "src/app-core/mod.txt", "top.txt"]
    );
    let kept = plan.notes.iter().filter(|n| n.kind == NoteKind::Kept);
    assert_eq!(kept.count(), 2, "{:?}", plan.notes);

    // Later: a folder deleted since does not come back.
    p.put(&e.plan_apply(p.path(), "t", &set).unwrap());
    std::fs::remove_dir_all(p.path().join("src")).unwrap();
    let plan = e.plan_apply(p.path(), "u", &[]).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
}

/// `rust` makes the crate `app-foo` of its program `foo`, so `release` must not build `foo`.
#[test]
fn a_list_of_folders_is_no_answer_for_another_template() {
    let user = "[vars.mods]\ntype = \"array\"\ndefault = [\"own\"]\n";
    let templates = [
        template(),
        Template::new("user", user, &[("u.txt.jinja", "{{ mods | join(' ') }}\n")]).unwrap(),
    ];
    let e = engine(&templates);
    let p = Proj::new();
    p.put(
        &e.plan_apply(
            p.path(),
            "t",
            &["project_name=app", "mods=core"].map(str::to_owned),
        )
        .unwrap(),
    );
    let plan = e.plan_apply(p.path(), "user", &[]).unwrap();
    assert_eq!(plan.writes["u.txt"], "own\n");
}
