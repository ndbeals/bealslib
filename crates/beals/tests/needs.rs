//! Templates that need others, and what only one template may write.

mod common;

use beals::engine::{AllDecisions, Engine, Plan};
use beals::merge::{Choice, NoteKind};
use beals::template::Template;
use common::Proj;

fn t(name: &str, manifest: &str, files: &[(&str, &str)]) -> Template {
    let sources: Vec<(String, &str)> = files
        .iter()
        .map(|(path, text)| (format!("{path}.jinja"), *text))
        .collect();
    let sources: Vec<(&str, &str)> = sources.iter().map(|(p, s)| (p.as_str(), *s)).collect();
    Template::new(name, &format!("{manifest}\n[vars]\n"), &sources).unwrap()
}

fn engine(templates: &[Template]) -> Engine<'_> {
    Engine {
        templates,
        version: "0.1.0",
    }
}

fn error<T>(result: anyhow::Result<T>) -> String {
    format!("{:#}", result.err().expect("it works"))
}

fn notes(plan: &Plan) -> Vec<String> {
    let notes = plan.notes.iter();
    notes
        .map(|n| format!("{:?} {}: {}", n.kind, n.path, n.detail))
        .collect()
}

const HOOKS: &str = "[tasks.hooks]\n# How.\nrun = \"old\"\n";
/// One key more than the others, as `path-guard` had.
const MORE_HOOKS: &str =
    "[tasks.hooks]\n# How.\nrun = \"old\"\nrun_windows = \"old\"\n\n[tasks.z]\nrun = \"z\"\n";

/// `a`, `b` and `z` each with a copy of what `m` claims later.
fn before() -> [Template; 3] {
    let pinned = |hooks: &str| format!("[tools]\n# The tool.\nm = \"1\"\n\n{hooks}");
    [
        t("a", "", &[("m.toml", &pinned(HOOKS)), ("m.pkl", "old\n")]),
        t("b", "", &[("m.toml", &pinned(HOOKS)), ("m.pkl", "old\n")]),
        t(
            "z",
            "",
            &[("m.toml", &pinned(MORE_HOOKS)), ("m.pkl", "old\n")],
        ),
    ]
}

fn owner() -> Template {
    t(
        "m",
        "[claims]\n\"m.pkl\" = true\n\"m.toml\" = [\"tools.m\", \"tasks.hooks\"]",
        &[
            ("m.pkl", "new\n"),
            (
                "m.toml",
                "[tools]\n# The tool.\nm = \"2\"\n\n[tasks.hooks]\ndepends = [\"hooks:*\"]\n",
            ),
        ],
    )
}

fn after() -> [Template; 4] {
    let needs = "needs = [\"m\"]";
    [
        t("a", needs, &[("m.toml", "[tools]\na = \"1\"\n")]),
        t("b", needs, &[("m.toml", "[tools]\nb = \"1\"\n")]),
        owner(),
        t("z", needs, &[("m.toml", "[tasks.z]\nrun = \"z\"\n")]),
    ]
}

/// A project with the templates of [`before`], and then `edit`ed.
fn project(edit: impl FnOnce(&Proj)) -> Proj {
    let p = Proj::new();
    p.put(
        &engine(&before())
            .plan_apply(p.path(), "a,b,z", &[])
            .unwrap(),
    );
    edit(&p);
    p.git_init();
    p.commit();
    p
}

#[test]
fn apply_adds_what_is_needed_first_and_once() {
    let templates = [
        t("a", "needs = [\"m\", \"n\"]", &[("a", "a\n")]),
        t("b", "needs = [\"m\"]", &[("b", "b\n")]),
        t("m", "needs = [\"n\"]", &[("m", "m\n")]),
        t("n", "", &[("n", "n\n")]),
    ];
    let p = Proj::new();
    let e = engine(&templates);
    let plan = e.plan_apply(p.path(), "a,b", &[]).unwrap();
    assert_eq!(plan.writes.len(), 4);
    assert_eq!(
        notes(&plan),
        ["Added n: needed by a, m", "Added m: needed by a, b"]
    );
    // One that the project has is left alone.
    let p = Proj::new();
    p.put(&e.plan_apply(p.path(), "m", &[]).unwrap());
    let plan = e.plan_apply(p.path(), "b", &[]).unwrap();
    assert_eq!(plan.writes.keys().collect::<Vec<_>>(), ["b"]);
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
}

#[test]
fn a_circle_and_an_unknown_name_are_errors() {
    let p = Proj::new();
    let templates = [
        t("a", "needs = [\"b\"]", &[]),
        t("b", "needs = [\"a\"]", &[]),
        t("c", "needs = [\"x\"]", &[]),
    ];
    let e = engine(&templates);
    let circle = error(e.plan_apply(p.path(), "a", &[]));
    assert!(circle.contains("a -> b -> a"), "{circle}");
    let unknown = error(e.plan_apply(p.path(), "c", &[]));
    assert!(unknown.contains("c needs x"), "{unknown}");
}

#[test]
fn only_the_claimer_may_write_what_it_claims() {
    let p = Proj::new();
    for (path, text, named) in [
        ("m.pkl", "mine\n", "a writes m.pkl,"),
        ("m.toml", "tools.m = \"3\"\n", "a writes tools.m in m.toml,"),
        (
            "m.toml",
            "[tasks.hooks.env]\nX = \"1\"\n",
            "a writes tasks.hooks in m.toml,",
        ),
    ] {
        // Whether or not the project has `m`.
        let templates = [t("a", "", &[(path, text)]), owner()];
        let e = error(engine(&templates).plan_apply(p.path(), "a", &[]));
        assert!(
            e.contains(named) && e.contains("put \"m\" in its needs"),
            "{e}"
        );
    }
    let templates = [
        t("a", "", &[("m.toml", "[tools]\nother = \"1\"\n")]),
        owner(),
    ];
    engine(&templates).plan_apply(p.path(), "a,m", &[]).unwrap();
}

#[test]
fn an_update_hands_over_what_nobody_edited() {
    let p = project(|_| ());
    let templates = after();
    let e = engine(&templates);
    let needed = e.needed_by_update(p.path(), None).unwrap();
    assert_eq!(
        needed,
        [("m".to_owned(), ["a", "b", "z"].map(str::to_owned).to_vec())]
    );

    let plan = e.plan_update(p.path(), None).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    assert_eq!(notes(&plan), ["Added m: needed by a, b, z"]);
    assert_eq!(plan.writes["m.pkl"], "new\n");
    let toml = &plan.writes["m.toml"];
    let got: toml::Table = toml.parse().unwrap();
    let want = "[tools]\nm = \"2\"\na = \"1\"\nb = \"1\"\n[tasks]\nhooks.depends = [\"hooks:*\"]\nz.run = \"z\"\n";
    assert_eq!(got, want.parse().unwrap(), "{toml}");

    p.put(&plan);
    p.commit();
    let again = e.plan_update(p.path(), None).unwrap();
    assert!(
        again.writes.is_empty() && again.notes.is_empty(),
        "{again:?}"
    );
    assert!(e.needed_by_update(p.path(), None).unwrap().is_empty());
}

#[test]
fn an_edited_key_is_one_conflict() {
    let p = project(|p| {
        let text = p.read("m.toml");
        p.write(
            "m.toml",
            &text.replacen("run = \"old\"", "run = \"mine\"", 1),
        );
    });
    let templates = after();
    let e = engine(&templates);
    let id = "m.toml#tasks.hooks";
    let decided = |choice| {
        let decisions = [("m".to_owned(), [(id.to_owned(), choice)].into())];
        let decisions = AllDecisions::from(decisions);
        let set = toml::Table::new();
        let plan = e
            .plan_update_with(p.path(), None, &set, &decisions)
            .unwrap();
        let ids: Vec<&str> = plan.conflicts.iter().map(|c| &*c.conflict.id).collect();
        assert_eq!(ids, [id]);
        let open = plan.notes.iter().any(|n| n.kind == NoteKind::Conflict);
        let toml: toml::Table = plan.writes["m.toml"].parse().unwrap();
        // The other key is not held up.
        assert_eq!(toml["tools"]["m"].as_str(), Some("2"));
        (toml["tasks"]["hooks"].to_string(), open)
    };
    let mine = "{ run = \"mine\", run_windows = \"old\" }";
    assert_eq!(decided(Choice::Leave), (mine.to_owned(), true));
    assert_eq!(decided(Choice::Yours), (mine.to_owned(), false));
    let theirs = "{ depends = [\"hooks:*\"] }";
    assert_eq!(decided(Choice::Template), (theirs.to_owned(), false));
}

#[test]
fn what_the_project_deleted_is_not_brought_back() {
    let p = project(|p| {
        std::fs::remove_file(p.path().join("m.pkl")).unwrap();
        p.write("m.toml", "[tasks.z]\nrun = \"z\"\n");
    });
    let templates = after();
    let plan = engine(&templates).plan_update(p.path(), None).unwrap();
    assert!(!plan.writes.contains_key("m.pkl"));
    let toml: toml::Table = plan.writes["m.toml"].parse().unwrap();
    let want = "tools.a = \"1\"\ntools.b = \"1\"\ntasks.z.run = \"z\"\n";
    assert_eq!(toml, want.parse().unwrap());
    let kinds: Vec<NoteKind> = plan.notes.iter().map(|n| n.kind).collect();
    use NoteKind::{Added, Deleted};
    assert_eq!(
        kinds,
        [Added, Deleted, Deleted, Deleted],
        "{:?}",
        plan.notes
    );

    // Nor the file with the keys, if that is gone.
    let p = project(|p| std::fs::remove_file(p.path().join("m.toml")).unwrap());
    let templates = [
        t("a", "needs = [\"m\"]", &[]),
        t("b", "", &[]),
        owner(),
        t("z", "", &[]),
    ];
    let plan = engine(&templates).plan_update(p.path(), None).unwrap();
    assert!(!plan.writes.contains_key("m.toml"), "{:?}", plan.writes);
}

#[test]
fn a_comment_that_goes_along_is_reported() {
    let p = project(|p| {
        let text = p.read("m.toml");
        p.write("m.toml", &text.replacen("# How.", "# Mine.", 1));
    });
    let templates = after();
    let plan = engine(&templates).plan_update(p.path(), None).unwrap();
    let kept = plan.notes.iter().filter(|n| n.kind == NoteKind::Kept);
    let kept: Vec<&str> = kept.map(|n| n.detail.as_str()).collect();
    assert_eq!(
        kept,
        ["a comment of yours went with a value the template replaced"]
    );
}

#[test]
fn only_a_full_update_hands_over() {
    let p = project(|_| ());
    let mut templates = Vec::from(after());
    let e = error(engine(&templates).plan_update(p.path(), Some("a")));
    assert!(e.contains("a now needs the m template"), "{e}");
    let e = error(engine(&templates).plan_apply(p.path(), "m", &[]));
    assert!(
        e.contains("a still has m.pkl") && e.contains("beals update"),
        "{e}"
    );
    templates.push(t("new", "needs = [\"m\"]", &[]));
    let e = error(engine(&templates).plan_apply(p.path(), "new", &[]));
    assert!(e.contains("a still has m.pkl"), "{e}");
}
