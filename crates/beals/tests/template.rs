use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use beals::template::{Template, builtin};

fn t(src: &str) -> Template {
    Template::new("t", "[vars]\ngui = false\n", &[("a.toml.jinja", src)]).unwrap()
}

#[test]
fn json_tag_key_defaults_and_can_be_chosen() {
    let src = [("a.json.jinja", "{}\n")];
    let plain = Template::new("t", "[vars]\ngui = false\n", &src).unwrap();
    assert_eq!(plain.tag_key("a.json"), "_tag");
    let custom = Template::new(
        "t",
        "[vars]\ngui = false\n[json]\ntag = \"id\"\n[json.files]\n\"b/c.json\" = \"name\"\n",
        &src,
    )
    .unwrap();
    assert_eq!(custom.tag_key("a.json"), "id");
    assert_eq!(custom.tag_key("b/c.json"), "name");
}

#[test]
fn bad_json_config_is_an_error() {
    for manifest in [
        "[vars]\n[json]\ntag = \"\"\n",
        "[vars]\n[json]\ntag = 3\n",
        "[vars]\n[json]\nfiles = 1\n",
        "[vars]\n[json]\nnope = 1\n",
        "[vars]\n[json.files]\n\"a.json\" = 1\n",
    ] {
        assert!(Template::new("t", manifest, &[]).is_err(), "{manifest}");
    }
}

fn vars(s: &str) -> toml::Table {
    s.parse().unwrap()
}

#[test]
fn keeps_final_newline_and_trims_block_lines() {
    let out = t("x = 1\n{% if gui %}\ny = 2\n{% endif %}\n")
        .render(&vars("gui = false"))
        .unwrap();
    assert_eq!(out["a.toml"], "x = 1\n");
    let out = t("x = 1\n{% if gui %}\ny = 2\n{% endif %}\n")
        .render(&vars("gui = true"))
        .unwrap();
    assert_eq!(out["a.toml"], "x = 1\ny = 2\n");
}

#[test]
fn every_builtin_has_a_description() {
    for t in beals::template::builtin().unwrap() {
        assert!(!t.description.trim().is_empty(), "{}", t.name);
    }
}

fn load_error(manifest: &str) -> String {
    match Template::new("t", manifest, &[]) {
        Ok(_) => panic!("{manifest:?} should be a manifest error"),
        Err(e) => format!("{e:#}"),
    }
}

#[test]
fn an_unknown_top_level_key_is_an_error() {
    for (manifest, key) in [
        ("[vars]\n[[upgrad]]\nfrom = \"mise\"\n", "upgrad"),
        // Not only "no [vars] table", which doesn't show the typo.
        ("[var]\ngui = false\n", "var"),
    ] {
        assert_eq!(
            load_error(manifest),
            format!(
                "t: unknown key {key} (known: description, vars, upgrade, repeat, once, needs, claims, json)"
            )
        );
    }
}

#[test]
fn an_unknown_function_in_default_expr_fails_at_load() {
    let e = load_error("[vars.bad]\ntype = \"string\"\ndefault_expr = \"no_such_function()\"\n");
    assert!(
        e.contains("variable bad") && e.contains("no_such_function"),
        "{e}"
    );
    // A default is worked out before any value exists: it cannot read a variable either.
    let e =
        load_error("[vars]\nother = 1\n[vars.bad]\ntype = \"integer\"\ndefault_expr = \"other\"\n");
    assert!(e.contains("variable bad") && e.contains("other"), "{e}");
    // The functions it may call still load.
    Template::new(
        "t",
        "[vars.y]\ntype = \"integer\"\ndefault_expr = \"current_year()\"\n",
        &[],
    )
    .unwrap();
}

#[test]
fn format_and_local_refs_are_checked() {
    let t = Template::new(
        "t",
        r##"
[vars.mail]
type = "string"
format = "email"
default = "a@example.com"

[vars.port]
type = "integer"
"$ref" = "#/$defs/port"
default = 80

[vars.port."$defs".port]
type = "integer"
minimum = 1
"##,
        &[],
    )
    .unwrap();
    let [mail, port] = t.vars.as_slice() else {
        panic!("two variables")
    };
    assert!(mail.parse("nobody").is_err());
    assert!(mail.parse("b@example.org").is_ok());
    assert!(port.parse("0").is_err());
    assert!(port.parse("8080").is_ok());
    // A default that fails the format is a manifest error too.
    let e = load_error("[vars.mail]\ntype = \"string\"\nformat = \"email\"\ndefault = \"nope\"\n");
    assert!(e.contains("variable mail"), "{e}");
}

/// The files of `dir` as `/`-separated paths below it, dotfiles included, with their text.
fn walk(dir: &Path, prefix: &str, into: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with(".DS_Store") {
            continue;
        }
        let key = format!("{prefix}{}", path.file_name().unwrap().to_str().unwrap());
        if path.is_dir() {
            walk(&path, &format!("{key}/"), into);
        } else {
            let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            into.insert(key.strip_suffix(".jinja").unwrap().to_owned(), text);
        }
    }
}

#[test]
fn a_misspelled_format_fails_at_load() {
    let e = load_error("[vars.mail]\ntype = \"string\"\nformat = \"emial\"\ndefault = \"a@b.c\"\n");
    assert!(e.contains("variable mail") && e.contains("emial"), "{e}");
}

#[test]
fn the_builtin_list_is_the_templates_folder() {
    let root = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../templates");
    let mut on_disk = BTreeMap::new();
    for dir in fs::read_dir(root).unwrap() {
        let dir = dir.unwrap().path();
        if dir.ends_with(".DS_Store") {
            continue;
        }
        let mut files = BTreeMap::new();
        walk(&dir.join("files"), "", &mut files);
        on_disk.insert(dir.file_name().unwrap().to_str().unwrap().to_owned(), files);
    }
    let built: BTreeMap<String, BTreeMap<String, String>> = builtin()
        .unwrap()
        .into_iter()
        .map(|t| (t.name, t.files.into_iter().collect()))
        .collect();
    assert_eq!(built, on_disk);
    assert!(
        built
            .values()
            .flat_map(BTreeMap::keys)
            .any(|path| path.starts_with('.')),
        "dotfiles must be among them"
    );
}

#[test]
fn an_undefined_variable_names_the_file() {
    let t = Template::new("t", "[vars]\n", &[("sub/a.txt.jinja", "hi {{ nope }}\n")]).unwrap();
    let e = format!("{:#}", t.render(&vars("")).unwrap_err());
    assert!(e.contains("sub/a.txt") && e.contains("nope"), "{e}");
}

#[test]
fn a_file_that_renders_empty_is_left_out() {
    let t = Template::new(
        "t",
        "[vars]\ngui = false\n",
        &[
            ("a.txt.jinja", "{% if gui %}x{% endif %}\n"),
            ("b.txt.jinja", " \n\n"),
            ("c.txt.jinja", "c\n"),
        ],
    )
    .unwrap();
    let out = t.render(&vars("gui = false")).unwrap();
    assert_eq!(out.keys().collect::<Vec<_>>(), ["c.txt"]);
}

#[test]
fn a_crlf_source_renders_with_lf() {
    let t = Template::new(
        "t",
        "[vars]\ngui = true\n",
        &[(
            "a.txt.jinja",
            "x\r\n{% if gui %}\r\ny {{ 1 + 1 }}\r\n{% endif %}\r\n",
        )],
    )
    .unwrap();
    assert_eq!(t.render(&vars("gui = true")).unwrap()["a.txt"], "x\ny 2\n");
}
