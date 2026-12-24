mod common;

use beals::engine::Engine;
use beals::merge::NoteKind;
use beals::template::builtin;
use common::{Proj, tpl};

fn set() -> Vec<String> {
    vec!["holder=Test".to_owned()]
}

fn two() -> Vec<beals::template::Template> {
    vec![
        tpl(
            "a",
            &[
                (
                    "s.json",
                    "{\n  \"env\": {\"A\": \"1\"},\n  \"hooks\": [{\"_tag\": \"a/g\", \"m\": 1}]\n}\n",
                ),
                ("mise.toml", "[tools]\nx = \"1\"\n"),
                (".gitignore", "target\n"),
            ],
        ),
        tpl(
            "b",
            &[
                (
                    "s.json",
                    "{\n  \"env\": {\"B\": \"2\"},\n  \"hooks\": [{\"_tag\": \"b/g\", \"m\": 2}]\n}\n",
                ),
                ("mise.toml", "[tools]\ny = \"2\"\n"),
                (".gitignore", "dist\n"),
            ],
        ),
    ]
}

fn applied(p: &Proj, templates: &[beals::template::Template]) {
    let engine = Engine {
        templates,
        version: "0.1.0",
    };
    p.put(&engine.plan_apply(p.path(), "a", &set()).unwrap());
    p.git_init();
    p.commit();
    p.put(&engine.plan_apply(p.path(), "b", &set()).unwrap());
    p.commit();
}

#[test]
fn diff_is_empty_when_templates_share_files() {
    let templates = two();
    let p = Proj::new();
    applied(&p, &templates);
    let engine = Engine {
        templates: &templates,
        version: "0.1.0",
    };
    assert_eq!(engine.diff(p.path(), None).unwrap(), "");
    assert_eq!(engine.diff(p.path(), Some("a")).unwrap(), "");
    assert_eq!(engine.diff(p.path(), Some("b")).unwrap(), "");
}

#[test]
fn diff_shows_what_one_template_is_missing_and_where_values_differ() {
    let templates = two();
    let p = Proj::new();
    applied(&p, &templates);
    // b's hook group is gone, a's env value was changed, b's mise tool was deleted.
    p.write(
        "s.json",
        "{\n  \"env\": {\n    \"A\": \"mine\",\n    \"B\": \"2\"\n  },\n  \"hooks\": [\n    {\n      \"_tag\": \"a/g\",\n      \"m\": 1\n    }\n  ]\n}\n",
    );
    p.write("mise.toml", "[tools]\nx = \"1\"\n");
    let engine = Engine {
        templates: &templates,
        version: "0.1.0",
    };

    let b = engine.diff(p.path(), Some("b")).unwrap();
    assert!(b.contains("b/g"), "{b}");
    assert!(b.contains("y = \"2\""), "{b}");
    assert!(!b.contains("mine"), "{b}");

    let a = engine.diff(p.path(), Some("a")).unwrap();
    assert!(a.contains("-    \"A\": \"1\""), "{a}");
    assert!(a.contains("+    \"A\": \"mine\""), "{a}");
    assert!(!a.contains("b/g"), "{a}");
}

#[test]
fn diff_of_an_unparseable_shared_file_falls_back_to_plain_text() {
    let templates = two();
    let p = Proj::new();
    applied(&p, &templates);
    p.write("s.json", "not json");
    let engine = Engine {
        templates: &templates,
        version: "0.1.0",
    };
    let a = engine.diff(p.path(), Some("a")).unwrap();
    assert!(a.contains("+not json"), "{a}");
}

#[test]
fn builtin_rust_and_ai_coding_have_an_empty_diff() {
    for order in [["rust", "ai-coding"], ["ai-coding", "rust"]] {
        let templates = builtin().unwrap();
        let engine = Engine {
            templates: &templates,
            version: env!("CARGO_PKG_VERSION"),
        };
        let p = Proj::new();
        for (i, name) in order.iter().enumerate() {
            let vars = if *name == "rust" { set() } else { Vec::new() };
            p.put(&engine.plan_apply(p.path(), name, &vars).unwrap());
            if i == 0 {
                p.git_init();
                p.commit();
            }
        }
        let diff = engine.diff(p.path(), None).unwrap();
        assert_eq!(diff, "", "{order:?}");
    }
}

#[test]
fn diff_update_shows_only_what_the_templates_changed() {
    let p = Proj::new();
    applied(&p, &two());
    p.write("mise.toml", "[tools]\nx = \"mine\"\ny = \"2\"\n");
    let diff = |a: &str, b: &str| {
        let templates = [tpl("a", &[("mise.toml", a)]), tpl("b", &[("mise.toml", b)])];
        let engine = Engine {
            templates: &templates,
            version: "0.1.0",
        };
        let (diff, notes) = engine.diff_update(p.path(), None).unwrap();
        let conflict = notes.iter().any(|n| n.kind == NoteKind::Conflict);
        (diff, conflict)
    };

    let same = diff("[tools]\nx = \"1\"\n", "[tools]\ny = \"2\"\n");
    assert_eq!(same, (String::new(), false));

    // Both templates add a line: one diff of the file, without the project's own edit.
    let (both, conflict) = diff(
        "[tools]\nx = \"1\"\nz = \"3\"\n",
        "[tools]\ny = \"2\"\nw = \"4\"\n",
    );
    assert!(
        both.contains("--- project/mise.toml\n+++ updated/mise.toml\n"),
        "{both}"
    );
    assert_eq!(both.matches("diff --git").count(), 1, "{both}");
    assert!(both.contains("\n+z = \"3\"\n"), "{both}");
    assert!(both.contains("\n+w = \"4\"\n"), "{both}");
    assert!(both.contains("\n x = \"mine\"\n"), "{both}");
    assert!(!conflict);

    let (_, conflict) = diff("[tools]\nx = \"5\"\n", "[tools]\ny = \"2\"\n");
    assert!(conflict);
}

/// Applies `a`, then `b`, from `v1`. Then what `diff` and `diff_update` say with `v2` (each a template's
/// files), for both and for only `b`, and what `diff` says for both once the update is done.
fn before_and_after_an_update(
    v1: [&[(&str, &str)]; 2],
    v2: [&[(&str, &str)]; 2],
) -> [(&'static str, String); 5] {
    let templates = |[a, b]: [&[(&str, &str)]; 2]| [tpl("a", a), tpl("b", b)];
    let (v1, v2) = (templates(v1), templates(v2));
    let p = Proj::new();
    applied(&p, &v1);
    let engine = Engine {
        templates: &v2,
        version: "0.1.0",
    };
    let mine = |only| engine.diff(p.path(), only).unwrap();
    let update = |only| engine.diff_update(p.path(), only).unwrap().0;
    let before = [mine(None), mine(Some("b")), update(None), update(Some("b"))];
    p.put(&engine.plan_update(p.path(), None).unwrap());
    let [both, only_b, update, update_b] = before;
    [
        ("mine", both),
        ("mine, only b", only_b),
        ("update", update),
        ("update, only b", update_b),
        ("mine, after the update", mine(None)),
    ]
}

#[test]
#[ignore = "known bug: docs/superpowers/plans/2026-12-23-beals-template-file-followups.md"]
fn diff_leaves_out_a_newly_shipped_file_that_another_template_owns() {
    let said = before_and_after_an_update(
        [&[("x.txt", "from a\n")], &[("b.txt", "b\n")]],
        [
            &[("x.txt", "from a\n")],
            &[("b.txt", "b\n"), ("x.txt", "from b\n")],
        ],
    );
    let wrong: Vec<_> = said.iter().filter(|(_, diff)| !diff.is_empty()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The first one writes it and owns it, so the second one's is no difference of the project's.
#[test]
#[ignore = "known bug: docs/superpowers/plans/2026-12-23-beals-template-file-followups.md"]
fn diff_shows_a_file_that_two_templates_newly_ship_only_for_the_one_that_will_own_it() {
    let said = before_and_after_an_update(
        [&[("a.txt", "a\n")], &[("b.txt", "b\n")]],
        [
            &[("a.txt", "a\n"), ("x.txt", "from a\n")],
            &[("b.txt", "b\n"), ("x.txt", "from b\n")],
        ],
    );
    let [(_, mine), _, (_, update), _, (_, after)] = &said;
    assert!(
        update.contains("+from a") && !update.contains("from b"),
        "{update}"
    );
    assert_eq!(after, "");
    assert!(mine.contains("-from a"), "{mine}");
    assert!(!mine.contains("from b"), "{mine}");
}

/// `a` stops shipping the file in the version in which `b` starts to.
#[test]
fn diff_and_update_agree_on_a_file_that_moves_to_another_template() {
    let said = before_and_after_an_update(
        [
            &[("a.txt", "a\n"), ("x.txt", "from a\n")],
            &[("b.txt", "b\n")],
        ],
        [
            &[("a.txt", "a\n")],
            &[("b.txt", "b\n"), ("x.txt", "from b\n")],
        ],
    );
    let [(_, mine), _, _, _, (_, after)] = &said;
    assert_eq!(mine, after, "before and after the update");
}

/// The same the other way round: `b`, which is updated last, stops shipping it.
#[test]
#[ignore = "known bug: docs/superpowers/plans/2026-12-23-beals-template-file-followups.md"]
fn diff_and_update_agree_on_a_file_that_moves_to_an_earlier_template() {
    let said = before_and_after_an_update(
        [
            &[("a.txt", "a\n")],
            &[("b.txt", "b\n"), ("x.txt", "from b\n")],
        ],
        [
            &[("a.txt", "a\n"), ("x.txt", "from a\n")],
            &[("b.txt", "b\n")],
        ],
    );
    let [(_, mine), _, _, _, (_, after)] = &said;
    assert_eq!(mine, after, "before and after the update");
}
