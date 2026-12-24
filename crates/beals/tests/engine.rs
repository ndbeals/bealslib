mod common;

use beals::engine::{AllDecisions, Answers, Engine, NeedsVars};
use beals::lock::{LOCK_PATH, Lock};
use beals::merge::{Choice, NoteKind};
use beals::template::{Template, builtin};
use beals::tui::resolve::{ResolveOutcome, Resolver};
use common::{Proj, tpl};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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
            ("TIE.md", "one\ntwo\nthree\nfour\n"),
            ("mise.toml", "[env]\nA = \"1\"\nB = \"1\"\nC = \"1\"\n"),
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
    // As many CRLF as LF lines, as text and as TOML. The line that changes is LF.
    p.write("TIE.md", "one\r\ntwo\nthree\r\nfour\n");
    p.write("mise.toml", "[env]\r\nA = \"1\"\nB = \"1\"\r\nC = \"1\"\n");
    p.git_init();
    p.commit();

    let v2 = [tpl(
        "a",
        &[
            ("CLAUDE.md", "one\ntwo\nthree (template)\nfour\nfive\n"),
            (".gitignore", "a\nb\nc\nd\ne\n"),
            ("NOTES.md", "NEW\n\nA\n\nB\n\nC\n\nD\n"),
            ("TIE.md", "one\ntwo (template)\nthree\nfour\n"),
            ("mise.toml", "[env]\nA = \"2\"\nB = \"1\"\nC = \"1\"\n"),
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
    assert_eq!(
        plan.writes["TIE.md"],
        "one\r\ntwo (template)\r\nthree\r\nfour\n"
    );
    assert_eq!(
        plan.writes["mise.toml"],
        "[env]\r\nA = \"2\"\r\nB = \"1\"\r\nC = \"1\"\n"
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
    assert!(
        message.contains("holder") && message.contains("--set"),
        "{message}"
    );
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
    let engine = Engine {
        templates: &t,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.git_init();
    p.commit();
    t
}

#[test]
fn update_set_overrides_stored() {
    let p = Proj::new();
    let t = applied_gui(&p);
    let engine = Engine {
        templates: &t,
        version: "0.1.0",
    };
    let set = engine
        .parse_update_set(None, p.path(), &["gui=true".to_owned()])
        .unwrap();
    let plan = engine
        .plan_update_with(p.path(), None, &set, &AllDecisions::new())
        .unwrap();
    assert_eq!(plan.writes[GUI_TEMPLATE], "base\ngui\n");
    assert_eq!(plan.lock.templates["a"].vars["gui"].as_bool(), Some(true));
}

#[test]
fn update_set_unknown_name_errors() {
    let p = Proj::new();
    let t = applied_gui(&p);
    let engine = Engine {
        templates: &t,
        version: "0.1.0",
    };
    let err = engine
        .parse_update_set(None, p.path(), &["nope=1".to_owned()])
        .unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.contains("nope") && message.contains("gui"),
        "{message}"
    );
    let err = engine
        .parse_update_set(None, p.path(), &["gui=maybe".to_owned()])
        .unwrap_err();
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
    let engine = Engine {
        templates: &v2,
        version: "0.1.0",
    };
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
    let engine = Engine {
        templates: &v2,
        version: "0.1.0",
    };
    let set = engine
        .parse_update_set(None, p.path(), &["name=Bob".to_owned()])
        .unwrap();
    let plan = engine
        .plan_update_with(p.path(), None, &set, &AllDecisions::new())
        .unwrap();
    assert_eq!(plan.writes[GUI_TEMPLATE], "base\nBob\n");
    assert_eq!(plan.lock.templates["a"].vars["name"].as_str(), Some("Bob"));
}

#[test]
fn proposed_vars_are_defaults_over_set_without_validation() {
    let p = Proj::new();
    let v2 = with_new_var();
    let engine = Engine {
        templates: &v2,
        version: "0.1.0",
    };
    // `name=` fails minLength: plan_apply refuses it, the form's starting values keep it.
    let err = engine
        .plan_apply(p.path(), "a", &["name=".to_owned()])
        .unwrap_err();
    assert!(format!("{err:#}").contains("name"), "{err:#}");
    let vars = engine
        .proposed_vars(p.path(), "a", &["name=".to_owned()], &Answers::new())
        .unwrap();
    assert_eq!(vars["name"].as_str(), Some(""));
    let vars = engine
        .proposed_vars(p.path(), "a", &["gui=true".to_owned()], &Answers::new())
        .unwrap();
    assert_eq!(vars["gui"].as_bool(), Some(true));
    assert!(!vars.contains_key("name"));
    let err = engine
        .plan_apply_vars(p.path(), None, vec![("a".to_owned(), vars)])
        .unwrap_err();
    assert!(err.downcast_ref::<NeedsVars>().is_some());
}

fn plain(name: &str, files: &[(&str, &str)]) -> Template {
    let sources: Vec<(String, &str)> = files
        .iter()
        .map(|(p, s)| (format!("{p}.jinja"), *s))
        .collect();
    let sources: Vec<(&str, &str)> = sources.iter().map(|(p, s)| (p.as_str(), *s)).collect();
    Template::new(name, "[vars]\n", &sources).unwrap()
}

fn decisions(all: &[(&str, &str, Choice)]) -> AllDecisions {
    let mut out = AllDecisions::new();
    for (template, id, choice) in all {
        out.entry((*template).to_owned())
            .or_default()
            .insert((*id).to_owned(), *choice);
    }
    out
}

fn conflict_ids(plan: &beals::engine::Plan) -> Vec<(&str, &str)> {
    plan.conflicts
        .iter()
        .map(|c| (c.template.as_str(), c.conflict.id.as_str()))
        .collect()
}

#[test]
fn an_array_item_goes_only_when_no_template_lists_it() {
    const BOTH: &str = "{\n  \"allow\": [\n    \"x\"\n  ]\n}\n";
    const NONE: &str = "{\n  \"allow\": []\n}\n";
    let p = Proj::new();
    let templates = |a: &str, b: &str| [plain("a", &[("s.json", a)]), plain("b", &[("s.json", b)])];
    let update = |templates: &[Template], version: &str| {
        let engine = Engine { templates, version };
        p.put(&engine.plan_update(p.path(), None).unwrap());
        p.commit();
        p.read("s.json")
    };
    let v1 = templates(BOTH, BOTH);
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.put(&engine.plan_apply(p.path(), "b", &[]).unwrap());
    p.git_init();
    p.commit();
    assert_eq!(update(&templates(NONE, BOTH), "0.2.0"), BOTH);
    assert!(!update(&templates(NONE, NONE), "0.3.0").contains("\"x\""));
}

/// Templates `a` and `b` both own `x.toml` with `k = 1`; the project then sets `k = 9`.
fn two_templates_on_one_key(p: &Proj) {
    let v1 = [
        plain("a", &[("x.toml", "[s]\nk = 1\n")]),
        plain("b", &[("x.toml", "[s]\nk = 1\n")]),
    ];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.put(&engine.plan_apply(p.path(), "b", &[]).unwrap());
    p.write("x.toml", "[s]\nk = 9\n");
    p.git_init();
    p.commit();
}

fn v2_changing_k() -> [Template; 2] {
    [
        plain("a", &[("x.toml", "[s]\nk = 2\n")]),
        plain("b", &[("x.toml", "[s]\nk = 3\n")]),
    ]
}

#[test]
fn decisions_apply_per_template() {
    let p = Proj::new();
    two_templates_on_one_key(&p);
    let v2 = v2_changing_k();
    let engine = Engine {
        templates: &v2,
        version: "0.2.0",
    };
    let none = toml::Table::new();
    let id = "x.toml#s.k";
    let plan = |all: &AllDecisions| engine.plan_update_with(p.path(), None, &none, all).unwrap();

    assert_eq!(
        conflict_ids(&plan(&AllDecisions::new())),
        [("a", id), ("b", id)]
    );
    // a takes its value; b then sees 2 against its own 3 and keeps yours.
    let r = plan(&decisions(&[
        ("a", id, Choice::Template),
        ("b", id, Choice::Yours),
    ]));
    assert_eq!(r.writes["x.toml"], "[s]\nk = 2\n");
    assert!(
        r.notes.iter().all(|n| n.kind != NoteKind::Conflict),
        "{:?}",
        r.notes
    );
    // Swapped: the same ids decide the other way round.
    let r = plan(&decisions(&[
        ("a", id, Choice::Yours),
        ("b", id, Choice::Template),
    ]));
    assert_eq!(r.writes["x.toml"], "[s]\nk = 3\n");
    assert!(
        r.notes.iter().all(|n| n.kind != NoteKind::Conflict),
        "{:?}",
        r.notes
    );
    // Deciding only a leaves b's conflict noted.
    let r = plan(&decisions(&[("a", id, Choice::Yours)]));
    assert_eq!(
        r.notes
            .iter()
            .filter(|n| n.kind == NoteKind::Conflict)
            .count(),
        1
    );
}

#[test]
fn stale_decisions_are_ignored() {
    let p = Proj::new();
    two_templates_on_one_key(&p);
    let v2 = v2_changing_k();
    let engine = Engine {
        templates: &v2,
        version: "0.2.0",
    };
    let none = toml::Table::new();
    let plain_plan = engine
        .plan_update_with(p.path(), None, &none, &AllDecisions::new())
        .unwrap();
    let stale = decisions(&[
        ("a", "x.toml#s.gone", Choice::Template),
        ("a", "other.toml#s.k", Choice::Template),
        ("zzz", "x.toml#s.k", Choice::Template),
    ]);
    let r = engine
        .plan_update_with(p.path(), None, &none, &stale)
        .unwrap();
    assert_eq!(r.writes, plain_plan.writes);
    assert_eq!(r.notes.len(), plain_plan.notes.len());
    assert_eq!(r.conflicts.len(), 2);
}

#[test]
fn crlf_file_keeps_endings_when_hunk_takes_template() {
    let p = Proj::new();
    let body = |two: &str| format!("1\n{two}\n3\n4\n5\n6\n7\n8\n");
    let v1 = [plain("a", &[("CLAUDE.md", &body("2"))])];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.write("CLAUDE.md", &body("mine").replace('\n', "\r\n"));
    p.git_init();
    p.commit();

    let v2 = [plain("a", &[("CLAUDE.md", &body("theirs"))])];
    let engine = Engine {
        templates: &v2,
        version: "0.2.0",
    };
    let none = toml::Table::new();
    let all = decisions(&[("a", "CLAUDE.md#0", Choice::Template)]);
    let plan = engine
        .plan_update_with(p.path(), None, &none, &all)
        .unwrap();
    let text = &plan.writes["CLAUDE.md"];
    assert!(text.contains("theirs"), "{text:?}");
    assert_eq!(
        text.matches("\r\n").count(),
        text.matches('\n').count(),
        "{text:?}"
    );
    assert!(
        plan.notes.iter().all(|n| n.kind != NoteKind::Conflict),
        "{:?}",
        plan.notes
    );
}

#[test]
fn plan_conflicts_list_all_undecided() {
    let p = Proj::new();
    let body = |two: &str| format!("1\n{two}\n3\n4\n5\n6\n7\n8\n");
    let v1 = [plain(
        "a",
        &[("CLAUDE.md", &body("2")), ("x.toml", "k = 1\n")],
    )];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.write("CLAUDE.md", &body("mine"));
    p.write("x.toml", "k = 9\n");
    p.git_init();
    p.commit();
    let v2 = [plain(
        "a",
        &[("CLAUDE.md", &body("theirs")), ("x.toml", "k = 3\n")],
    )];
    let engine = Engine {
        templates: &v2,
        version: "0.2.0",
    };
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert_eq!(
        conflict_ids(&plan),
        [("a", "CLAUDE.md#0"), ("a", "x.toml#k")]
    );
    // Nothing decided: the files are as before this change.
    assert!(plan.writes["CLAUDE.md"].contains("<<<<<<< yours"));
    assert!(!plan.writes.contains_key("x.toml"));
}

#[test]
fn replan_with_resolver_decisions_exits_clean() {
    let p = Proj::new();
    let body = |two: &str| format!("1\n{two}\n3\n4\n5\n6\n7\n8\n");
    let v1 = [plain(
        "a",
        &[("CLAUDE.md", &body("2")), ("x.toml", "k = 1\n")],
    )];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.write("CLAUDE.md", &body("mine"));
    p.write("x.toml", "k = 9\n");
    p.git_init();
    p.commit();
    let v2 = [plain(
        "a",
        &[("CLAUDE.md", &body("theirs")), ("x.toml", "k = 3\n")],
    )];
    let engine = Engine {
        templates: &v2,
        version: "0.2.0",
    };
    let first = engine.plan_update(p.path(), None).unwrap();
    assert!(first.notes.iter().any(|n| n.kind == NoteKind::Conflict));

    // The resolver, as a person would drive it: template for every conflict, then Enter.
    let mut resolver = Resolver::new(first.conflicts.clone(), first.notes.clone());
    let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
    for _ in &first.conflicts {
        assert!(resolver.key(key('t')).is_none());
        assert!(resolver.key(key('n')).is_none());
    }
    let Some(ResolveOutcome::Done(all)) =
        resolver.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
    else {
        panic!("expected Done")
    };
    let none = toml::Table::new();
    let plan = engine
        .plan_update_with(p.path(), None, &none, &all)
        .unwrap();
    assert!(
        plan.notes.iter().all(|n| n.kind != NoteKind::Conflict),
        "{:?}",
        plan.notes
    );
    assert_eq!(plan.writes["CLAUDE.md"], body("theirs"));
    assert_eq!(plan.writes["x.toml"], "k = 3\n");
    // The decisions changed what is written, not what was read.
    plan.ensure_same_files(&first).unwrap();
}

/// Decisions made on one plan must not settle the conflicts of another made from other files.
#[test]
fn decisions_for_a_file_that_changed_meanwhile_are_refused() {
    let body = |two: &str| format!("1\n{two}\n3\n4\n5\n6\n7\n8\n");
    for (changed, change) in [("CLAUDE.md", 0), ("x.toml", 1), (LOCK_PATH, 2)] {
        let p = Proj::new();
        let v1 = [plain(
            "a",
            &[("CLAUDE.md", &body("2")), ("x.toml", "k = 1\n")],
        )];
        let engine = Engine {
            templates: &v1,
            version: "0.1.0",
        };
        p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
        p.write("CLAUDE.md", &body("mine"));
        p.write("x.toml", "k = 9\n");
        p.git_init();
        p.commit();
        let v2 = [plain(
            "a",
            &[("CLAUDE.md", &body("theirs")), ("x.toml", "k = 3\n")],
        )];
        let engine = Engine {
            templates: &v2,
            version: "0.2.0",
        };
        let first = engine.plan_update(p.path(), None).unwrap();
        assert!(!first.conflicts.is_empty());

        // Any edit counts, whether or not it shifts the ids.
        match change {
            0 => p.write("CLAUDE.md", &format!("zero\n{}", body("mine"))),
            1 => std::fs::remove_file(p.path().join("x.toml")).unwrap(),
            _ => p.write(LOCK_PATH, &format!("{}# edited\n", p.read(LOCK_PATH))),
        }
        let none = toml::Table::new();
        let second = engine
            .plan_update_with(p.path(), None, &none, &AllDecisions::new())
            .unwrap();

        let err = format!("{:#}", second.ensure_same_files(&first).unwrap_err());
        assert!(err.contains("nothing written"), "{err}");
        for f in ["CLAUDE.md", "x.toml", LOCK_PATH] {
            assert_eq!(err.contains(f), f == changed, "{f}: {err}");
        }
    }
}

#[test]
fn undecided_conflicts_keep_their_notes_after_the_resolver() {
    let p = Proj::new();
    let body = |two: &str| format!("1\n{two}\n3\n4\n5\n6\n7\n8\n");
    let v1 = [plain(
        "a",
        &[("CLAUDE.md", &body("2")), ("x.toml", "k = 1\n")],
    )];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.write("CLAUDE.md", &body("mine"));
    p.write("x.toml", "k = 9\n");
    p.git_init();
    p.commit();
    let v2 = [plain(
        "a",
        &[("CLAUDE.md", &body("theirs")), ("x.toml", "k = 3\n")],
    )];
    let engine = Engine {
        templates: &v2,
        version: "0.2.0",
    };
    let first = engine.plan_update(p.path(), None).unwrap();
    let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
    let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
    let none = toml::Table::new();
    let conflicts = |plan: &beals::engine::Plan| {
        let mut paths: Vec<_> = plan
            .notes
            .iter()
            .filter(|n| n.kind == NoteKind::Conflict)
            .map(|n| n.path.clone())
            .collect();
        paths.sort();
        paths
    };

    // Enter at once: nothing was decided, so both conflicts still report, as with --no-tui.
    let mut resolver = Resolver::new(first.conflicts.clone(), first.notes.clone());
    let Some(ResolveOutcome::Done(all)) = resolver.key(enter) else {
        panic!("expected Done")
    };
    let plan = engine
        .plan_update_with(p.path(), None, &none, &all)
        .unwrap();
    assert_eq!(conflicts(&plan), ["CLAUDE.md", "x.toml"]);
    assert_eq!(plan.writes.get("CLAUDE.md"), first.writes.get("CLAUDE.md"));
    assert!(!plan.writes.contains_key("x.toml"));

    // Deciding only the key leaves the hunk's conflict.
    let mut resolver = Resolver::new(first.conflicts.clone(), first.notes.clone());
    resolver.key(key('n'));
    resolver.key(key('t'));
    let Some(ResolveOutcome::Done(all)) = resolver.key(enter) else {
        panic!("expected Done")
    };
    let plan = engine
        .plan_update_with(p.path(), None, &none, &all)
        .unwrap();
    assert_eq!(conflicts(&plan), ["CLAUDE.md"]);
    assert_eq!(plan.writes["x.toml"], "k = 3\n");
}

fn gui_template_with_required(extra: &str) -> Template {
    Template::new(
        "a",
        &format!("[vars]\ngui = false\n{extra}"),
        &[("x.txt.jinja", "{{ gui }}\n")],
    )
    .unwrap()
}

#[test]
fn diff_does_not_suggest_a_flag_it_does_not_have() {
    let p = Proj::new();
    applied_gui(&p);
    let v2 = [gui_template_with_required(
        "[vars.name]\ntype = \"string\"\nminLength = 1\n",
    )];
    let engine = Engine {
        templates: &v2,
        version: "0.1.0",
    };
    let err = format!("{:#}", engine.diff(p.path(), None).unwrap_err());
    assert!(
        err.contains("name") && err.contains("beals update --set"),
        "{err}"
    );
    assert!(!err.contains("pass --set"), "{err}");
}

#[test]
fn apply_lists_every_invalid_set_value() {
    let p = Proj::new();
    let t = [gui_template_with_required(
        "[vars.a]\ntype = \"string\"\npattern = \"^x$\"\ndefault = \"x\"\n[vars.b]\ntype = \"integer\"\nminimum = 5\ndefault = 5\n",
    )];
    let engine = Engine {
        templates: &t,
        version: "0.1.0",
    };
    let err = engine
        .plan_apply(p.path(), "a", &["a=y".to_owned(), "b=1".to_owned()])
        .unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.contains("a:") && message.contains("b:") && message.contains("--set"),
        "{message}"
    );
}

#[test]
fn lock_variables_are_written_sorted() {
    let p = Proj::new();
    let t = [Template::new(
        "a",
        "[vars]\nz = 1\na = 2\nm = 3\n",
        &[("x.txt.jinja", "x\n")],
    )
    .unwrap()];
    let engine = Engine {
        templates: &t,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    let lock = p.read(LOCK_PATH);
    let at = |needle: &str| {
        lock.find(needle)
            .unwrap_or_else(|| panic!("{needle} in {lock}"))
    };
    assert!(
        at("a = 2") < at("m = 3") && at("m = 3") < at("z = 1"),
        "{lock}"
    );
}

fn kinds(plan: &beals::engine::Plan) -> Vec<(NoteKind, &str)> {
    plan.notes
        .iter()
        .map(|n| (n.kind, n.path.as_str()))
        .collect()
}

/// Template `a` at 0.1.0 with these files, applied and committed in `p`.
fn applied_files(p: &Proj, files: &[(&str, &str)]) {
    let t = [plain("a", files)];
    let engine = Engine {
        templates: &t,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.git_init();
    p.commit();
}

#[test]
fn update_rows_for_deleted_new_removed_and_unchanged_files() {
    let p = Proj::new();
    applied_files(
        &p,
        &[
            ("same.txt", "same\n"),
            ("gone.txt", "gone\n"),
            ("gone-too.txt", "gone too\n"),
            ("old.txt", "old\n"),
        ],
    );
    std::fs::remove_file(p.path().join("gone.txt")).unwrap();
    std::fs::remove_file(p.path().join("gone-too.txt")).unwrap();
    p.commit();

    let v2 = [plain(
        "a",
        &[
            ("same.txt", "same\n"),
            ("gone.txt", "gone\n"),
            ("gone-too.txt", "gone too, changed\n"),
            ("new.txt", "new\n"),
        ],
    )];
    let plan = Engine {
        templates: &v2,
        version: "0.2.0",
    }
    .plan_update(p.path(), None)
    .unwrap();

    // Only the new file is written; both deleted files stay deleted, the unchanged one is silent
    // and the one the template changed says so. The file the template dropped is reported, kept.
    let written: Vec<_> = plan.writes.keys().map(String::as_str).collect();
    assert_eq!(written, ["new.txt"]);
    assert_eq!(plan.writes["new.txt"], "new\n");
    assert_eq!(
        kinds(&plan),
        [
            (NoteKind::Deleted, "gone-too.txt"),
            (NoteKind::Removed, "old.txt")
        ]
    );
    assert_eq!(p.read("old.txt"), "old\n");
    let files: Vec<_> = plan.lock.templates["a"]
        .files
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(files, ["gone-too.txt", "gone.txt", "new.txt", "same.txt"]);
    assert_eq!(plan.lock.templates["a"].beals, "0.2.0");
}

#[test]
fn a_second_template_never_merges_into_a_file_another_owns() {
    let p = Proj::new();
    let v1 = [
        plain("a", &[("x.txt", "from a\n")]),
        plain("b", &[("x.txt", "from b\n")]),
    ];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &[]).unwrap());
    p.git_init();
    p.commit();

    let plan = engine.plan_apply(p.path(), "b", &[]).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
    assert_eq!(kinds(&plan), [(NoteKind::Skipped, "x.txt")]);
    assert!(
        plan.notes[0].detail.contains("template a owns it"),
        "{:?}",
        plan.notes
    );
    assert_eq!(plan.lock.templates["b"].skipped, ["x.txt"]);
    assert!(plan.lock.templates["b"].files.is_empty());
    p.put(&plan);
    p.commit();
    assert_eq!(p.read("x.txt"), "from a\n");

    // An update keeps it skipped and untouched, even when both templates change the file.
    let v2 = [
        plain("a", &[("x.txt", "from a, v2\n")]),
        plain("b", &[("x.txt", "from b, v2\n")]),
    ];
    let plan = Engine {
        templates: &v2,
        version: "0.2.0",
    }
    .plan_update(p.path(), Some("b"))
    .unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
    assert_eq!(kinds(&plan), [(NoteKind::Skipped, "x.txt")]);
    assert_eq!(plan.lock.templates["b"].skipped, ["x.txt"]);
    assert_eq!(p.read("x.txt"), "from a\n");
}

/// `a` and `b`, of which the one at `from` ships `x.txt` as `text`, given once if `once`.
fn one_ships_x(from: usize, text: &str, once: bool) -> [Template; 2] {
    let manifest = |ships| match ships && once {
        true => "[vars]\n[once]\n\"x.txt\" = true\n",
        false => "[vars]\n",
    };
    ["a", "b"].map(|name| {
        let ships = name == ["a", "b"][from];
        let own = format!("{name}.txt.jinja");
        let mut sources = vec![(own.as_str(), "own\n")];
        sources.extend(ships.then_some(("x.txt.jinja", text)));
        Template::new(name, manifest(ships), &sources).unwrap()
    })
}

/// Both applied and committed in `p`, with `x.txt` as `text` from the template at `from`.
fn x_applied(p: &Proj, from: usize, text: &str, once: bool) {
    let v1 = one_ships_x(from, text, once);
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a,b", &[]).unwrap());
    p.git_init();
    p.commit();
}

/// One template stops shipping the file in the version in which the other starts to, the earlier
/// one or the later one. The file's last render goes with it.
#[test]
fn a_file_that_moves_to_another_template_is_updated_as_before() {
    for from in [0, 1] {
        let p = Proj::new();
        x_applied(&p, from, "1\n2\n3\n", false);
        let v2 = one_ships_x(1 - from, "1\n2\nthree\n", false);
        let engine = Engine {
            templates: &v2,
            version: "0.2.0",
        };
        let plan = engine.plan_update(p.path(), None).unwrap();
        assert_eq!(kinds(&plan), [(NoteKind::Removed, "x.txt")], "{from}");
        assert_eq!(plan.writes["x.txt"], "1\n2\nthree\n", "{from}");
        let owner = &plan.lock.templates[["b", "a"][from]];
        assert!(owner.skipped.is_empty(), "{from}");
        assert_eq!(owner.files["x.txt"], "1\n2\nthree\n", "{from}");

        // The project's own change is merged, not written over.
        p.write("x.txt", "one\n2\n3\n");
        p.commit();
        let plan = engine.plan_update(p.path(), None).unwrap();
        assert_eq!(plan.writes["x.txt"], "one\n2\nthree\n", "{from}");
    }
}

/// `c` drops a JSON file in the version in which `a` and `d` start to ship one half of it each.
#[test]
fn a_json_file_that_two_templates_take_over_keeps_the_items_of_both() {
    let p = Proj::new();
    let hooks = |tags: &[&str]| {
        let items: Vec<String> = tags
            .iter()
            .map(|tag| format!("{{\"_tag\": \"{tag}\", \"m\": 1}}"))
            .collect();
        format!("{{\n  \"hooks\": [{}]\n}}\n", items.join(", "))
    };
    let (both, h1, h2) = (hooks(&["h1", "h2"]), hooks(&["h1"]), hooks(&["h2"]));
    let v1 = [
        plain("a", &[("a.txt", "a\n")]),
        plain("c", &[("c.txt", "c\n"), ("s.json", &both)]),
        plain("d", &[("d.txt", "d\n")]),
    ];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a,c,d", &[]).unwrap());
    p.git_init();
    p.commit();

    let v2 = [
        plain("a", &[("a.txt", "a\n"), ("s.json", &h1)]),
        plain("c", &[("c.txt", "c\n")]),
        plain("d", &[("d.txt", "d\n"), ("s.json", &h2)]),
    ];
    let plan = Engine {
        templates: &v2,
        version: "0.2.0",
    }
    .plan_update(p.path(), None)
    .unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
    assert_eq!(kinds(&plan), [(NoteKind::Removed, "s.json")]);
}

#[test]
fn a_deleted_file_stays_deleted_when_it_moves_to_another_template() {
    for from in [0, 1] {
        for (text, once) in [("x\n", false), ("new\n", false), ("new\n", true)] {
            let p = Proj::new();
            x_applied(&p, from, "x\n", once);
            std::fs::remove_file(p.path().join("x.txt")).unwrap();
            p.commit();
            let v2 = one_ships_x(1 - from, text, once);
            let engine = Engine {
                templates: &v2,
                version: "0.2.0",
            };
            let plan = engine.plan_update(p.path(), None).unwrap();
            assert!(plan.writes.is_empty(), "{from} {text:?} {once}");
        }
    }
}

/// As in a lock written when `a` was updated alone: `b` skipped the file for `a`, which let it go.
#[test]
fn a_skip_ends_once_no_other_template_owns_the_file() {
    let p = Proj::new();
    let v1 = [
        plain("a", &[("x.txt", "from a\n")]),
        plain("b", &[("x.txt", "from b\n")]),
    ];
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a,b", &[]).unwrap());
    p.git_init();
    p.commit();

    let v2 = [
        plain("a", &[("a.txt", "a\n")]),
        plain("b", &[("x.txt", "from b\n")]),
    ];
    let engine = Engine {
        templates: &v2,
        version: "0.2.0",
    };
    p.put(&engine.plan_update(p.path(), Some("a")).unwrap());
    p.commit();
    let lock = Lock::load(p.path()).unwrap().unwrap();
    assert_eq!(lock.templates["b"].skipped, ["x.txt"]);

    let diff = engine.diff(p.path(), None).unwrap();
    assert!(diff.contains("-from b"), "{diff}");
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert_eq!(kinds(&plan), [(NoteKind::Kept, "x.txt")]);
    assert!(plan.lock.templates["b"].skipped.is_empty());
    assert_eq!(plan.lock.templates["b"].files["x.txt"], "from b\n");

    // Such a skip has no render left to compare with, and `a` wrote the file: a missing one was deleted.
    std::fs::remove_file(p.path().join("x.txt")).unwrap();
    p.commit();
    let plan = engine.plan_update(p.path(), None).unwrap();
    assert!(plan.writes.is_empty(), "{:?}", plan.writes);
    assert!(plan.lock.templates["b"].skipped.is_empty());
}

/// The hk templates of v0.3.5 left such a skip: `b` skipped a file that both now ship as the same text.
#[test]
fn a_skip_ends_once_the_templates_ship_the_same_file() {
    let p = Proj::new();
    let both = |a, b| [plain("a", &[("x.txt", a)]), plain("b", &[("x.txt", b)])];
    let v1 = both("from a\n", "from b\n");
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a,b", &[]).unwrap());
    p.git_init();
    p.commit();

    let v2 = both("same\n", "same\n");
    let plan = Engine {
        templates: &v2,
        version: "0.2.0",
    }
    .plan_update(p.path(), None)
    .unwrap();
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    assert_eq!(plan.writes["x.txt"], "same\n");
    assert!(plan.lock.templates["b"].skipped.is_empty());
    assert_eq!(plan.lock.templates["b"].files["x.txt"], "same\n");
}

#[test]
fn templates_that_ship_the_same_file_share_it() {
    let p = Proj::new();
    let both = |text| {
        [
            plain("a", &[("x.txt", text)]),
            plain("b", &[("x.txt", text)]),
        ]
    };
    let v1 = both("1\n2\n3\n");
    let engine = Engine {
        templates: &v1,
        version: "0.1.0",
    };
    p.git_init();
    for name in ["a", "b"] {
        let plan = engine.plan_apply(p.path(), name, &[]).unwrap();
        assert!(plan.notes.is_empty(), "{name}: {:?}", plan.notes);
        p.put(&plan);
        p.commit();
    }

    // The project's own change is merged once, and conflicts once.
    let v2 = both("1\n2\nthree\n");
    let update = || {
        let engine = Engine {
            templates: &v2,
            version: "0.2.0",
        };
        engine.plan_update(p.path(), None).unwrap()
    };
    p.write("x.txt", "1\n2\nmine\n");
    assert_eq!(update().conflicts.len(), 1);
    p.write("x.txt", "one\n2\n3\n");
    let plan = update();
    assert_eq!(plan.writes["x.txt"], "one\n2\nthree\n");
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    p.put(&plan);
    assert!(update().writes.is_empty());
}

#[test]
fn refusals_say_why() {
    let p = Proj::new();
    let templates = [tpl("a", &[("x.txt", "x\n")])];
    let engine = |version| Engine {
        templates: &templates,
        version,
    };
    let message = |e: anyhow::Error| format!("{e:#}");

    let err = engine("0.1.0")
        .plan_apply(p.path(), "nope", &set())
        .unwrap_err();
    assert_eq!(message(err), "unknown template nope (known: a)");
    let err = engine("0.1.0")
        .plan_apply(p.path(), "a", &["nope=1".to_owned()])
        .unwrap_err();
    let text = message(err);
    assert!(
        text.starts_with("unknown variable nope (known: gui"),
        "{text}"
    );

    let err = engine("0.1.0").plan_update(p.path(), None).unwrap_err();
    assert!(message(err).contains("is not in a git work tree; update needs one"));
    p.git_init();
    let err = engine("0.1.0").plan_update(p.path(), None).unwrap_err();
    let text = message(err);
    assert!(
        text.contains("has no .config/beals.lock; use apply"),
        "{text}"
    );

    p.put(&engine("0.2.0").plan_apply(p.path(), "a", &set()).unwrap());
    p.commit();
    let err = engine("0.2.0")
        .plan_apply(p.path(), "a", &set())
        .unwrap_err();
    assert_eq!(message(err), "a is already applied; use update");
    // Written by a newer beals: refused by every way in.
    for err in [
        engine("0.1.0").plan_update(p.path(), None).unwrap_err(),
        engine("0.1.0")
            .plan_apply(p.path(), "a", &set())
            .unwrap_err(),
        engine("0.1.0").diff(p.path(), None).unwrap_err(),
    ] {
        let text = message(err);
        assert!(
            text.contains("a was last written by beals 0.2.0, newer than this beals 0.1.0"),
            "{text}"
        );
    }
}
