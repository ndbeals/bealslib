use beals::template::{Template, read_set};
use beals::vars::{Default, Problem, VarType, defaults, is_visible, problems};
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
    let t = tpl(
        "[vars]\nlicense = true\n[vars.holder]\ntype = \"string\"\ndefault_expr = \"git_user_name()\"\nwhen = \"license\"\nminLength = 1\n",
    );
    let holder = &t.vars[1];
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
    assert_eq!(
        tpl("description = \"Hello\"\n[vars]\n").description,
        "Hello"
    );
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
        (
            "[vars.x]\ntype = \"string\"\ndefault = \"a\"\ndefault_expr = \"'b'\"\n",
            "x",
        ),
        (
            "[vars.x]\ntype = \"string\"\nenum = [\"a\"]\ndefault = \"b\"\n",
            "x",
        ),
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
fn read_set_types_and_problems_checks_the_schema() {
    let t = tpl(&format!("[vars]\ngui = false\n{EDITION}"));
    let dir = tempfile::tempdir().unwrap();
    let err = read_set(&t.vars, &["nope=1".into()]).unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.contains("nope") && message.contains("gui, edition"),
        "{message}"
    );
    let err = read_set(&t.vars, &["gui".into()]).unwrap_err();
    assert!(format!("{err:#}").contains("name=value"));
    let err = read_set(&t.vars, &["gui=maybe".into()]).unwrap_err();
    assert!(format!("{err:#}").contains("gui"), "{err:#}");
    let set = read_set(&t.vars, &["gui=true".into(), "edition=2021".into()]).unwrap();
    assert_eq!(set["gui"], Value::Boolean(true));
    assert_eq!(set["edition"], Value::String("2021".into()));
    assert_eq!(set.len(), 2);
    assert!(problems(&t.vars, &set, dir.path()).unwrap().is_empty());

    // Reading takes any string; the schema's refusal comes from `problems`.
    let set = read_set(&t.vars, &["gui=true".into(), "edition=2023".into()]).unwrap();
    let found = problems(&t.vars, &set, dir.path()).unwrap();
    let names: Vec<_> = found.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["edition"]);
}

fn empty() -> toml::Table {
    toml::Table::new()
}

#[test]
fn default_expr_current_year() {
    let t = tpl("[vars.year]\ntype = \"integer\"\ndefault_expr = \"current_year()\"\n");
    let dir = tempfile::tempdir().unwrap();
    let values = defaults(&t.vars, dir.path()).unwrap();
    let year = i64::from(jiff::ZonedDateTime::now().year());
    assert_eq!(values["year"], Value::Integer(year));
}

#[test]
fn default_expr_exists() {
    let t = tpl("[vars.a]
type = \"boolean\"
default_expr = \"exists('Cargo.toml')\"
[vars.b]
type = \"boolean\"
default_expr = \"exists('LICENSE*')\"
[vars.c]
type = \"boolean\"
default_expr = \"exists('sub/inner.txt')\"
");
    let dir = tempfile::tempdir().unwrap();
    let flags = |d: &std::path::Path| {
        let v = defaults(&t.vars, d).unwrap();
        ["a", "b", "c"].map(|k| v[k].as_bool().unwrap())
    };
    assert_eq!(flags(dir.path()), [false, false, false]);
    assert_eq!(flags(&dir.path().join("missing")), [false, false, false]);
    std::fs::write(dir.path().join("Cargo.toml"), "").unwrap();
    std::fs::write(dir.path().join("license.md"), "").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub").join("INNER.txt"), "").unwrap();
    assert_eq!(flags(dir.path()), [true, true, true]);
}

#[test]
fn exists_ignores_case_and_takes_globs_in_every_part() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Sub")).unwrap();
    std::fs::write(dir.path().join("Sub").join("My.App.SLN"), "").unwrap();
    for (name, there) in [
        ("sub/my.app.sln", true),
        ("sub/*.sln", true),
        ("*/my*sln", true),
        ("sub/../sub", true),
        ("*.sln", false),
        ("sub/*.md", false),
    ] {
        let t = tpl(&format!(
            "[vars.a]\ntype = \"boolean\"\ndefault_expr = \"exists('{name}')\"\n"
        ));
        let values = defaults(&t.vars, dir.path()).unwrap();
        assert_eq!(values["a"], Value::Boolean(there), "{name}");
    }
}

#[test]
fn default_expr_result_must_fit_schema() {
    let t = tpl("[vars.pick]\ntype = \"string\"\nenum = [\"a\"]\ndefault_expr = \"'x'\"\n");
    let err = defaults(&t.vars, tempfile::tempdir().unwrap().path()).unwrap_err();
    assert!(format!("{err:#}").contains("pick"), "{err:#}");
}

#[test]
fn empty_computed_string_that_fails_the_schema_means_no_default() {
    let t = tpl("[vars.holder]\ntype = \"string\"\nminLength = 1\ndefault_expr = \"''\"\n");
    let dir = tempfile::tempdir().unwrap();
    assert!(defaults(&t.vars, dir.path()).unwrap().is_empty());
    let found = problems(&t.vars, &empty(), dir.path()).unwrap();
    assert_eq!(
        found,
        [Problem {
            name: "holder".into(),
            message: "is required".into()
        }]
    );
}

#[test]
fn when_hides_and_skips_validation() {
    let t = tpl(
        "[vars]\nlicense = false\n[vars.holder]\ntype = \"string\"\nminLength = 1\ndefault = \"x\"\nwhen = \"license\"\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let off: toml::Table = "license = false\nholder = \"\"".parse().unwrap();
    let on: toml::Table = "license = true\nholder = \"\"".parse().unwrap();
    assert!(!is_visible(&t.vars[1], &off, dir.path()).unwrap());
    assert!(is_visible(&t.vars[1], &on, dir.path()).unwrap());
    assert!(is_visible(&t.vars[0], &off, dir.path()).unwrap());
    assert!(problems(&t.vars, &off, dir.path()).unwrap().is_empty());
    let found = problems(&t.vars, &on, dir.path()).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "holder");
}

#[test]
fn required_var_without_default_is_a_problem() {
    let t = tpl("[vars.name]\ntype = \"string\"\n");
    let dir = tempfile::tempdir().unwrap();
    let found = problems(&t.vars, &empty(), dir.path()).unwrap();
    assert_eq!(
        found,
        [Problem {
            name: "name".into(),
            message: "is required".into()
        }]
    );
    assert!(defaults(&t.vars, dir.path()).unwrap().is_empty());
}

#[test]
fn expressions_are_checked_when_the_manifest_loads() {
    for (manifest, names) in [
        ("[vars.x]\ntype = \"string\"\ndefault_expr = \"1 +\"\n", "x"),
        (
            "[vars]\na = true\n[vars.x]\ntype = \"string\"\ndefault = \"d\"\nwhen = \"a and\"\n",
            "x",
        ),
        // A name no variable declares would silently hide the variable for ever.
        (
            "[vars]\na = true\n[vars.x]\ntype = \"string\"\ndefault = \"d\"\nwhen = \"licence\"\n",
            "licence",
        ),
    ] {
        let message = error("t", manifest);
        assert!(message.contains(names), "{manifest:?}: {message}");
    }
    let ok = tpl(
        "[vars]\na = true\n[vars.x]\ntype = \"string\"\ndefault = \"d\"\nwhen = \"a and not exists('f')\"\n",
    );
    assert_eq!(ok.vars.len(), 2);
}

#[test]
fn a_list_is_typed_with_commas_and_checked() {
    let t = tpl(
        "[vars.names]\ntype = \"array\"\ndefault = []\nuniqueItems = true\nitems.pattern = \"^[a-z]+$\"\n",
    );
    let names = &t.vars[0];
    assert_eq!(names.kind, VarType::List);
    assert_eq!(
        names.constraints,
        ["uniqueItems: true", "each pattern: ^[a-z]+$"]
    );
    assert_eq!(
        names.parse(" a, b ,,").unwrap(),
        Value::from(vec!["a", "b"])
    );
    assert_eq!(names.parse(" ").unwrap(), Value::Array(Vec::new()));
    assert!(names.parse("a,1").is_err());
    assert!(names.parse("a,a").is_err());
    let e = error(
        "t",
        "[vars.n]\ntype = \"array\"\nitems.type = \"integer\"\n",
    );
    assert!(e.contains("variable n") && e.contains("string"), "{e}");
    let e = error("t", "[vars]\nn = [1]\n");
    assert!(e.contains("variable n"), "{e}");
}

#[test]
fn an_unknown_key_in_a_variable_is_an_error() {
    for (manifest, expected) in [
        (
            "[vars.x]\ntype = \"string\"\nminLenght = 1\n",
            "t: variable x: unknown key minLenght (known: type, ",
        ),
        (
            "[vars.x]\ntype = \"array\"\nitems.patern = \"^a$\"\n",
            "t: variable x: unknown key items.patern (known: type, ",
        ),
        (
            "[vars.x]\ntype = \"string\"\nnot.patern = \"^a$\"\n",
            "t: variable x: unknown key not.patern (known: type, ",
        ),
        (
            "[vars.x]\ntype = \"integer\"\n\"$ref\" = \"#/$defs/port\"\n\"$defs\".port.minimun = 1\n",
            "t: variable x: unknown key $defs.port.minimun (known: type, ",
        ),
        (
            "[vars.x]\ntype = \"array\"\nitems.anyOf = [{ const = \"a\" }, { not.patern = \"b\" }]\n",
            "t: variable x: unknown key items.anyOf.1.not.patern (known: type, ",
        ),
        // Only a variable has these, not a schema inside it.
        (
            "[vars.x]\ntype = \"string\"\nnot.when = \"true\"\n",
            "t: variable x: unknown key not.when (known: type, ",
        ),
    ] {
        let e = error("t", manifest);
        assert!(e.starts_with(expected), "{manifest:?}: {e}");
    }
}

#[test]
fn a_keyword_for_another_type_is_an_error() {
    for (schema, expected) in [
        (
            "type = \"integer\"\nminLength = 1",
            "minLength only checks a string, not a value of type integer",
        ),
        // The type can come from the default.
        (
            "default = \"a\"\nminimum = 1",
            "minimum only checks an integer, not a value of type string",
        ),
        (
            "type = \"string\"\nuniqueItems = true",
            "uniqueItems only checks an array, not a value of type string",
        ),
        // An array's items are text.
        (
            "type = \"array\"\nitems.minimum = 3",
            "items.minimum only checks an integer, not a value of type string",
        ),
        // These check the same value as the schema they are in.
        (
            "type = \"integer\"\nanyOf = [{ minimum = 3 }, { pattern = \"a\" }]",
            "anyOf.1.pattern only checks a string, not a value of type integer",
        ),
        (
            "type = \"string\"\n\"$defs\".port = { type = \"integer\", pattern = \"a\" }",
            "$defs.port.pattern only checks a string, not a value of type integer",
        ),
        // A mistyped type is the mistake to show.
        (
            "type = \"sting\"\nminLength = 1",
            "unknown type \"sting\" (known: boolean, integer, string, array)",
        ),
    ] {
        let e = error("t", &format!("[vars.x]\n{schema}\n"));
        assert_eq!(e, format!("t: variable x: {expected}"));
    }
    // A shared schema without a type can be for any value.
    tpl("[vars.x]\ntype = \"string\"\n\"$defs\".a.minimum = 1\n");
}

#[test]
fn json_schema_keywords_the_pkl_schema_lacks_work() {
    for (schema, good, bad) in [
        ("type = \"integer\"\nmultipleOf = 5", "10", "11"),
        ("type = \"integer\"\nexclusiveMinimum = 5", "6", "5"),
        ("type = \"integer\"\nexclusiveMaximum = 5", "4", "5"),
        ("type = \"string\"\ntitle = \"T\"\nconst = \"a\"", "a", "b"),
        (
            "type = \"string\"\nanyOf = [{ const = \"a\" }, { minLength = 3 }]",
            "abc",
            "b",
        ),
        (
            "type = \"string\"\nif.pattern = \"^a\"\nthen.minLength = 3\nelse.maxLength = 1",
            "abc",
            "bcd",
        ),
        ("type = \"array\"\ncontains.const = \"a\"", "b,a", "b"),
    ] {
        let t = tpl(&format!("[vars.x]\n{schema}\n"));
        assert!(t.vars[0].parse(good).is_ok(), "{schema}: {good}");
        assert!(t.vars[0].parse(bad).is_err(), "{schema}: {bad}");
    }
}

/// The keys the error for a mistyped one lists.
fn known_keys(manifest: &str) -> Vec<String> {
    let e = error("t", manifest);
    let (_, known) = e.split_once("(known: ").expect("a list of known keys");
    known
        .trim_end_matches(')')
        .split(", ")
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_key_of_the_pkl_schema_is_known() {
    let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let schema = std::fs::read_to_string(format!("{root}/src/Template.pkl")).unwrap();
    for (class, manifest) in [
        ("Var", "[vars.x]\ntype = \"string\"\nnope = 1\n"),
        ("Items", "[vars.x]\ntype = \"array\"\nitems.nope = 1\n"),
    ] {
        let known = known_keys(manifest);
        let keys: Vec<&str> = schema
            .lines()
            .skip_while(|line| *line != format!("class {class} {{"))
            .skip(1)
            .take_while(|line| *line != "}")
            .filter(|line| !line.trim_start().starts_with("///"))
            .filter_map(|line| line.split_once(':'))
            .map(|(key, _)| match key.trim().trim_matches('`') {
                "initial" => "default",
                key => key,
            })
            .collect();
        assert!(keys.contains(&"pattern"), "{class}: {keys:?}");
        for key in keys {
            assert!(known.iter().any(|k| k == key), "{class}: {key}");
        }
    }
}
