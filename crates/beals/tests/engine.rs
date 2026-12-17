mod common;

use beals::engine::{Engine, NeedsVars};
use beals::lock::{LOCK_PATH, Lock};
use beals::merge::NoteKind;
use beals::template::{Template, builtin};
use common::{Proj, tpl};

fn set() -> Vec<String> {
    vec!["holder=Test".to_owned()]
}

#[test]
fn two_templates_share_a_json_file_and_repeat_updates_change_nothing() {
    let p = Proj::new();
    let a = tpl(
        "a",
        &[(
            ".claude/settings.json",
            "{\n  \"env\": {\"A\": \"1\"},\n  \"hooks\": {\"Pre\": [{\"_tag\": \"a/g\", \"matcher\": \"Bash\"}]}\n}\n",
        )],
    );
    let b = tpl(
        "b",
        &[(
            ".claude/settings.json",
            "{\n  \"env\": {\"B\": \"2\"},\n  \"hooks\": {\"Pre\": [{\"_tag\": \"b/g\", \"matcher\": \"Read\"}]}\n}\n",
        )],
    );
    let templates = [a, b];
    let engine = Engine {
        templates: &templates,
        version: "0.1.0",
    };

    p.put(&engine.plan_apply(p.path(), "a", &set()).unwrap());
    p.git_init();
    p.commit();
    let plan = engine.plan_apply(p.path(), "b", &set()).unwrap();
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    p.put(&plan);
    p.commit();

    let merged: serde_json::Value = serde_json::from_str(&p.read(".claude/settings.json")).unwrap();
    assert_eq!(merged["env"]["A"], "1");
    assert_eq!(merged["env"]["B"], "2");
    let tags: Vec<_> = merged["hooks"]["Pre"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["_tag"].as_str().unwrap())
        .collect();
    assert_eq!(tags, ["a/g", "b/g"]);

    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
}

#[test]
fn apply_never_overwrites_owned_file() {
    let p = Proj::new();
    p.write("CLAUDE.md", "mine\n");
    let templates = [tpl("a", &[("CLAUDE.md", "template\n")])];
    let engine = Engine {
        templates: &templates,
        version: "0.1.0",
    };

    let plan = engine.plan_apply(p.path(), "a", &set()).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
    let kinds: Vec<_> = plan
        .notes
        .iter()
        .map(|n| (n.kind, n.path.as_str()))
        .collect();
    assert_eq!(kinds, [(NoteKind::Kept, "CLAUDE.md")]);
    assert_eq!(plan.lock.templates["a"].files["CLAUDE.md"], "template\n");

    p.put(&plan);
    assert_eq!(p.read("CLAUDE.md"), "mine\n");
}

#[test]
fn crlf_and_bom_survive_update() {
    let p = Proj::new();
    let v1 = [tpl(
        "a",
        &[
            ("CLAUDE.md", "one\ntwo\nthree\nfour\nfive\n"),
            ("mise.toml", "[env]\nA = \"1\"\nB = \"1\"\n"),
        ],
    )];
    let plan = Engine {
        templates: &v1,
        version: "0.1.0",
    }
    .plan_apply(p.path(), "a", &set())
    .unwrap();
    p.put(&plan);
    // The project converts both files to BOM + CRLF and edits each.
    let crlf = |s: &str| format!("\u{feff}{}", s.replace('\n', "\r\n"));
    p.write("CLAUDE.md", &crlf("one (mine)\ntwo\nthree\nfour\nfive\n"));
    p.write("mise.toml", &crlf("[env]\nA = \"mine\"\nB = \"1\"\n"));
    p.git_init();
    p.commit();

    let v2 = [tpl(
        "a",
        &[
            ("CLAUDE.md", "one\ntwo\nthree\nfour\nfive (template)\n"),
            ("mise.toml", "[env]\nA = \"1\"\nB = \"2\"\n"),
        ],
    )];
    let plan = Engine {
        templates: &v2,
        version: "0.2.0",
    }
    .plan_update(p.path(), None)
    .unwrap();
    assert!(
        plan.notes.iter().all(|n| n.kind != NoteKind::Conflict),
        "{:?}",
        plan.notes
    );
    for (path, mine, theirs) in [
        ("CLAUDE.md", "one (mine)", "five (template)"),
        ("mise.toml", "A = \"mine\"", "B = \"2\""),
    ] {
        let out = &plan.writes[path];
        assert!(out.starts_with('\u{feff}'), "{path}: {out:?}");
        assert!(!out.replace("\r\n", "").contains('\n'), "{path}: {out:?}");
        assert!(
            out.contains(mine) && out.contains(theirs),
            "{path}: {out:?}"
        );
    }
}

#[test]
fn mixed_line_endings_survive_update() {
    let p = Proj::new();
    let v1 = [tpl(
        "a",
        &[
            ("CLAUDE.md", "one\ntwo\nthree\nfour\nfive\n"),
            (".gitignore", "a\nb\nc\nd\n"),
            ("NOTES.md", "A\n\nB\n\nC\n\nD\n"),
        ],
    )];
    let plan = Engine {
        templates: &v1,
        version: "0.1.0",
    }
    .plan_apply(p.path(), "a", &set())
    .unwrap();
    p.put(&plan);
    // Mostly CRLF, and mostly LF.
    p.write("CLAUDE.md", "one\r\ntwo\nthree\r\nfour\r\nfive\n");
    p.write(".gitignore", "a\nb\r\nc\nd\n");
    // Repeated (blank) lines with different endings.
    p.write("NOTES.md", "A\r\n\r\nB\r\n\r\nC\n\nD\n");
    p.git_init();
    p.commit();

    let v2 = [tpl(
        "a",
        &[
            ("CLAUDE.md", "one\ntwo\nthree (template)\nfour\nfive\n"),
            (".gitignore", "a\nb\nc\nd\ne\n"),
            ("NOTES.md", "NEW\n\nA\n\nB\n\nC\n\nD\n"),
        ],
    )];
    let plan = Engine {
        templates: &v2,
        version: "0.2.0",
    }
    .plan_update(p.path(), None)
    .unwrap();
    assert!(
        plan.notes.iter().all(|n| n.kind != NoteKind::Conflict),
        "{:?}",
        plan.notes
    );
    assert_eq!(
        plan.writes["CLAUDE.md"],
        "one\r\ntwo\nthree (template)\r\nfour\r\nfive\n"
    );
    assert_eq!(plan.writes[".gitignore"], "a\nb\r\nc\nd\ne\n");
    assert_eq!(
        plan.writes["NOTES.md"],
        "NEW\r\n\r\nA\r\n\r\nB\r\n\r\nC\n\nD\n"
    );
}

#[test]
fn bad_toml_is_an_error() {
    let p = Proj::new();
    let v1 = [tpl("a", &[("mise.toml", "[env]\nA = \"1\"\n")])];
    let plan = Engine {
        templates: &v1,
        version: "0.1.0",
    }
    .plan_apply(p.path(), "a", &set())
    .unwrap();
    p.put(&plan);
    p.write(
        "mise.toml",
        "[env]\n<<<<<<< yours\nA = \"2\"\n=======\nA = \"3\"\n>>>>>>> template\n",
    );
    p.git_init();
    p.commit();

    let v2 = [tpl("a", &[("mise.toml", "[env]\nA = \"1\"\nB = \"1\"\n")])];
    let err = Engine {
        templates: &v2,
        version: "0.1.0",
    }
    .plan_update(p.path(), None)
    .unwrap_err();
    assert!(format!("{err:#}").contains("mise.toml"), "{err:#}");
}

#[test]
fn old_lock_with_year_updates_cleanly() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    p.put(&engine.plan_apply(p.path(), "rust", &set()).unwrap());
    // A lock from before `edition` existed: it holds `year` and no `edition`.
    let mut lock = Lock::load(p.path()).unwrap().unwrap();
    let vars = &mut lock.templates.get_mut("rust").unwrap().vars;
    vars.remove("edition");
    vars.insert("year".into(), 2026.into());
    p.write(LOCK_PATH, &lock.to_toml().unwrap());
    p.git_init();
    p.commit();

    let plan = engine.plan_update(p.path(), Some("rust")).unwrap();
    let vars = &plan.lock.templates["rust"].vars;
    assert_eq!(vars["edition"].as_str(), Some("2024"));
    assert!(!vars.contains_key("year"), "{vars:?}");
}

#[test]
fn apply_without_holder_in_new_project_lists_problem() {
    let manifest = "[vars.license]
type = \"boolean\"
default = true
[vars.holder]
type = \"string\"
minLength = 1
default_expr = \"''\"
when = \"license\"
";
    let templates = [Template::new("a", manifest, &[("x.jinja", "{{ holder }}\n")]).unwrap()];
    let engine = Engine {
        templates: &templates,
        version: "0.1.0",
    };
    let p = Proj::new();
    let err = engine.plan_apply(p.path(), "a", &[]).unwrap_err();
    let message = format!("{err:#}");
    assert!(message.contains("holder") && message.contains("--set"), "{message}");
    // Passing it fixes the error.
    engine.plan_apply(p.path(), "a", &set()).unwrap();
}

const GUI_TEMPLATE: &str = "x.txt";

/// A template with one boolean `gui` and the file `x.txt`, applied and committed in `p`.
fn applied_gui(p: &Proj) -> [Template; 1] {
    let t = [Template::new(
        "a",
        "[vars]\ngui = false\n",
        &[("x.txt.jinja", "base\n{% if gui %}gui\n{% endif %}")],
    )
    .unwrap()];
    let engine = Engine { templates: &t, version: "0.1.0" };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.git_init();
    p.commit();
    t
}

#[test]
fn update_set_overrides_stored() {
    let p = Proj::new();
    let t = applied_gui(&p);
    let engine = Engine { templates: &t, version: "0.1.0" };
    let set = engine.parse_update_set(None, p.path(), &["gui=true".to_owned()]).unwrap();
    let plan = engine.plan_update_with(p.path(), None, &set).unwrap();
    assert_eq!(plan.writes[GUI_TEMPLATE], "base\ngui\n");
    assert_eq!(plan.lock.templates["a"].vars["gui"].as_bool(), Some(true));
}

#[test]
fn update_set_unknown_name_errors() {
    let p = Proj::new();
    let t = applied_gui(&p);
    let engine = Engine { templates: &t, version: "0.1.0" };
    let err = engine.parse_update_set(None, p.path(), &["nope=1".to_owned()]).unwrap_err();
    let message = format!("{err:#}");
    assert!(message.contains("nope") && message.contains("gui"), "{message}");
    let err = engine.parse_update_set(None, p.path(), &["gui=maybe".to_owned()]).unwrap_err();
    assert!(format!("{err:#}").contains("gui"), "{err:#}");
}

fn with_new_var() -> [Template; 1] {
    [Template::new(
        "a",
        "[vars]\ngui = false\n[vars.name]\ntype = \"string\"\nminLength = 1\n",
        &[("x.txt.jinja", "base\n{{ name }}\n")],
    )
    .unwrap()]
}

#[test]
fn update_new_var_without_default_returns_needs_vars() {
    let p = Proj::new();
    applied_gui(&p);
    let v2 = with_new_var();
    let engine = Engine { templates: &v2, version: "0.1.0" };
    let err = engine.plan_update(p.path(), None).unwrap_err();
    let needs = err.downcast_ref::<NeedsVars>().expect("NeedsVars");
    assert_eq!(needs.template, "a");
    let names: Vec<_> = needs.problems.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["name"]);
    // What the form pre-fills: the stored value is there, the missing one is not.
    assert_eq!(needs.vars["gui"].as_bool(), Some(false));
    assert!(!needs.vars.contains_key("name"));
    assert!(format!("{err:#}").contains("--set"), "{err:#}");
}

#[test]
fn update_new_var_is_fixed_by_set() {
    let p = Proj::new();
    applied_gui(&p);
    let v2 = with_new_var();
    let engine = Engine { templates: &v2, version: "0.1.0" };
    let set = engine.parse_update_set(None, p.path(), &["name=Bob".to_owned()]).unwrap();
    let plan = engine.plan_update_with(p.path(), None, &set).unwrap();
    assert_eq!(plan.writes[GUI_TEMPLATE], "base\nBob\n");
    assert_eq!(plan.lock.templates["a"].vars["name"].as_str(), Some("Bob"));
}

#[test]
fn proposed_vars_are_defaults_over_set_without_validation() {
    let p = Proj::new();
    let v2 = with_new_var();
    let engine = Engine { templates: &v2, version: "0.1.0" };
    // `name=` fails minLength: plan_apply refuses it, the form's starting values keep it.
    let err = engine.plan_apply(p.path(), "a", &["name=".to_owned()]).unwrap_err();
    assert!(format!("{err:#}").contains("name"), "{err:#}");
    let vars = engine.proposed_vars(p.path(), "a", &["name=".to_owned()]).unwrap();
    assert_eq!(vars["name"].as_str(), Some(""));
    let vars = engine.proposed_vars(p.path(), "a", &["gui=true".to_owned()]).unwrap();
    assert_eq!(vars["gui"].as_bool(), Some(true));
    assert!(!vars.contains_key("name"));
    let err = engine.plan_apply_vars(p.path(), "a", vars).unwrap_err();
    assert!(err.downcast_ref::<NeedsVars>().is_some());
}
