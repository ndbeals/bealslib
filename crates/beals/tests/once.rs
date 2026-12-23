mod common;

use beals::engine::{Engine, Plan};
use beals::template::{Template, builtin};
use common::Proj;

const MANIFEST: &str = r#"
[vars]

[once]
"NOTES.md" = true
"own.toml" = true
"c.toml" = ["pkg.version", "seed"]
"s.json" = ["a.\"x.y\""]
"#;

fn template(files: &[(&str, &str)]) -> [Template; 1] {
    let all = ["NOTES.md", "own.toml", "c.toml", "s.json"].map(|path| {
        let text = files.iter().find(|(p, _)| *p == path);
        (format!("{path}.jinja"), text.map_or("", |(_, text)| text))
    });
    let sources: Vec<(&str, &str)> = all.iter().map(|(p, s)| (p.as_str(), *s)).collect();
    [Template::new("a", MANIFEST, &sources).unwrap()]
}

fn engine(templates: &[Template]) -> Engine<'_> {
    Engine {
        templates,
        version: "0.1.0",
    }
}

fn applied(templates: &[Template]) -> Proj {
    let p = Proj::new();
    p.put(&engine(templates).plan_apply(p.path(), "a", &[]).unwrap());
    p.git_init();
    p.commit();
    p
}

fn update(p: &Proj, templates: &[Template]) -> Plan {
    engine(templates).plan_update(p.path(), None).unwrap()
}

fn mine(p: &Proj, templates: &[Template]) -> String {
    engine(templates).diff(p.path(), None).unwrap()
}

const V1: [(&str, &str); 4] = [
    ("NOTES.md", "fill in\n"),
    ("own.toml", "k = 1\n"),
    (
        "c.toml",
        "[pkg]\nversion = \"0.1.0\"\nedition = 1\n\n[seed]\nx = 1\n",
    ),
    ("s.json", "{\n  \"a\": {\"x.y\": 1, \"z\": 1}\n}\n"),
];
const V2: [(&str, &str); 4] = [
    ("NOTES.md", "fill this in\n"),
    ("own.toml", "k = 2\n"),
    (
        "c.toml",
        "[pkg]\nversion = \"0.2.0\"\nedition = 2\n\n[seed]\nx = 2\ny = 2\n",
    ),
    ("s.json", "{\n  \"a\": {\"x.y\": 2, \"z\": 2}\n}\n"),
];

#[test]
fn what_was_given_once_is_neither_shown_nor_updated() {
    let (v1, v2) = (template(&V1), template(&V2));
    let p = applied(&v1);
    assert_eq!(mine(&p, &v1), "");
    p.write("NOTES.md", "my notes\n");
    p.write("own.toml", "mine = true\n");
    p.write(
        "c.toml",
        "[pkg]\nversion = \"0.3.5\"\nedition = 1\n\n[seed]\nx = 9\n",
    );
    p.write("s.json", "{\n  \"a\": {\"x.y\": 9, \"z\": 1}\n}\n");
    p.commit();
    assert_eq!(mine(&p, &v1), "");

    let plan = update(&p, &v2);
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    let written: Vec<&str> = plan.writes.keys().map(String::as_str).collect();
    assert_eq!(written, ["c.toml", "s.json"]);
    assert_eq!(
        plan.writes["c.toml"],
        "[pkg]\nversion = \"0.3.5\"\nedition = 2\n\n[seed]\nx = 9\n"
    );
    let json: serde_json::Value = serde_json::from_str(&plan.writes["s.json"]).unwrap();
    assert_eq!(json, serde_json::json!({"a": {"x.y": 9, "z": 2}}));
    // Other changes still show.
    p.put(&plan);
    p.write(
        "c.toml",
        &p.read("c.toml").replace("edition = 2", "edition = 3"),
    );
    let diff = mine(&p, &v2);
    assert!(diff.contains("+edition = 3"), "{diff}");
    assert!(!diff.contains("-version"), "{diff}");
}

#[test]
fn an_unedited_value_stays_too() {
    let p = applied(&template(&V1));
    let plan = update(&p, &template(&V2));
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    assert!(!plan.writes.contains_key("NOTES.md"));
    assert!(!plan.writes.contains_key("own.toml"));
    assert!(plan.writes["c.toml"].contains("version = \"0.1.0\""));
}

#[test]
fn deleted_ones_do_not_come_back() {
    let (v1, v2) = (template(&V1), template(&V2));
    let p = applied(&v1);
    std::fs::remove_file(p.path().join("NOTES.md")).unwrap();
    std::fs::remove_file(p.path().join("own.toml")).unwrap();
    p.write("c.toml", "[pkg]\nedition = 1\n");
    p.write("s.json", "{\n  \"a\": {\"z\": 1}\n}\n");
    p.commit();
    assert_eq!(mine(&p, &v1), "");
    let plan = update(&p, &v2);
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    assert_eq!(plan.writes["c.toml"], "[pkg]\nedition = 2\n");
    assert!(!plan.writes["s.json"].contains("x.y"));
    assert_eq!(plan.writes.len(), 2);
}

#[test]
fn a_project_without_them_gets_them() {
    let bare = [
        ("c.toml", "[pkg]\nedition = 1\n"),
        ("s.json", "{\"a\": {\"z\": 1}}\n"),
    ];
    let v1 = template(&V1);
    let p = applied(&template(&bare));
    let diff = mine(&p, &v1);
    for missing in ["-fill in", "-k = 1", "-version", "-[seed]", "x.y"] {
        assert!(diff.contains(missing), "{missing}: {diff}");
    }
    p.put(&update(&p, &v1));
    assert_eq!(p.read("NOTES.md"), "fill in\n");
    assert_eq!(p.read("own.toml"), "k = 1\n");
    assert!(p.read("c.toml").contains("version = \"0.1.0\""));
    assert!(p.read("c.toml").contains("[seed]\nx = 1"));
    assert!(p.read("s.json").contains("x.y"));
}

#[test]
fn apply_leaves_what_the_project_has() {
    let v1 = template(&V1);
    let p = Proj::new();
    p.write("own.toml", "mine = true\n");
    p.write("c.toml", "[pkg]\nversion = \"9.0.0\"\n");
    p.write("s.json", "{\"a\": {\"x.y\": 9}}\n");
    let plan = engine(&v1).plan_apply(p.path(), "a", &[]).unwrap();
    assert!(plan.conflicts.is_empty(), "{:?}", plan.conflicts);
    p.put(&plan);
    assert_eq!(p.read("own.toml"), "mine = true\n");
    let c = p.read("c.toml");
    assert!(c.contains("version = \"9.0.0\"\n"), "{c}");
    assert!(c.contains("edition = 1\n"), "{c}");
    assert!(c.contains("[seed]"), "{c}");
    assert_eq!(mine(&p, &v1), "");
}

#[test]
fn bad_entries_are_refused() {
    let error = |entry: &str| {
        let manifest = format!("[vars]\n[once]\n{entry}\n");
        let files = [
            ("a.md.jinja", "x"),
            ("a.toml.jinja", ""),
            ("{{ n }}.md.jinja", "x"),
        ];
        let made = Template::new("t", &manifest, &files);
        format!("{:#}", made.err().expect(entry))
    };
    for (entry, message) in [
        ("\"b.md\" = true", "no such file"),
        ("\"{{ n }}.md\" = true", "variables"),
        ("\"a.md\" = false", "must be true"),
        ("\"a.toml\" = []", "must be true"),
        ("\"a.md\" = [\"k\"]", "only TOML and JSON"),
        ("\"a.toml\" = [1]", "must be strings"),
        ("\"a.toml\" = [\"a..b\"]", "a..b"),
    ] {
        let error = error(entry);
        assert!(error.contains(message), "{entry}: {error}");
    }
}

#[test]
fn builtin_templates_ignore_a_release_and_a_filled_in_claude_md() {
    let templates = builtin().unwrap();
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let p = Proj::new();
    let set = ["holder=Test".to_owned(), "project_name=demo".to_owned()];
    p.put(&engine.plan_apply(p.path(), "rust,ai-coding", &set).unwrap());
    let cargo = p.read("Cargo.toml");
    let bumped = cargo.replace("version = \"0.1.0\"", "version = \"0.2.0\"");
    assert_ne!(cargo, bumped);
    p.write("Cargo.toml", &bumped);
    p.write("CLAUDE.md", "# Demo\n");
    std::fs::remove_file(p.path().join("crates/.gitkeep")).unwrap();
    assert_eq!(engine.diff(p.path(), None).unwrap(), "");
}
