//! Manifests written in Pkl: `template.pkl` on `src/Template.pkl`.

use beals::deps::Target;
use beals::once::Extent;
use beals::template::{Template, from_dir};
use beals::vars::Default;

mod common;
use common::Proj;

fn load(manifest: &str) -> anyhow::Result<Template> {
    let p = Proj::new();
    let text = format!("amends \"beals:/Template.pkl\"\n{manifest}");
    p.write("demo/template.pkl", &text);
    p.write("demo/files/mise.toml.jinja", "");
    Ok(from_dir(p.path())?.remove(0))
}

fn error(manifest: &str) -> String {
    match load(manifest) {
        Err(e) => format!("{e:#}"),
        Ok(_) => panic!("{manifest} loads"),
    }
}

#[test]
fn a_tool_inherits_what_it_does_not_set() {
    let t = load(
        r#"
        tools {
          default { name -> allow = "~{{ current }}" }
          ["uv"] {}
          ["pipx:x"] { also { new { repo_file = "ci.yml"; find = "v{{ version }}" } } }
          ["jq"] { file = "jq.txt"; find = "{{ version }}"; allow = "*"; versions = "list"; test { "try" } }
        }
        "#,
    )
    .unwrap();
    let [uv, pipx, jq] = &t.deps[..] else {
        panic!("{:?}", t.deps)
    };
    assert_eq!(
        (uv.tool.as_str(), uv.allow.as_str()),
        ("uv", "~{{ current }}")
    );
    assert_eq!(uv.places[0].file, Target::Template("mise.toml".into()));
    assert_eq!(uv.places[0].find, "uv = \"{{ version }}\"");
    assert_eq!((&uv.versions, uv.test.len()), (&None, 0));

    assert_eq!(pipx.places[0].find, "\"pipx:x\" = \"{{ version }}\"");
    assert_eq!(pipx.places[1].file, Target::Repo("ci.yml".into()));

    assert_eq!(jq.places[0].file, Target::Template("jq.txt".into()));
    assert_eq!(
        (jq.allow.as_str(), jq.versions.as_deref()),
        ("*", Some("list"))
    );
    assert_eq!(jq.test, ["try"]);
}

#[test]
fn variables_keep_their_order_and_start_values() {
    let t = load(
        r#"
        vars {
          ["z"] { type = "integer"; initial = 3; minimum = 1 }
          ["a"] { type = "array"; initial = new Listing { "x" } }
          ["m"] { type = "boolean"; initial = false }
          ["e"] { type = "string"; default_expr = "git_user_name()" }
          ["n"] { type = "string" }
        }
        "#,
    )
    .unwrap();
    let names: Vec<&str> = t.vars.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["z", "a", "m", "e", "n"]);
    let defaults: Vec<&Default> = t.vars.iter().map(|v| &v.default).collect();
    assert_eq!(defaults[0], &Default::Value(3.into()));
    assert_eq!(defaults[1], &Default::Value(vec!["x"].into()));
    assert_eq!(defaults[2], &Default::Value(false.into()));
    assert_eq!(defaults[3], &Default::Expr("git_user_name()".into()));
    assert_eq!(defaults[4], &Default::None);
}

#[test]
fn needs_and_claims_are_read() {
    let t = load("needs { \"hk\" }\nclaims { [\"mise.toml\"] { \"tasks.\\\"a:b\\\"\" } }").unwrap();
    assert_eq!(t.needs, ["hk"]);
    let key = ["tasks", "a:b"].map(str::to_owned).to_vec();
    assert_eq!(t.claims["mise.toml"], Extent::Keys(vec![key]));
    let e = error("claims { [\"gone.toml\"] = true }");
    assert!(e.contains("[claims]: gone.toml"), "{e}");
}

#[test]
fn mistakes_are_errors() {
    for (manifest, expected) in [
        ("tolls {}", "tolls"),
        (
            "vars { [\"x\"] { type = \"string\"; minLenght = 1 } }",
            "minLenght",
        ),
        ("vars { [\"x\"] { type = \"text\" } }", "text"),
        (
            "vars { [\"x\"] { type = \"string\"; initial = \"a\"; default_expr = \"b\" } }",
            "default_expr",
        ),
        (
            "tools { [\"uv\"] { also { new { find = \"x\" } } } }",
            "repo_file",
        ),
        ("description = ", "line 2"),
    ] {
        let e = error(manifest);
        assert!(
            e.contains("template.pkl") && e.contains(expected),
            "{manifest}: {e}"
        );
    }
}

#[test]
fn a_template_has_one_manifest() {
    let p = Proj::new();
    p.write("demo/files/a.jinja", "");
    assert!(from_dir(p.path()).is_err());
    p.write("demo/template.toml", "[vars]\n");
    assert!(from_dir(p.path()).is_ok());
    p.write("demo/template.pkl", "amends \"beals:/Template.pkl\"\n");
    let e = from_dir(p.path()).err().unwrap();
    assert!(e.to_string().contains("keep one"), "{e:#}");
}
