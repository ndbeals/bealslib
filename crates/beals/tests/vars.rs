use beals::template::{Template, parse_set};
use beals::vars::{Default, VarType};
use toml::Value;

fn tpl(manifest: &str) -> Template {
    Template::new("t", manifest, &[]).unwrap()
}

fn error(name: &str, manifest: &str) -> String {
    match Template::new(name, manifest, &[]) {
        Ok(_) => panic!("{manifest:?} should be a manifest error"),
        Err(e) => format!("{e:#}"),
    }
}

const EDITION: &str = "[vars.edition]
type = \"string\"
description = \"Rust edition\"
enum = [\"2021\", \"2024\"]
default = \"2024\"
";

#[test]
fn bare_value_is_shorthand() {
    let t = tpl("[vars]\ngui = false\n");
    assert_eq!(t.vars.len(), 1);
    let gui = &t.vars[0];
    assert_eq!(gui.name, "gui");
    assert_eq!(gui.kind, VarType::Boolean);
    assert_eq!(gui.default, Default::Value(false.into()));
    assert_eq!(gui.description, "");
}

#[test]
fn table_form_reads_every_key() {
    let t = tpl(EDITION);
    let edition = &t.vars[0];
    assert_eq!(edition.kind, VarType::String);
    assert_eq!(edition.description, "Rust edition");
    assert_eq!(edition.default, Default::Value("2024".into()));
    assert_eq!(edition.choices, Some(vec!["2021".into(), "2024".into()]));
}

#[test]
fn beals_keys_are_read_and_kept_out_of_the_schema() {
    let t = tpl("[vars.holder]\ntype = \"string\"\ndefault_expr = \"git_user_name()\"\nwhen = \"license\"\nminLength = 1\n");
    let holder = &t.vars[0];
    assert_eq!(holder.default, Default::Expr("git_user_name()".into()));
    assert_eq!(holder.when.as_deref(), Some("license"));
    assert!(holder.check(&"x".into()).is_ok());
    assert!(holder.check(&"".into()).is_err());
}

#[test]
fn variables_keep_manifest_order() {
    let t = tpl("[vars]\nz = 1\na = 2\nm = 3\n");
    let names: Vec<&str> = t.vars.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["z", "a", "m"]);
}

#[test]
fn top_level_description_is_read() {
    assert_eq!(tpl("description = \"Hello\"\n[vars]\n").description, "Hello");
    assert_eq!(tpl("[vars]\n").description, "");
}

#[test]
fn check_applies_json_schema() {
    let t = tpl("[vars.s]
type = \"string\"
pattern = \"^[a-z]+$\"
minLength = 2
[vars.n]
type = \"integer\"
minimum = 1
");
    let (s, n) = (&t.vars[0], &t.vars[1]);
    assert!(s.check(&"ab".into()).is_ok());
    assert!(s.check(&"A".into()).is_err());
    assert!(s.check(&"a".into()).is_err());
    assert!(s.check(&Value::Integer(1)).is_err(), "wrong type");
    assert!(n.check(&Value::Integer(0)).is_err());
    assert!(n.check(&Value::Integer(1)).is_ok());
    assert_eq!(s.constraints, ["pattern: ^[a-z]+$", "minLength: 2"]);
}

#[test]
fn parse_is_typed() {
    let t = tpl(&format!("[vars]\nn = 1\nb = false\n{EDITION}"));
    let (n, b, edition) = (&t.vars[0], &t.vars[1], &t.vars[2]);
    assert_eq!(n.parse("12"), Ok(Value::Integer(12)));
    for bad in ["", "abc", "-", "99999999999999999999", " 1", "1.5"] {
        assert!(n.parse(bad).is_err(), "{bad:?}");
    }
    assert_eq!(b.parse("true"), Ok(Value::Boolean(true)));
    assert!(b.parse("yes").is_err());
    assert_eq!(edition.parse("2021"), Ok("2021".into()));
    assert!(edition.parse("2023").is_err());
}

#[test]
fn manifest_errors() {
    for (manifest, names) in [
        ("[vars.x]\ntype = \"float\"\n", "x"),
        ("[vars.x]\ndefault = 1.5\n", "x"),
        ("[vars.x]\nminimum = 1\n", "x"),
        ("[vars.x]\ntype = \"string\"\ndefault = \"a\"\ndefault_expr = \"'b'\"\n", "x"),
        ("[vars.x]\ntype = \"string\"\nenum = [\"a\"]\ndefault = \"b\"\n", "x"),
        ("[vars.x]\ntype = \"string\"\npattern = \"(\"\n", "x"),
        ("[vars.x]\ntype = \"string\"\nwhen = 1\n", "x"),
    ] {
        let message = error("t", manifest);
        assert!(message.contains(names), "{manifest:?}: {message}");
    }
    let message = error("list", "[vars]\n");
    assert!(message.contains("list"), "{message}");
}

#[test]
fn parse_set_validates() {
    let t = tpl(&format!("[vars]\ngui = false\n{EDITION}"));
    let err = parse_set(&t.vars, &["edition=2023".into()]).unwrap_err();
    assert!(format!("{err:#}").contains("edition"), "{err:#}");
    let err = parse_set(&t.vars, &["nope=1".into()]).unwrap_err();
    let message = format!("{err:#}");
    assert!(message.contains("nope") && message.contains("gui, edition"), "{message}");
    let err = parse_set(&t.vars, &["gui".into()]).unwrap_err();
    assert!(format!("{err:#}").contains("name=value"));
    let set = parse_set(&t.vars, &["gui=true".into(), "edition=2021".into()]).unwrap();
    assert_eq!(set["gui"], Value::Boolean(true));
    assert_eq!(set["edition"], Value::String("2021".into()));
    assert_eq!(set.len(), 2);
}
